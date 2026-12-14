//! Menu entries (.desktop files): what they run, and how to point them elsewhere.

use crate::archive::resolve;
use crate::files_below;
use anyhow::Result;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Entry {
    pub file_name: OsString,
    pub title: String,
    pub icon: String,
    /// Not shown in menus, such as a handler for links.
    pub hidden: bool,
    /// Relative to the package.
    pub program: PathBuf,
    text: String,
    command: String,
}

impl Entry {
    /// Every entry that runs something from this package.
    pub fn find(root: &Path) -> Result<Vec<Self>> {
        let all = files_below(root)?;
        let usual = fs::read_dir(root.join("usr/share/applications"));
        let usual = usual.into_iter().flatten().flatten();
        let mut entries = Self::read(root, &all, usual.map(|f| f.path()));
        if !entries.iter().any(|e| !e.hidden) {
            // Some packages keep it with the app and let a script put it in place.
            entries = Self::read(root, &all, all.iter().cloned());
        }
        entries.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        entries.dedup_by(|a, b| a.file_name == b.file_name);
        Ok(entries)
    }

    fn read(root: &Path, all: &[PathBuf], files: impl Iterator<Item = PathBuf>) -> Vec<Self> {
        files
            .filter(|f| f.extension().is_some_and(|e| e == "desktop"))
            .filter_map(|file| {
                // It can be a link, but only to a file in the package.
                let real = resolve(root, file.strip_prefix(root).ok()?)?;
                let text = String::from_utf8_lossy(&fs::read(root.join(real)).ok()?).into_owned();
                Self::parse(root, all, file.file_name()?.to_owned(), text)
            })
            .collect()
    }

    fn parse(root: &Path, all: &[PathBuf], file_name: OsString, text: String) -> Option<Self> {
        let main = text
            .split("\n[")
            .find(|g| g.trim_start_matches('[').starts_with("Desktop Entry]"))?;
        let get = |key: &str| {
            let value = main
                .lines()
                .find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('='));
            value.map(|v| v.trim().to_owned())
        };
        let command = split_command(&get("Exec")?).0.to_owned();
        let places = match command.starts_with('/') {
            true => vec![PathBuf::from(&command)],
            false => ["/usr/bin", "/bin", "/usr/games"]
                .iter()
                .map(|d| Path::new(d).join(&command))
                .collect(),
        };
        let program = places
            .iter()
            .find_map(|p| resolve(root, p))
            .filter(|p| root.join(p).is_file())
            .or_else(|| only_program(root, all, &command))?;
        let yes = |key| get(key).is_some_and(|v| v == "true");
        Some(Self {
            title: get("Name")?,
            icon: get("Icon").unwrap_or_default(),
            hidden: yes("NoDisplay") || yes("Hidden"),
            file_name,
            program,
            command,
            text,
        })
    }

    /// The same entry, running `program` and showing `icon`.
    pub fn rewritten(&self, program: &Path, icon: Option<&Path>) -> String {
        let mut out = String::new();
        for line in self.text.lines() {
            let (key, value) = line
                .split_once('=')
                .map_or((line, ""), |(k, v)| (k.trim(), v.trim()));
            match key {
                "Exec" if split_command(value).0 == self.command => {
                    out += &format!("Exec={}{}", quote(program), split_command(value).1);
                }
                // By path: a running desktop does not notice a new icon by its name.
                "Icon" if value == self.icon && icon.is_some() => {
                    out += &format!("Icon={}", icon.unwrap().display());
                }
                // Both need files outside the user's folder.
                "TryExec" | "DBusActivatable" => continue,
                _ => out += line,
            }
            out.push('\n');
        }
        out
    }
}

/// The program with this name, for a package whose script would have linked to it.
fn only_program(root: &Path, all: &[PathBuf], command: &str) -> Option<PathBuf> {
    let name = Path::new(command).file_name()?;
    let runs = |f: &&PathBuf| {
        f.file_name() == Some(name)
            && fs::metadata(f).is_ok_and(|m| m.permissions().mode() & 0o100 != 0)
    };
    let mut found = all.iter().filter(runs);
    let program = found.next()?;
    // With two of them it would be a guess.
    if found.next().is_some() {
        return None;
    }
    program.strip_prefix(root).ok().map(Path::to_owned)
}

/// Splits off the program: `"/opt/My App/app" %U` gives `/opt/My App/app` and ` %U`.
fn split_command(exec: &str) -> (&str, &str) {
    match exec.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        Some(parts) => parts,
        None => exec.split_at(exec.find(char::is_whitespace).unwrap_or(exec.len())),
    }
}

fn quote(path: &Path) -> String {
    // `%` starts a field code even inside quotes.
    let path = path.to_string_lossy().replace('%', "%%");
    if path
        .chars()
        .all(|c| c.is_alphanumeric() || "/._-+%".contains(c))
    {
        return path;
    }
    let escaped: String = path
        .chars()
        .flat_map(|c| "\"`$\\".contains(c).then_some('\\').into_iter().chain([c]))
        .collect();
    // Desktop files unescape backslashes once more before the command is read.
    format!("\"{}\"", escaped.replace('\\', "\\\\"))
}
