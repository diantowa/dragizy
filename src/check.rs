//! Looks at a file and at what the system knows about the same app, all in one go.
//! The window and the terminal both start here.

use crate::apps::{App, Source};
use crate::system::{Native, System};
use crate::{Dirs, Package, history};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub struct Checked {
    pub package: Package,
    /// The system's own version of the app.
    pub native: Option<Native>,
    /// What opens that version, if it is installed.
    pub entry: Option<PathBuf>,
    /// What is missing, if the system can add all of it.
    pub parts: Vec<String>,
}

pub fn check(file: &Path, dirs: &Dirs, report: impl Fn(f64, &str)) -> Result<Checked> {
    let package = Package::open_with(file, dirs, &report)?;
    report(0.92, "Asking your system about it");
    let system = System::detect();
    let parts = package.problem.as_ref().map(|p| p.parts.clone());
    let parts = parts.unwrap_or_default();
    let (native, has_parts) = std::thread::scope(|scope| {
        let has = scope.spawn(|| system.as_ref().is_some_and(|s| s.has_parts(&parts)));
        let native = system.as_ref().and_then(|s| s.app(&package.name));
        (native, has.join().unwrap_or(false))
    });
    let installed = native.as_ref().filter(|n| n.installed);
    let entry = installed.and_then(|n| system.as_ref()?.menu_entry(&n.name));
    Ok(Checked {
        parts: if has_parts { parts } else { Vec::new() },
        package,
        native,
        entry,
    })
}

/// Asks the system for the parts a file lacks.
pub fn install_parts(parts: &[String], dirs: &Dirs, report: &dyn Fn(f64, &str)) -> Result<()> {
    let system = System::detect().context("This system has no zypper.")?;
    system.install_parts(parts, report)?;
    for part in parts {
        history::add(dirs, "installed", "system", part, "");
    }
    Ok(())
}

/// Installs the system's own version of the app in a file, and lists it with the others.
pub fn install_native(
    native: &Native,
    file: &Package,
    dirs: &Dirs,
    report: &dyn Fn(f64, &str),
) -> Result<App> {
    let system = System::detect().context("This system has no zypper.")?;
    system.install_app(&native.name, report)?;
    history::add(dirs, "installed", "system", &native.name, &native.version);
    let entry = system.menu_entry(&native.name);
    let text = entry.as_ref().and_then(|e| std::fs::read_to_string(e).ok());
    let icon = text
        .as_deref()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Icon=")));
    let app = App {
        name: native.name.clone(),
        title: file.title.clone(),
        version: native.version.clone(),
        source: Source::System,
        icon: icon.unwrap_or_default().to_owned(),
        commands: if entry.is_none() {
            file.commands()
        } else {
            Vec::new()
        },
        entry,
    };
    app.save(dirs)?;
    Ok(app)
}
