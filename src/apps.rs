//! The list of apps that Dragizy installed, whether from a file or from the system.
//! One small text file each, so the window can show all of them in one place.

use crate::{Dirs, history, keys, system::System};
use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    File,
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The package name, which is unique together with the source.
    pub name: String,
    pub title: String,
    pub version: String,
    pub source: Source,
    /// An image file or the name of an icon.
    pub icon: String,
    /// What to open it with. None for a program that is used in a terminal.
    pub entry: Option<PathBuf>,
    /// The commands to type, for such a program.
    pub commands: Vec<String>,
}

impl App {
    /// Every app that is still there, by title.
    pub fn list(dirs: &Dirs) -> Vec<Self> {
        let records = fs::read_dir(folder(dirs)).into_iter().flatten().flatten();
        let mut apps: Vec<_> = records
            .filter_map(|record| {
                let app = Self::read(&record.path())?;
                if !app.is_there(dirs) {
                    // Removed in another way, such as with zypper or by deleting its folder.
                    if app.source == Source::File {
                        crate::clear_leftovers(&app.name, dirs);
                    }
                    let _ = fs::remove_file(record.path());
                    return None;
                }
                if app.source == Source::File && !kept_list(&app.name, dirs).exists() {
                    // Installed by 0.3.0 or older.
                    let _ = keep_list(&app.name, dirs);
                }
                Some(app)
            })
            .collect();
        apps.sort_by_key(|a| a.title.to_lowercase());
        apps
    }

    fn is_there(&self, dirs: &Dirs) -> bool {
        match (self.source, &self.entry) {
            (Source::File, _) => dirs.apps.join(&self.name).join(".files").is_file(),
            (Source::System, Some(entry)) => entry.exists(),
            (Source::System, None) => System::has(&self.name),
        }
    }

    fn read(record: &std::path::Path) -> Option<Self> {
        let file = keys::Keys::read(record)?;
        let get = |key| file.get(key);
        Some(Self {
            name: get("Package")?,
            title: get("Title")?,
            version: get("Version")?,
            source: match get("From")?.as_str() {
                "file" => Source::File,
                "system" => Source::System,
                _ => return None,
            },
            icon: get("Icon").unwrap_or_default(),
            entry: get("Entry").map(PathBuf::from),
            commands: get("Commands")
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        })
    }

    pub fn save(&self, dirs: &Dirs) -> Result<()> {
        let commands = self.commands.join(" ");
        let entry = self.entry.as_ref().map(|e| e.to_string_lossy());
        let mut values = vec![
            ("Package", self.name.as_str()),
            ("Title", &self.title),
            ("Version", &self.version),
            ("From", self.source.as_str()),
            ("Icon", &self.icon),
            ("Commands", &commands),
        ];
        if let Some(entry) = &entry {
            values.push(("Entry", entry));
        }
        fs::create_dir_all(folder(dirs))?;
        fs::write(self.record(dirs), keys::text("App", &values))?;
        Ok(())
    }

    /// Removes the app. Its data and settings stay.
    pub fn remove(&self, dirs: &Dirs) -> Result<()> {
        match self.source {
            Source::File => crate::remove(&self.name, dirs)?,
            Source::System => {
                let system = System::detect().context("This system has no zypper.")?;
                system.remove_app(&self.name, &self.title)?;
                history::add(dirs, "removed", "system", &self.name, &self.version);
                let _ = fs::remove_file(self.record(dirs));
            }
        }
        Ok(())
    }

    fn record(&self, dirs: &Dirs) -> PathBuf {
        record(dirs, self.source, &self.name)
    }
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::System => "system",
        }
    }
}

pub(crate) fn record(dirs: &Dirs, source: Source, name: &str) -> PathBuf {
    folder(dirs).join(format!("{name}.{}", source.as_str()))
}

/// A copy of the list of files outside the app's folder, for when someone deletes that folder.
pub(crate) fn kept_list(name: &str, dirs: &Dirs) -> PathBuf {
    folder(dirs).join(format!("{name}.files"))
}

pub(crate) fn keep_list(name: &str, dirs: &Dirs) -> Result<()> {
    fs::create_dir_all(folder(dirs))?;
    fs::copy(dirs.apps.join(name).join(".files"), kept_list(name, dirs))?;
    Ok(())
}

fn folder(dirs: &Dirs) -> PathBuf {
    dirs.share.join("dragizy/apps")
}
