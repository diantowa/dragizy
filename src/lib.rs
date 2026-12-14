//! Installs a .deb for the current user: no root, no dpkg.
//!
//! Opening a package unpacks and checks it but changes nothing the user can see.
//! Installing then only moves a folder, so it feels instant.

mod archive;
mod entry;

use anyhow::{Context, Result, bail, ensure};
use entry::Entry;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

/// Where things go. Tests point this at a scratch folder.
#[derive(Clone, Debug)]
pub struct Dirs {
    pub apps: PathBuf,
    pub bin: PathBuf,
    pub share: PathBuf,
}

impl Dirs {
    pub fn for_user() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        let share = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty());
        Ok(Self {
            apps: home.join(".local/opt"),
            bin: home.join(".local/bin"),
            share: share.map_or_else(|| home.join(".local/share"), PathBuf::from),
        })
    }
}

/// An unpacked and checked package, ready to install. Dropping it cleans up.
#[derive(Debug)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// The name people know it by, such as "Claude".
    pub title: String,
    pub icon: Option<PathBuf>,
    /// The version this one would replace.
    pub installed: Option<String>,
    entries: Vec<Entry>,
    /// The program to run, relative to the package.
    program: PathBuf,
    root: PathBuf,
    dirs: Dirs,
    _staging: TempDir,
}

#[derive(Debug)]
pub struct Installed {
    pub program: PathBuf,
    /// Opens the app the way the menu does.
    pub desktop_file: PathBuf,
}

impl Package {
    /// Error messages from here are meant to be shown to the user.
    pub fn open(deb: &Path, dirs: &Dirs) -> Result<Self> {
        fs::create_dir_all(&dirs.apps)?;
        clean_up(&dirs.apps);
        // Next to the apps, so installing is a rename and SELinux labels come out right.
        let staging = tempfile::Builder::new()
            .prefix(".new.")
            .tempdir_in(&dirs.apps)?;
        let root = staging.path().join("root");
        fs::create_dir(&root)?;
        let control = archive::unpack(deb, &root)?;

        let field = |key: &str| {
            let line = control
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'));
            line.map(|v| v.trim().to_owned())
                .with_context(|| format!("This package has no {key}."))
        };
        let (name, version) = (field("Package")?, field("Version")?);
        let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c);
        ensure!(
            !name.starts_with('.') && !name.is_empty() && name.chars().all(valid),
            "This package has an invalid name."
        );
        let architecture = field("Architecture")?;
        let ours = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        ensure!(
            architecture == ours || architecture == "all",
            "This app is made for another kind of computer ({architecture})."
        );

        let mut entries = Entry::find(&root)?;
        // A package can have helper entries, such as link handlers, that are not the app.
        entries.sort_by_key(|e| e.hidden);
        let main = entries.first().filter(|e| !e.hidden);
        let main =
            main.context("This package is not an app: it has nothing to open from the menu.")?;
        let (title, program) = (main.title.clone(), main.program.clone());
        let icon = find_icon(&root, &main.icon);
        check_program(&root, &program, &title)?;

        Ok(Self {
            installed: installed_version(&name, dirs),
            name,
            version,
            title,
            icon,
            entries,
            program,
            root,
            dirs: dirs.clone(),
            _staging: staging,
        })
    }

    pub fn install(self) -> Result<Installed> {
        self.install_with(|_, _| ())
    }

    /// Calls `report` with how far along it is, from 0 to 1, and what it does now.
    pub fn install_with(self, report: impl Fn(f64, &str)) -> Result<Installed> {
        let home = self.dirs.apps.join(&self.name);
        ensure!(
            !is_running(&home),
            "Quit {} first, then try again.",
            self.title
        );
        ensure!(
            !home.exists() || home.join(".files").is_file(),
            "{} is in the way and was not installed by this app.",
            home.display()
        );

        report(0.15, "Getting the files ready");
        // Everything that can fail on the package's content happens before the old version goes.
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for entry in &self.entries {
            let icon = find_icon(&self.root, &entry.icon).map(|i| self.moved(&i, &home));
            let text = entry.rewritten(&home.join(&entry.program), icon.as_deref());
            files.push((
                self.dirs.share.join("applications").join(&entry.file_name),
                text.into_bytes(),
            ));
        }
        for kind in ["icons", "mime/packages"] {
            let from = self.root.join("usr/share").join(kind);
            for file in files_below(&from)? {
                let to = self.dirs.share.join(kind).join(file.strip_prefix(&from)?);
                files.push((to, fs::read(&file)?));
            }
        }
        let ours = owned_files(&home);
        if let Some((taken, _)) = files
            .iter()
            .find(|(to, _)| to.exists() && !ours.contains(to))
        {
            bail!(
                "{} already exists and belongs to something else.",
                taken.display()
            );
        }

        report(0.5, "Putting the app in place");
        // The old version stays until the new one is in place, and comes back if that fails.
        let old = self._staging.path().join("old");
        if home.exists() {
            fs::rename(&home, &old)?;
        }
        if let Err(e) = fs::rename(&self.root, &home) {
            if old.exists() {
                fs::rename(&old, &home)?;
            }
            return Err(e.into());
        }
        let link = self
            .dirs
            .bin
            .join(self.program.file_name().context("no program name")?);
        let mut list: Vec<PathBuf> = files.iter().map(|(to, _)| to.clone()).collect();
        // Never take over a command the user already has.
        let link_is_free = fs::symlink_metadata(&link).is_err() || ours.contains(&link);
        if link_is_free {
            list.push(link.clone());
        }
        for gone in ours.iter().filter(|f| !list.contains(f)) {
            let _ = fs::remove_file(gone);
        }
        // Written first, so an interrupted install can still be removed cleanly.
        let lines: Vec<_> = list
            .iter()
            .map(|f| f.to_string_lossy().into_owned() + "\n")
            .collect();
        fs::write(home.join(".files"), lines.concat())?;
        fs::write(home.join(".version"), format!("{}\n", self.version))?;
        report(0.75, "Adding it to your apps");
        for (to, content) in &files {
            fs::create_dir_all(to.parent().context("no parent folder")?)?;
            fs::write(to, content)?;
        }
        let program = home.join(&self.program);
        if link_is_free {
            fs::create_dir_all(&self.dirs.bin)?;
            let _ = fs::remove_file(&link);
            symlink(&program, &link)?;
        }
        refresh(&self.dirs);
        Ok(Installed {
            program,
            desktop_file: files[0].0.clone(),
        })
    }

    fn moved(&self, path: &Path, home: &Path) -> PathBuf {
        path.strip_prefix(&self.root)
            .map_or_else(|_| path.to_owned(), |inside| home.join(inside))
    }
}

/// Removes an installed app. Its settings stay.
pub fn remove(name: &str, dirs: &Dirs) -> Result<()> {
    let home = dirs.apps.join(name);
    let plain = Path::new(name)
        .components()
        .eq([Component::Normal(OsStr::new(name))]);
    ensure!(
        plain && home.join(".files").is_file(),
        "{name} is not installed."
    );
    ensure!(!is_running(&home), "Quit {name} first, then try again.");
    for file in owned_files(&home) {
        let _ = fs::remove_file(file);
    }
    fs::remove_dir_all(&home)?;
    refresh(dirs);
    Ok(())
}

pub fn installed_version(name: &str, dirs: &Dirs) -> Option<String> {
    let version = fs::read_to_string(dirs.apps.join(name).join(".version")).ok()?;
    Some(version.trim().to_owned())
}

fn owned_files(home: &Path) -> HashSet<PathBuf> {
    let list = fs::read_to_string(home.join(".files")).unwrap_or_default();
    list.lines().map(PathBuf::from).collect()
}

/// Clears unpacked packages left behind when the app was killed or the power went out.
/// Only old ones: another window may be using a fresh one.
fn clean_up(apps: &Path) {
    let old = |dir: &fs::DirEntry| {
        let age = dir
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t.elapsed());
        matches!(age, Ok(Ok(age)) if age.as_secs() > 24 * 60 * 60)
    };
    for dir in fs::read_dir(apps).into_iter().flatten().flatten() {
        if dir.file_name().to_string_lossy().starts_with(".new.") && old(&dir) {
            let _ = fs::remove_dir_all(dir.path());
        }
    }
}

/// Whether any process runs a program from this folder.
fn is_running(home: &Path) -> bool {
    let Ok(processes) = fs::read_dir("/proc") else {
        return false;
    };
    processes
        .flatten()
        .any(|p| fs::read_link(p.path().join("exe")).is_ok_and(|exe| exe.starts_with(home)))
}

/// Finds out, without running it, whether the program can work outside /usr.
fn check_program(root: &Path, program: &Path, title: &str) -> Result<()> {
    let path = root.join(program);
    let bytes = fs::read(&path)?;

    // A program in its own folder finds its files next to itself. One in /usr/bin may
    // instead have the place of its files built in, and that place will not exist.
    if program.starts_with("usr/bin") || program.starts_with("usr/games") {
        for shared in ["usr/share", "usr/lib"] {
            for folder in fs::read_dir(root.join(shared))
                .into_iter()
                .flatten()
                .flatten()
            {
                let built_in = format!("/{shared}/{}/", folder.file_name().to_string_lossy());
                let standard = [
                    "applications",
                    "icons",
                    "doc",
                    "man",
                    "metainfo",
                    "mime",
                    "pixmaps",
                    "lintian",
                ];
                if !standard.iter().any(|s| folder.file_name() == *s)
                    && contains(&bytes, built_in.as_bytes())
                {
                    bail!("{title} only works when it is installed for the whole system.");
                }
            }
        }
    }

    let Ok(elf) = goblin::elf::Elf::parse(&bytes) else {
        ensure!(
            bytes.starts_with(b"#!"),
            "{title} has a program this computer cannot run."
        );
        return Ok(());
    };
    let known = system_libraries()?;
    let beside = path.parent().context("no program folder")?;
    let bundled = |lib: &str| beside.join(lib).exists() || beside.join("lib").join(lib).exists();
    let missing: Vec<_> = elf
        .libraries
        .iter()
        .filter(|l| !known.contains(**l) && !bundled(l))
        .copied()
        .collect();
    ensure!(
        missing.is_empty(),
        "{title} needs parts this system does not have: {}",
        missing.join(", ")
    );
    Ok(())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn system_libraries() -> Result<HashSet<String>> {
    let out = Command::new("/sbin/ldconfig")
        .arg("-p")
        .output()
        .context("could not run ldconfig")?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect())
}

/// The largest image for an icon name, or the file itself if the entry names one.
fn find_icon(root: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return archive::resolve(root, Path::new(name)).map(|inside| root.join(inside));
    }
    let matches = |f: &PathBuf| {
        let image = f.extension().is_some_and(|e| e == "png" || e == "svg");
        image
            && (f.file_stem() == Some(OsStr::new(name)) || f.file_name() == Some(OsStr::new(name)))
    };
    let mut found = files_below(&root.join("usr/share/icons")).unwrap_or_default();
    found.extend(files_below(&root.join("usr/share/pixmaps")).unwrap_or_default());
    found.into_iter().filter(matches).max_by_key(|f| {
        // Drawings scale to any size; otherwise trust the file size over the folder name.
        (
            f.extension() == Some(OsStr::new("svg")),
            fs::metadata(f).map_or(0, |m| m.len()),
        )
    })
}

fn files_below(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let Ok(children) = fs::read_dir(dir) else {
        return Ok(found);
    };
    for child in children {
        let child = child?;
        // Symbolic links are skipped: they could point anywhere.
        if child.file_type()?.is_dir() {
            found.extend(files_below(&child.path())?);
        } else if child.file_type()?.is_file() {
            found.push(child.path());
        }
    }
    Ok(found)
}

/// Tells the desktop about new menu entries and file types. Both are optional tools.
fn refresh(dirs: &Dirs) {
    let _ = Command::new("update-desktop-database")
        .arg(dirs.share.join("applications"))
        .output();
    if dirs.share.join("mime/packages").is_dir() {
        let _ = Command::new("update-mime-database")
            .arg(dirs.share.join("mime"))
            .output();
    }
}
