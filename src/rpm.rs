//! Reads the .rpm format: two lists of tagged values, then a compressed cpio archive.
//! The scripts in the second list are never looked at.

use crate::archive::{DAMAGED, Facts, Kind, Watched, decompress, inside, link};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use std::fs::{self, File, Permissions};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const NAME: u32 = 1000;
const VERSION: u32 = 1001;
const PROCESSOR: u32 = 1022;
const NEEDS: u32 = 1049;
const FORMAT: u32 = 1124;
const PACKED_WITH: u32 = 1125;
const IS_SOURCE: u32 = 1106;

pub fn unpack(
    mut file: BufReader<File>,
    length: u64,
    root: &Path,
    report: &dyn Fn(f64),
) -> Result<Facts> {
    file.seek(SeekFrom::Start(96))?;
    // The first list holds signatures, and is padded so the next starts at a multiple of 8.
    Tags::read(&mut file)?;
    let after = file.stream_position()?;
    file.seek(SeekFrom::Start(after.next_multiple_of(8)))?;
    let tags = Tags::read(&mut file)?;
    ensure!(
        !tags.has(IS_SOURCE),
        "This .rpm holds source code, not an app. Look for one that ends in {}.rpm.",
        std::env::consts::ARCH
    );
    ensure!(
        tags.text(FORMAT).is_none_or(|f| f == "cpio"),
        "This package is packed in a way that is not supported."
    );

    let start = file.stream_position()?;
    let data = Watched {
        inner: file.take(length.saturating_sub(start)),
        done: |left: u64| report((length - left.min(length)) as f64 / length as f64),
    };
    let packed = match tags.text(PACKED_WITH).as_deref() {
        None | Some("gzip") => "gz",
        Some("zstd") => "zst",
        Some("xz") => "xz",
        Some("lzma") => "lzma",
        Some("none" | "identity") => "tar",
        Some(other) => bail!("This package is packed in a way that is not supported ({other})."),
    };
    unpack_cpio(decompress(&format!("data.{packed}"), data)?, root)?;

    let native = if cfg!(target_pointer_width = "64") {
        "(64bit)"
    } else {
        ""
    };
    let processor = tags.text(PROCESSOR).filter(|p| p != "noarch");
    Ok(Facts {
        kind: Kind::Rpm,
        name: tags.text(NAME).context(DAMAGED)?,
        version: tags.text(VERSION).context(DAMAGED)?,
        // `libGL.so.1` without `(64bit)` is the 32-bit one.
        needs_32_bit: processor.is_some()
            && tags
                .list(NEEDS)
                .iter()
                .any(|n| n.starts_with("lib") && n.contains(".so.") && !n.ends_with(native)),
        processor,
    })
}

/// A list of tagged values.
struct Tags {
    /// The tag, where its value starts, and how many there are.
    index: Vec<(u32, usize, usize)>,
    values: Vec<u8>,
}

impl Tags {
    fn read(file: &mut impl Read) -> Result<Self> {
        let mut start = [0; 16];
        file.read_exact(&mut start).context(DAMAGED)?;
        ensure!(start.starts_with(&[0x8e, 0xad, 0xe8, 1]), DAMAGED);
        let (count, size) = (number(&start, 8), number(&start, 12));
        // The limits that rpm itself has.
        ensure!(count < 0x10000 && size <= 256 << 20, DAMAGED);
        let mut index = vec![0; count as usize * 16];
        file.read_exact(&mut index).context(DAMAGED)?;
        let mut values = vec![0; size as usize];
        file.read_exact(&mut values).context(DAMAGED)?;
        let index = index
            .as_chunks::<16>()
            .0
            .iter()
            .map(|e| {
                let at = |i| number(e, i) as usize;
                (number(e, 0), at(8), at(12))
            })
            .collect();
        Ok(Self { index, values })
    }

    fn has(&self, tag: u32) -> bool {
        self.index.iter().any(|(t, _, _)| *t == tag)
    }

    fn list(&self, tag: u32) -> Vec<String> {
        let Some((_, start, count)) = self.index.iter().find(|(t, _, _)| *t == tag) else {
            return Vec::new();
        };
        let values = self.values.get(*start..).unwrap_or_default();
        let texts = values.split(|b| *b == 0).take(*count);
        texts
            .map(|t| String::from_utf8_lossy(t).into_owned())
            .collect()
    }

    fn text(&self, tag: u32) -> Option<String> {
        self.list(tag).into_iter().next()
    }
}

fn number(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Unpacks the files. Links come last, so no file can be written through one of them.
fn unpack_cpio(mut data: impl Read, root: &Path) -> Result<()> {
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    // One file under several names: the content comes with the last of them.
    let mut waiting: HashMap<(u32, u32, u32), Vec<PathBuf>> = HashMap::new();
    loop {
        let mut header = [0; 110];
        data.read_exact(&mut header).context(DAMAGED)?;
        ensure!(matches!(&header[..6], b"070701" | b"070702"), DAMAGED);
        let field = |i: usize| {
            let text = std::str::from_utf8(&header[6 + i * 8..14 + i * 8]).ok();
            text.and_then(|t| u32::from_str_radix(t, 16).ok())
                .context(DAMAGED)
        };
        let (mode, names, size) = (field(1)?, field(4)?, u64::from(field(6)?));
        let id = (field(0)?, field(7)?, field(8)?);
        let name_size = field(11)? as usize;
        ensure!((1..=4096).contains(&name_size), DAMAGED);
        let mut name = vec![0; name_size];
        data.read_exact(&mut name).context(DAMAGED)?;
        skip(&mut data, (110 + name_size as u64).wrapping_neg() % 4)?;
        name.pop();
        if name == b"TRAILER!!!" {
            break;
        }
        let path = inside(Path::new(std::ffi::OsStr::from_bytes(&name))).context(DAMAGED)?;
        let to = root.join(&path);
        let mut content = (&mut data).take(size);
        match mode & 0o170_000 {
            0o040_000 => fs::create_dir_all(&to)?,
            0o120_000 => {
                let mut target = Vec::new();
                content.read_to_end(&mut target)?;
                links.push((path, std::ffi::OsStr::from_bytes(&target).into()));
            }
            0o100_000 if names > 1 && size == 0 => {
                waiting.entry(id).or_default().push(path);
            }
            0o100_000 => {
                fs::create_dir_all(to.parent().context(DAMAGED)?)?;
                let mut file = File::create(&to).context("This package could not be unpacked.")?;
                std::io::copy(&mut content, &mut file)?;
                // No setuid or the like, and always readable by the owner.
                file.set_permissions(Permissions::from_mode(mode & 0o777 | 0o600))?;
                for other in waiting.remove(&id).unwrap_or_default() {
                    let other = root.join(other);
                    fs::create_dir_all(other.parent().context(DAMAGED)?)?;
                    fs::hard_link(&to, other)?;
                }
            }
            // Devices and the like have no place in an app.
            _ => {}
        }
        let left = content.limit();
        ensure!(left == 0 || mode & 0o170_000 != 0o100_000, DAMAGED);
        skip(&mut data, left + size.wrapping_neg() % 4)?;
    }
    for (at, target) in links {
        link(root, &at, &target)?;
    }
    Ok(())
}

fn skip(data: &mut impl Read, count: u64) -> Result<()> {
    std::io::copy(&mut data.take(count), &mut std::io::sink())?;
    Ok(())
}
