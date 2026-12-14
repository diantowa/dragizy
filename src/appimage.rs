//! Reads the AppImage format: a small program with a squashfs archive behind it.
//! Nothing in it is run. The archive is unpacked only to check it and to find the icon.

use crate::archive::{DAMAGED, Facts, Kind, inside, link};
use anyhow::{Context, Result};
use backhand::{FilesystemReader, InnerNode};
use std::fs::{self, File, Permissions};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// `AI` and a 2 in the part of the file's start that is free to use.
pub fn is_one(magic: &[u8; 12]) -> bool {
    magic.starts_with(b"\x7fELF") && &magic[8..11] == b"AI\x02"
}

pub fn unpack(path: &Path, root: &Path, report: &dyn Fn(f64)) -> Result<Facts> {
    let (processor, start) = runtime(path)?;
    let file = BufReader::with_capacity(1 << 16, File::open(path)?);
    let archive = FilesystemReader::from_reader_with_offset(file, start).context(DAMAGED)?;
    let total = archive.files().count().max(1) as f64;
    let mut links = Vec::new();
    for (i, node) in archive.files().enumerate() {
        report(i as f64 / total);
        let at = inside(&node.fullpath).context(DAMAGED)?;
        let to = root.join(&at);
        match &node.inner {
            InnerNode::Dir(_) => fs::create_dir_all(&to)?,
            InnerNode::Symlink(target) => links.push((at, target.link.clone())),
            InnerNode::File(content) => {
                let mut out = File::create(&to)?;
                std::io::copy(&mut archive.file(content).reader(), &mut out)
                    .context("This AppImage could not be unpacked.")?;
                let mode = u32::from(node.header.permissions) & 0o777 | 0o600;
                out.set_permissions(Permissions::from_mode(mode))?;
            }
            _ => {}
        }
    }
    for (at, target) in links {
        link(root, &at, &target)?;
    }
    Ok(Facts {
        kind: Kind::AppImage,
        name: String::new(),
        version: String::new(),
        processor: Some(processor),
        needs_32_bit: false,
    })
}

/// The processor it is for, and where the archive starts: right after the program.
fn runtime(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut header = [0; 64];
    file.read_exact(&mut header).context(DAMAGED)?;
    let header = goblin::elf::Elf::parse_header(&header).context(DAMAGED)?;
    let processor = match header.e_machine {
        goblin::elf::header::EM_X86_64 => "x86_64",
        goblin::elf::header::EM_AARCH64 => "aarch64",
        goblin::elf::header::EM_386 => "i386",
        _ => "unknown",
    };
    let sections = u64::from(header.e_shentsize) * u64::from(header.e_shnum);
    Ok((processor.to_owned(), header.e_shoff + sections))
}

/// What the small program needs from the system to open its archive, if that is missing.
/// Older ones load a library, newer ones only run a helper.
pub fn missing_part(path: &Path, has_library: impl Fn(&str) -> bool) -> Result<Option<String>> {
    let (_, start) = runtime(path)?;
    let mut program = Vec::new();
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(0))?;
    file.take(start).read_to_end(&mut program)?;
    let library = "libfuse.so.2";
    if crate::contains(&program, library.as_bytes()) {
        return Ok((!has_library(library)).then(|| library.to_owned()));
    }
    let helper = ["fusermount3", "fusermount"];
    let found = helper
        .iter()
        .any(|h| crate::system::find_program(h).is_some());
    Ok((!found).then(|| "fuse3".to_owned()))
}
