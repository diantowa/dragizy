//! Reads the .deb format: an `ar` file holding two compressed tar files.

use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

const NOT_A_DEB: &str = "This file is damaged or is not a .deb package.";

/// Unpacks the package's files into `root` and returns its control text.
pub fn unpack(deb: &Path, root: &Path) -> Result<String> {
    let mut file = BufReader::new(File::open(deb).context("This file could not be opened.")?);
    let mut magic = [0; 8];
    file.read_exact(&mut magic).context(NOT_A_DEB)?;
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
            let mut tar = tar::Archive::new(decompress(&name, (&mut file).take(size))?);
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

fn decompress<'a>(name: &str, data: impl BufRead + 'a) -> Result<Box<dyn Read + 'a>> {
    Ok(match name.rsplit('.').next() {
        Some("xz") => Box::new(liblzma::bufread::XzDecoder::new(data)),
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
