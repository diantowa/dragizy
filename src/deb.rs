//! Reads the .deb format: an `ar` file holding two compressed tar files.

use crate::archive::{DAMAGED, Facts, Kind, Watched, decompress};
use anyhow::{Context, Result, bail, ensure};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub fn unpack(
    mut file: BufReader<File>,
    length: u64,
    root: &Path,
    report: &dyn Fn(f64),
) -> Result<Facts> {
    file.seek(SeekFrom::Start(8))?;
    let (mut control, mut unpacked) = (None, false);
    let mut header = [0; 60];
    while !file.fill_buf()?.is_empty() {
        file.read_exact(&mut header).context(DAMAGED)?;
        let text = |range: std::ops::Range<usize>| {
            std::str::from_utf8(&header[range])
                .unwrap_or("")
                .trim()
                .to_owned()
        };
        let name = text(0..16).trim_end_matches('/').to_owned();
        let size: u64 = text(48..58).parse().context(DAMAGED)?;
        let end = file.stream_position()? + size;
        if name.starts_with("control.tar") {
            control = Some(read_control(decompress(&name, (&mut file).take(size))?)?);
        } else if name.starts_with("data.tar") {
            let start = file.stream_position()?;
            let data = Watched {
                inner: (&mut file).take(size),
                done: |left| report((start + size - left) as f64 / length as f64),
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
    ensure!(unpacked, DAMAGED);
    facts(&control.context(DAMAGED)?)
}

fn facts(control: &str) -> Result<Facts> {
    let field = |key: &str| {
        let line = control
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'));
        line.map(|v| v.trim().to_owned())
            .with_context(|| format!("This package has no {key}."))
    };
    let processor = match field("Architecture")?.as_str() {
        "all" => None,
        "amd64" => Some("x86_64".to_owned()),
        "arm64" => Some("aarch64".to_owned()),
        other => Some(other.to_owned()),
    };
    // Steam and older games also need 32-bit parts. Nothing says which, except that they
    // name packages for `i386`.
    let needs_32_bit = control.lines().any(|l| {
        let (key, value) = l.split_once(':').unwrap_or_default();
        matches!(key, "Depends" | "Pre-Depends" | "Recommends") && value.contains("i386")
    });
    Ok(Facts {
        kind: Kind::Deb,
        name: field("Package")?,
        version: plain_version(&field("Version")?),
        processor,
        needs_32_bit,
    })
}

/// `1:2.3.4-5` is 2.3.4 to people: the rest is about the packaging.
fn plain_version(version: &str) -> String {
    let version = version.split_once(':').map_or(version, |(_, v)| v);
    let version = version.rsplit_once('-').map_or(version, |(v, _)| v);
    version.to_owned()
}

fn read_control(data: impl Read) -> Result<String> {
    for member in tar::Archive::new(data).entries()? {
        let mut member = member.context(DAMAGED)?;
        if member.path()?.file_name().is_some_and(|n| n == "control") {
            let mut text = String::new();
            member.read_to_string(&mut text).context(DAMAGED)?;
            return Ok(text);
        }
    }
    bail!(DAMAGED)
}
