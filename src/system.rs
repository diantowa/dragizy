//! The system's own packages. Only zypper so far; another package manager needs the same
//! four things: find an app, find a library, install, and list a package's menu entries.

use anyhow::{Context, Result, bail};
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub struct System {
    zypper: PathBuf,
}

/// A package in the repositories this system already uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Native {
    pub name: String,
    pub version: String,
    pub repository: String,
    pub installed: bool,
}

impl System {
    /// None if this system has no package manager that Dragizy knows.
    pub fn detect() -> Option<Self> {
        find_program("pkexec")?;
        Some(Self {
            zypper: find_program("zypper")?,
        })
    }

    /// The system's package for an app, which may have another name there:
    /// `thunderbird` is in MozillaThunderbird.
    pub fn app(&self, name: &str) -> Option<Native> {
        pick(self.search(name), name)
    }

    /// Whether the system can supply every one of these parts, such as
    /// `libXss.so.1()(64bit)`. Packages declare their libraries in this form.
    pub fn has_parts(&self, parts: &[String]) -> bool {
        // Each search takes about a second, so they run side by side.
        let found = std::thread::scope(|scope| {
            let searches: Vec<_> = parts
                .iter()
                .map(|part| scope.spawn(move || !self.search(part).is_empty()))
                .collect();
            searches.into_iter().all(|s| s.join().unwrap_or(false))
        });
        !parts.is_empty() && found
    }

    fn search(&self, provides: &str) -> Vec<Native> {
        // A name that could be read as an option or a pattern is not a package name.
        if provides.starts_with('-') || provides.contains(['*', '?', ' ']) {
            return Vec::new();
        }
        let out = Command::new(&self.zypper)
            .args(["--no-refresh", "--non-interactive", "--xmlout"])
            .args(["search", "--details", "--provides", "--match-exact", "--"])
            .arg(provides)
            .stderr(Stdio::null())
            .output();
        out.map_or_else(
            |_| Vec::new(),
            |o| read_search(&String::from_utf8_lossy(&o.stdout)),
        )
    }

    /// Installs an app by its package name.
    pub fn install_app(&self, name: &str, report: &dyn Fn(f64, &str)) -> Result<()> {
        self.install("--name", &[name], report)
    }

    /// Installs whatever packages have these parts.
    pub fn install_parts(&self, parts: &[String], report: &dyn Fn(f64, &str)) -> Result<()> {
        self.install("--capability", parts, report)
    }

    fn install(
        &self,
        kind: &str,
        what: &[impl AsRef<OsStr>],
        report: &dyn Fn(f64, &str),
    ) -> Result<()> {
        // Before the password, which would be asked for nothing.
        if let Some(other) = busy() {
            bail!("{other}");
        }
        report(0.1, "Waiting for your password");
        let mut child = Command::new("pkexec")
            .arg(&self.zypper)
            // Never removes or swaps other packages to make room: it stops instead.
            .args([
                "--non-interactive",
                "install",
                "--no-force-resolution",
                kind,
                "--",
            ])
            .args(what)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let errors = child.stderr.take().context("no errors")?;
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = BufReader::new(errors).read_to_string(&mut text);
            text
        });
        let mut last = String::new();
        let mut names = Vec::new();
        for line in BufReader::new(child.stdout.take().context("no output")?).lines() {
            let line = line?;
            if let Some((part, step)) = read_step(&line, &mut names) {
                report(part, &step);
            } else if line.trim_start().starts_with("Problem") {
                last = line.trim().to_owned();
            } else if last.is_empty() && names.is_empty() {
                report(0.2, "Looking up what it needs");
            }
        }
        let code = child.wait()?.code();
        let errors = errors.join().unwrap_or_default();
        match code {
            // 100 and up are notes, such as "restart the computer later".
            Some(0 | 100..=103) => Ok(()),
            Some(126 | 127) => bail!("The password was not given, so nothing changed."),
            Some(7) => bail!("{}", busy().unwrap_or_else(|| BUSY.into())),
            _ => {
                let reason = errors.lines().rev().find(|l| !l.trim().is_empty());
                let reason = Some(last.as_str()).filter(|l| !l.is_empty()).or(reason);
                bail!(
                    "Your system could not install it. {}",
                    reason.unwrap_or_default().trim()
                )
            }
        }
    }

    pub fn has(name: &str) -> bool {
        let out = Command::new("rpm").args(["-q", "--", name]).output();
        out.is_ok_and(|o| o.status.success())
    }

    /// Removes a package and the extras made only for it, such as its translations.
    /// rpm refuses if anything else needs it, while zypper would remove that as well.
    pub fn remove_app(&self, name: &str, title: &str) -> Result<()> {
        let mut going = vec![name.to_owned()];
        loop {
            let out = Command::new("rpm")
                .args(["-e", "--test", "--"])
                .args(&going)
                .env("LC_ALL", "C")
                .output()?;
            let more = needed_by(&String::from_utf8_lossy(&out.stderr));
            if more.is_empty() {
                break;
            }
            if let Some(other) = more.iter().find(|m| !m.contains(name) || going.contains(m)) {
                bail!("{title} stays, because {other} needs it.");
            }
            going.extend(more);
        }
        if let Some(other) = busy() {
            bail!("{other}");
        }
        let rpm = find_program("rpm").context("This system has no rpm.")?;
        let out = Command::new("pkexec")
            .arg(rpm)
            .args(["-e", "--"])
            .args(&going)
            .output()?;
        match out.status.code() {
            Some(0) => Ok(()),
            Some(126 | 127) => bail!("The password was not given, so nothing changed."),
            _ => bail!(
                "Your system could not remove it. {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        }
    }

    /// The menu entry a package brought, to open it with.
    pub fn menu_entry(&self, name: &str) -> Option<PathBuf> {
        let out = Command::new("rpm")
            .args(["-ql", "--", name])
            .output()
            .ok()?;
        let mut entries: Vec<_> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.starts_with("/usr/share/applications/") && l.ends_with(".desktop"))
            .map(PathBuf::from)
            .filter(|f| {
                fs::read_to_string(f)
                    .is_ok_and(|t| !t.lines().any(|l| l.replace(' ', "") == "NoDisplay=true"))
            })
            .collect();
        // The shortest name is the app itself; longer ones are its extra tools.
        entries.sort_by_key(|f| f.as_os_str().len());
        entries.into_iter().next()
    }
}

/// What a line of zypper's output says about progress, such as
/// `Retrieving: libfoo1-1.2-3.1.x86_64 (repo-oss)  (1/5), 31.2 KiB` or
/// `(1/5) Installing: libfoo1-1.2-3.1.x86_ ....[done]`, which may cut off the name.
/// `names` collects the packages from the first kind of line for use in the second.
fn read_step(line: &str, names: &mut Vec<String>) -> Option<(f64, String)> {
    let line = line.trim();
    let (count, total) = line.split('(').find_map(|part| {
        let (count, total) = part.split_once(')')?.0.split_once('/')?;
        let number = |text: &str| text.trim().parse::<u32>().ok().filter(|n| *n > 0);
        Some((number(count)?, number(total)?))
    })?;
    let part = f64::from(count) / f64::from(total);
    let from = |start: &str| {
        Some(
            line.strip_prefix(start)?
                .split_whitespace()
                .next()?
                .to_owned(),
        )
    };
    if let Some(file) = from("Retrieving:").or_else(|| from("In cache")) {
        // The version and the release are the last two parts.
        let name = file.rsplitn(3, '-').nth(2).unwrap_or(&file).to_owned();
        names.push(name.clone());
        let text = format!("Downloading {name} ({count} of {total})");
        return Some((0.25 + part * 0.35, text));
    }
    let file = line.split_once("Installing: ")?.1;
    let known = names
        .iter()
        .filter(|name| file.starts_with(&format!("{name}-")))
        .max_by_key(|name| name.len());
    let name = known.map_or_else(
        || file.split([' ', '[']).next().unwrap_or(file),
        String::as_str,
    );
    let text = format!("Installing {name} ({count} of {total})");
    Some((0.6 + part * 0.4, text))
}

/// Where a program is, if it is in one of the usual places.
pub fn find_program(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|f| fs::metadata(f).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

const BUSY: &str = "Something else is installing software right now. Try again when it is done.";

/// Says what else is using the system's packages, so the user can find it and finish it.
/// Only one program at a time can, and a forgotten question in a terminal blocks the rest.
fn busy() -> Option<String> {
    let holder = fs::read_to_string("/run/zypp.pid").ok()?;
    let process = PathBuf::from("/proc").join(holder.trim().parse::<u32>().ok()?.to_string());
    // The file stays behind when the program ends, and another one can get its number.
    let name = fs::read_to_string(process.join("comm")).ok()?;
    let command = fs::read(process.join("cmdline")).unwrap_or_default();
    who_is_busy(
        name.trim(),
        &String::from_utf8_lossy(&command).replace('\0', " "),
    )
}

fn who_is_busy(name: &str, command: &str) -> Option<String> {
    let name = name.to_lowercase();
    let command = command.trim();
    // zypper renames its main thread, so the command is what tells.
    if command.split([' ', '/']).any(|word| word == "zypper") {
        Some(format!(
            "“{command}” is still open in a terminal. It may be waiting for your answer. \
             Finish it there, then try again."
        ))
    } else if name.starts_with("packagekit") {
        Some("Your system is busy with its own updates. Try again in a few minutes.".into())
    } else if name.contains("yast") || name.starts_with("y2") || name.contains("myrlyn") {
        Some("The system’s software settings are still open. Close them, then try again.".into())
    } else if name.contains("zypp") {
        Some(BUSY.into())
    } else {
        None
    }
}

/// The package with that very name, or else the only one that stands in for it.
fn pick(found: Vec<Native>, name: &str) -> Option<Native> {
    let best = |name: &str| {
        let same = found.iter().filter(|n| n.name == name);
        same.min_by_key(|n| !n.installed).cloned()
    };
    best(name).or_else(|| {
        let first = &found.first()?.name;
        found
            .iter()
            .all(|n| n.name == *first)
            .then(|| best(first))?
    })
}

/// The packages named in rpm's "is needed by (installed) name-version-release.arch".
fn needed_by(errors: &str) -> Vec<String> {
    let mut names: Vec<_> = errors
        .lines()
        .filter_map(|l| l.split_once("is needed by (installed) "))
        .filter_map(|(_, package)| package.trim().rsplitn(3, '-').nth(2))
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    names
}

fn read_search(xml: &str) -> Vec<Native> {
    let ours = |arch: &str| arch == std::env::consts::ARCH || arch == "noarch";
    xml.lines()
        .filter(|l| l.starts_with("<solvable ") && l.contains("kind=\"package\""))
        .filter_map(|line| {
            let value = |key: &str| {
                let start = line.find(&format!(" {key}=\""))? + key.len() + 3;
                let value = line[start..].split('"').next()?;
                Some(value.replace("&lt;", "<").replace("&amp;", "&"))
            };
            let edition = value("edition")?;
            if !ours(&value("arch")?) {
                return None;
            }
            Some(Native {
                name: value("name")?,
                version: edition
                    .rsplit_once('-')
                    .map_or(edition.as_str(), |(v, _)| v)
                    .to_owned(),
                repository: value("repository")?,
                installed: value("status")? == "installed",
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, status: &str, arch: &str) -> String {
        format!(
            "<solvable status=\"{status}\" name=\"{name}\" kind=\"package\" \
             edition=\"140.1-bp161.1\" arch=\"{arch}\" repository=\"repo-oss (16.1)\"/>\n"
        )
    }

    #[test]
    fn reads_what_still_needs_a_package() {
        let errors = "error: Failed dependencies:\n\
            \tlibXScrnSaver is needed by (installed) bitwarden-2026.11.1-1.x86_64\n\
            \tx = 48.1 is needed by (installed) gnome-shell-x-48.1-160100.2.1.x86_64\n";
        assert_eq!(needed_by(errors), ["bitwarden", "gnome-shell-x"]);
        assert!(needed_by("").is_empty());
    }

    #[test]
    fn finds_an_app_under_another_name() {
        let arch = std::env::consts::ARCH;
        let one = read_search(&row("MozillaThunderbird", "not-installed", arch));
        let found = pick(one, "thunderbird").unwrap();
        assert_eq!(
            (found.name.as_str(), found.version.as_str()),
            ("MozillaThunderbird", "140.1")
        );
        assert!(!found.installed);

        // Two different stand-ins: that is a guess, so offer neither.
        let two = row("a", "not-installed", arch) + &row("b", "not-installed", arch);
        assert_eq!(pick(read_search(&two), "x"), None);
        assert_eq!(pick(read_search(&two), "b").unwrap().name, "b");

        let twice = row("a", "not-installed", arch) + &row("a", "installed", arch);
        assert!(pick(read_search(&twice), "a").unwrap().installed);
        assert!(read_search(&row("a", "installed", "s390x")).is_empty());
    }

    #[test]
    fn says_what_is_in_the_way() {
        let text = super::who_is_busy("zypper", "zypper update ").unwrap();
        assert!(text.starts_with("“zypper update” is still open"), "{text}");
        assert!(super::who_is_busy("packagekitd", "").is_some());
        assert!(super::who_is_busy("firefox", "").is_none(), "an old number");
    }

    #[test]
    fn reads_progress() {
        let mut names = Vec::new();
        let mut step = |line: &str| super::read_step(line, &mut names).map(|(_, text)| text);
        let line = "Retrieving: libdb-4_8-x86-64-v3-4.8.30-160100.2.1.x86_64 (repo-oss (16.1))   (1/2),  31.2 KiB";
        assert_eq!(
            step(line).unwrap(),
            "Downloading libdb-4_8-x86-64-v3 (1 of 2)"
        );
        let line = "In cache zypper-log-1.14.102-160100.1.1.noarch.rpm   (2/2), 145.3 KiB";
        assert_eq!(step(line).unwrap(), "Downloading zypper-log (2 of 2)");
        let line = "( 1/2) Installing: libdb-4_8-x86-64-v3-4.8.30-1601[done]";
        assert_eq!(
            step(line).unwrap(),
            "Installing libdb-4_8-x86-64-v3 (1 of 2)"
        );
        assert!(step("Resolving package dependencies...").is_none());
        assert!(step("Checking for file conflicts: .....[done]").is_none());
    }
}
