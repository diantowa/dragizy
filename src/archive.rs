//! Tells the kinds of files apart, and what they have in common. Each kind has its own file:
//! `deb.rs`, `rpm.rs` and `appimage.rs`.

use crate::{appimage, deb, rpm};
use anyhow::{Context, Result, bail};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Deb,
    Rpm,
    AppImage,
}

impl Kind {
    /// What the desktop calls this type of file.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Deb => "application/vnd.debian.binary-package",
            Self::Rpm => "application/x-rpm",
            Self::AppImage => "application/vnd.appimage",
        }
    }

    pub const ALL: [Self; 3] = [Self::Deb, Self::Rpm, Self::AppImage];
}

/// What a package says about itself.
#[derive(Debug)]
pub struct Facts {
    pub kind: Kind,
    /// Empty if the file doesn't say, which an AppImage never does.
    pub name: String,
    pub version: String,
    /// In the words of Rust: `x86_64`. None if it runs anywhere.
    pub processor: Option<String>,
    pub needs_32_bit: bool,
}

pub const DAMAGED: &str = "This file is damaged, or it is not an app.";

/// Unpacks a file into `root`. Calls `report` with how far along it is, from 0 to 1.
pub fn unpack(path: &Path, root: &Path, report: &dyn Fn(f64)) -> Result<Facts> {
    let file = File::open(path).context("This file could not be opened.")?;
    let length = file.metadata()?.len().max(1);
    let mut file = BufReader::with_capacity(1 << 16, file);
    let mut magic = [0; 12];
    file.read_exact(&mut magic).context(DAMAGED)?;
    if magic.starts_with(b"!<arch>\n") {
        return deb::unpack(file, length, root, report);
    }
    if magic.starts_with(&[0xed, 0xab, 0xee, 0xdb]) {
        return rpm::unpack(file, length, root, report);
    }
    if appimage::is_one(&magic) {
        return appimage::unpack(path, root, report);
    }
    bail!("{}", another_kind(&magic, path).unwrap_or(DAMAGED))
}

/// What to do with a file that is something else, for those people often download.
fn another_kind(magic: &[u8], file: &Path) -> Option<&'static str> {
    let name = file.file_name()?.to_string_lossy().to_lowercase();
    let is = |start: &[u8]| magic.starts_with(start);
    Some(if is(b"\x7fELF") && name.ends_with(".appimage") {
        "This is an AppImage of a very old kind. Look on its website for a newer one."
    } else if is(b"\x7fELF") {
        "This is a program without an installer. Look on its website for a file that ends in \
         .deb, .rpm or .AppImage."
    } else if is(b"MZ") || name.ends_with(".msi") {
        "This is a program for Windows. Look on its website for a Linux version that ends in \
         .deb, .rpm or .AppImage."
    } else if name.ends_with(".dmg") {
        "This is an app for Mac. Look on its website for a Linux version that ends in .deb, \
         .rpm or .AppImage."
    } else if is(b"PK\x03\x04") || is(&[0x1f, 0x8b]) || is(b"\xfd7zXZ") || is(b"BZh") {
        "This is a compressed folder. Dragizy can’t open those yet. Look on its website for a \
         file that ends in .deb, .rpm or .AppImage."
    } else {
        return None;
    })
}

/// Tells `done` how many bytes are left every time more of them are read.
pub struct Watched<R, F> {
    pub inner: std::io::Take<R>,
    pub done: F,
}

impl<R: BufRead, F: Fn(u64)> Read for Watched<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buf)?;
        (self.done)(self.inner.limit());
        Ok(count)
    }
}

impl<R: BufRead, F: Fn(u64)> BufRead for Watched<R, F> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.inner.fill_buf()
    }

    fn consume(&mut self, count: usize) {
        self.inner.consume(count);
        (self.done)(self.inner.limit());
    }
}

pub fn decompress<'a>(name: &str, data: impl BufRead + 'a) -> Result<Box<dyn Read + 'a>> {
    Ok(match name.rsplit('.').next() {
        Some("xz") => {
            // Most big packages are packed in blocks that can be unpacked side by side.
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
            let stream = liblzma::stream::MtStreamBuilder::new()
                .threads(threads as u32)
                .memlimit_threading(1 << 30)
                .memlimit_stop(u64::MAX)
                .decoder()?;
            Box::new(liblzma::bufread::XzDecoder::new_stream(data, stream))
        }
        Some("zst") => Box::new(zstd::Decoder::with_buffer(data)?),
        Some("gz") => Box::new(flate2::bufread::GzDecoder::new(data)),
        Some("lzma") => {
            let stream = liblzma::stream::Stream::new_lzma_decoder(u64::MAX)?;
            Box::new(liblzma::bufread::XzDecoder::new_stream(data, stream))
        }
        Some("tar") => Box::new(data),
        _ => bail!("This package is packed in a way that is not supported ({name})."),
    })
}

/// Follows a path as if `root` were `/`. Returns the real file relative to `root`,
/// or None if it does not exist or would leave the package.
pub fn resolve(root: &Path, path: &Path) -> Option<PathBuf> {
    let mut todo: Vec<_> = path
        .components()
        .rev()
        .map(|c| c.as_os_str().to_owned())
        .collect();
    let mut done = PathBuf::new();
    let mut links = 0;
    while let Some(part) = todo.pop() {
        match Path::new(&part).components().next()? {
            Component::RootDir => done = PathBuf::new(),
            Component::ParentDir => drop(done.pop()),
            Component::Normal(_) => {
                let next = root.join(&done).join(&part);
                if fs::symlink_metadata(&next).ok()?.is_symlink() {
                    links += 1;
                    if links > 20 {
                        return None;
                    }
                    let target = fs::read_link(next).ok()?;
                    todo.extend(target.components().rev().map(|c| c.as_os_str().to_owned()));
                } else {
                    done.push(part);
                }
            }
            _ => {}
        }
    }
    Some(done)
}

/// Makes a symbolic link inside `root`. Where it points is checked when it is used.
pub fn link(root: &Path, at: &Path, target: &Path) -> Result<()> {
    let at = root.join(at);
    fs::create_dir_all(at.parent().context(DAMAGED)?)?;
    std::os::unix::fs::symlink(target, at).context(DAMAGED)
}

/// A path from a package as one below its folder, or None if it would leave it.
pub fn inside(path: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => clean.push(name),
            Component::RootDir | Component::CurDir => {}
            _ => return None,
        }
    }
    Some(clean)
}
