//! Reads the .deb format: an `ar` file holding two compressed tar files.

use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

const NOT_A_DEB: &str = "This file is damaged or is not a .deb package.";

/// Unpacks the package's files into `root` and returns its control text.
/// Calls `report` with how far along it is, from 0 to 1.
pub fn unpack(deb: &Path, root: &Path, report: &dyn Fn(f64)) -> Result<String> {
    let file = File::open(deb).context("This file could not be opened.")?;
    let length = file.metadata()?.len().max(1) as f64;
    let mut file = BufReader::with_capacity(1 << 16, file);
    let mut magic = [0; 8];
    file.read_exact(&mut magic).context(NOT_A_DEB)?;
    if let Some(other) = another_kind(&magic, deb) {
        bail!("{other}");
    }
    ensure!(&magic == b"!<arch>\n", NOT_A_DEB);

    let (mut control, mut unpacked) = (None, false);
    let mut header = [0; 60];
    while !file.fill_buf()?.is_empty() {
        file.read_exact(&mut header).context(NOT_A_DEB)?;
        let text = |range: std::ops::Range<usize>| {
            std::str::from_utf8(&header[range])
                .unwrap_or("")
                .trim()
                .to_owned()
        };
        let name = text(0..16).trim_end_matches('/').to_owned();
        let size: u64 = text(48..58).parse().context(NOT_A_DEB)?;
        let end = file.stream_position()? + size;
        if name.starts_with("control.tar") {
            control = Some(read_control(decompress(&name, (&mut file).take(size))?)?);
        } else if name.starts_with("data.tar") {
            let start = file.stream_position()?;
            let data = Watched {
                inner: (&mut file).take(size),
                done: |left| report((start + size - left) as f64 / length),
            };
            let mut tar = tar::Archive::new(decompress(&name, data)?);
            // Owners are ignored and setuid bits dropped; `tar` refuses paths that leave `root`.
            tar.set_preserve_ownerships(false);
            tar.set_preserve_permissions(false);
            tar.set_preserve_mtime(false);
            tar.unpack(root)
                .context("This package could not be unpacked.")?;
            unpacked = true;
        }
        // Members start on even positions.
        file.seek(SeekFrom::Start(end + end % 2))?;
    }
    ensure!(unpacked, NOT_A_DEB);
    control.context(NOT_A_DEB)
}

/// What to do with a file that is something else, for those people often download.
fn another_kind(magic: &[u8; 8], file: &Path) -> Option<&'static str> {
    let name = file.file_name()?.to_string_lossy().to_lowercase();
    let is = |start: &[u8]| magic.starts_with(start);
    Some(if is(&[0xed, 0xab, 0xee, 0xdb]) {
        "This is an .rpm file. Dragizy can’t open those yet. If the website also has a .deb, \
         take that one. Otherwise, try your system’s own software app."
    } else if is(b"\x7fELF") && name.ends_with(".appimage") {
        "This is an AppImage. Dragizy can’t open those yet, but it works without installing: \
         allow it to run as a program in its Properties, then open it."
    } else if is(b"MZ") || name.ends_with(".msi") {
        "This is a program for Windows. Look on its website for a Linux version that ends in .deb."
    } else if name.ends_with(".dmg") {
        "This is an app for Mac. Look on its website for a Linux version that ends in .deb."
    } else if is(b"PK\x03\x04") || is(&[0x1f, 0x8b]) || is(b"\xfd7zXZ") || is(b"BZh") {
        "This is a compressed folder, not an app. Look on its website for a file that ends in .deb."
    } else {
        return None;
    })
}

/// Tells `done` how many bytes are left every time more of them are read.
struct Watched<R, F> {
    inner: std::io::Take<R>,
    done: F,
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

fn decompress<'a>(name: &str, data: impl BufRead + 'a) -> Result<Box<dyn Read + 'a>> {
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
        Some("tar") => Box::new(data),
        _ => bail!("This package is packed in a way that is not supported ({name})."),
    })
}

fn read_control(data: impl Read) -> Result<String> {
    for member in tar::Archive::new(data).entries()? {
        let mut member = member.context(NOT_A_DEB)?;
        if member.path()?.file_name().is_some_and(|n| n == "control") {
            let mut text = String::new();
            member.read_to_string(&mut text).context(NOT_A_DEB)?;
            return Ok(text);
        }
    }
    bail!(NOT_A_DEB)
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
