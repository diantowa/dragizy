//! Finds out whether there is a newer Dragizy, and installs it when asked to.

use crate::Dirs;
use anyhow::{Context, Result, bail};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The same script people install Dragizy with, so there is one way to do it. It checks the
/// download and tries the new version before that replaces the old one.
const INSTALL: &str = include_str!("../site/install");

/// Where the install script puts Dragizy.
pub fn program(dirs: &Dirs) -> PathBuf {
    dirs.bin.join("dragizy")
}

/// The newest version, such as `0.2.1`, if it is newer than this one. Asks GitHub at most
/// once a day. None as well if that fails: being offline is not worth a message.
pub fn available(dirs: &Dirs) -> Option<String> {
    // A Dragizy from a distribution, or one being worked on, is updated in another way.
    if std::env::current_exe().ok()? != fs::canonicalize(program(dirs)).ok()? {
        return None;
    }
    let known = dirs.share.join("dragizy/latest");
    let checked = fs::metadata(&known).and_then(|m| m.modified()).ok();
    // A date in the future, from a clock that was wrong, counts as long ago.
    let fresh = checked.is_some_and(|at| {
        let age = SystemTime::now().duration_since(at);
        age.is_ok_and(|age| age < DAY)
    });
    let latest = if fresh {
        fs::read_to_string(&known).ok()?.trim().to_owned()
    } else {
        let latest = ask()?;
        fs::create_dir_all(known.parent()?).ok()?;
        fs::write(&known, format!("{latest}\n")).ok()?;
        latest
    };
    is_newer(&latest, env!("CARGO_PKG_VERSION")).then_some(latest)
}

/// What changed in a version.
pub fn notes(version: &str) -> String {
    format!("{REPOSITORY}/releases/tag/v{version}")
}

/// GitHub sends `releases/latest` on to the newest release, so the address is the answer.
fn ask() -> Option<String> {
    let out = Command::new("curl")
        .args(["--proto", "=https", "--tlsv1.2", "--max-time", "10"])
        .args(["-fsSI", "-o", "/dev/null", "-w", "%{redirect_url}"])
        .arg(format!("{REPOSITORY}/releases/latest"))
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let address = String::from_utf8(out.stdout).ok()?;
    let version = address.rsplit_once("/tag/v")?.1.to_owned();
    numbers(&version).map(|_| version)
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Result<Vec<u32>, _> = version.split('.').map(str::parse).collect();
    parts.ok()?.try_into().ok()
}

fn is_newer(version: &str, than: &str) -> bool {
    match (numbers(version), numbers(than)) {
        (Some(version), Some(than)) => version > than,
        _ => false,
    }
}

/// Puts this version in place of the installed one. The running one keeps working.
pub fn install(version: &str) -> Result<()> {
    let mut child = Command::new("sh")
        .arg("-s")
        .env("DRAGIZY_VERSION", format!("v{version}"))
        // Without a window it stays that way. With one, the script looks at the system.
        .envs((!cfg!(feature = "window")).then_some(("DRAGIZY_KIND", "terminal")))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().context("no input")?;
    input.write_all(INSTALL.as_bytes())?;
    drop(input);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let errors = String::from_utf8_lossy(&out.stderr);
        let reason = errors.lines().rev().find(|l| !l.trim().is_empty());
        let reason = reason.unwrap_or("no reason given");
        let reason = reason.trim_start_matches("dragizy install: ");
        bail!("Not updated: {reason}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(is_newer("0.2.10", "0.2.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"), "never goes back");
        assert!(!is_newer("0.3", "0.2.0"));
        assert!(!is_newer("0.3.0-beta", "0.2.0"));
    }
}
