//! What was installed, when and from where: one line of text each, only on this computer.

use crate::Dirs;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

pub fn file(dirs: &Dirs) -> PathBuf {
    dirs.share.join("dragizy/history.tsv")
}

/// A history that cannot be written never stops an install.
pub fn add(dirs: &Dirs, action: &str, from: &str, name: &str, version: &str) {
    // The local time, which the standard library can't tell.
    let now = Command::new("date").arg("+%Y-%m-%d %H:%M").output();
    let now = now.map_or_else(
        |_| "?".into(),
        |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
    );
    let fields = [now.as_str(), action, name, version, from];
    let line = fields.map(|f| f.replace(['\t', '\n'], " ")).join("\t") + "\n";
    let file = file(dirs);
    let _ = file.parent().map(fs::create_dir_all);
    let _ = File::options()
        .create(true)
        .append(true)
        .open(file)
        .and_then(|mut f| f.write_all(line.as_bytes()));
}
