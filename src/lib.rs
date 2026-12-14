//! Installs a .deb for the current user: no root, no dpkg.
//!
//! Opening a package unpacks and checks it but changes nothing the user can see.
//! Installing then only moves a folder, so it feels instant.

pub mod apps;
mod archive;
mod entry;
pub mod history;
pub mod system;
pub mod update;

use anyhow::{Context, Result, bail, ensure};
use apps::{App, Source};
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
    /// Why the app would not work here, if so. Installing it is then refused.
    pub problem: Option<Problem>,
    /// Empty for a program that is used in a terminal.
    entries: Vec<Entry>,
    /// What to run, relative to the package, and the command each one gets.
    programs: Vec<(String, PathBuf)>,
    root: PathBuf,
    dirs: Dirs,
    _staging: TempDir,
}

#[derive(Clone, Debug, Default)]
pub struct Problem {
    pub text: String,
    /// What to ask the system for to solve it. Empty if something else is wrong.
    pub parts: Vec<String>,
}

impl Package {
    /// Error messages from here are meant to be shown to the user.
    pub fn open(deb: &Path, dirs: &Dirs) -> Result<Self> {
        Self::open_with(deb, dirs, |_, _| ())
    }

    /// Calls `report` with how far along it is, from 0 to 1, and what it does now.
    pub fn open_with(deb: &Path, dirs: &Dirs, report: impl Fn(f64, &str)) -> Result<Self> {
        fs::create_dir_all(&dirs.apps)?;
        clean_up(&dirs.apps);
        // Next to the apps, so installing is a rename and SELinux labels come out right.
        let staging = tempfile::Builder::new()
            .prefix(".new.")
            .tempdir_in(&dirs.apps)?;
        let root = staging.path().join("root");
        fs::create_dir(&root)?;
        let control = archive::unpack(deb, &root, &|done| {
            report(done * 0.85, "Unpacking the app");
        })?;
        report(0.87, "Looking at what it needs");

        let field = |key: &str| {
            let line = control
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'));
            line.map(|v| v.trim().to_owned())
                .with_context(|| format!("This package has no {key}."))
        };
        let (name, version) = (field("Package")?, plain_version(&field("Version")?));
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
        let (title, icon, programs) = match main {
            Some(main) => {
                let command = main.program.file_name().context("no program name")?;
                let command = command.to_string_lossy().into_owned();
                let program = vec![(command, main.program.clone())];
                (main.title.clone(), find_icon(&root, &main.icon), program)
            }
            None => {
                entries.clear();
                (name.clone(), None, commands(&root)?)
            }
        };
        ensure!(
            !programs.is_empty(),
            "This package is not an app: it has nothing to open or to run."
        );
        let mut problem = check_services(&root, &title);
        if problem.is_none() {
            problem = check_32_bit(&control, &title)?;
        }
        for (_, program) in &programs {
            if problem.is_none() {
                problem = check_program(&root, program, &title)?;
            }
        }

        Ok(Self {
            installed: installed_version(&name, dirs),
            problem,
            name,
            version,
            title,
            icon,
            entries,
            programs,
            root,
            dirs: dirs.clone(),
            _staging: staging,
        })
    }

    /// The commands it adds, if it is used in a terminal instead of opened from the menu.
    pub fn commands(&self) -> Vec<String> {
        let names = self.programs.iter().map(|(name, _)| name.clone());
        if self.entries.is_empty() {
            names.collect()
        } else {
            Vec::new()
        }
    }

    pub fn install(self) -> Result<App> {
        self.install_with(|_, _| ())
    }

    /// Calls `report` with how far along it is, from 0 to 1, and what it does now.
    pub fn install_with(self, report: impl Fn(f64, &str)) -> Result<App> {
        if let Some(problem) = &self.problem {
            bail!("{}", problem.text);
        }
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
        let mut list: Vec<PathBuf> = files.iter().map(|(to, _)| to.clone()).collect();
        let record = apps::record(&self.dirs, Source::File, &self.name);
        list.push(record);
        // Never take over a command the user already has.
        let links: Vec<_> = self
            .programs
            .iter()
            .map(|(name, program)| (self.dirs.bin.join(name), home.join(program)))
            .filter(|(link, _)| fs::symlink_metadata(link).is_err() || ours.contains(link))
            .collect();
        list.extend(links.iter().map(|(link, _)| link.clone()));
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
        fs::create_dir_all(&self.dirs.bin)?;
        for (link, program) in &links {
            let _ = fs::remove_file(link);
            symlink(program, link)?;
        }
        let app = App {
            title: self.title.clone(),
            version: self.version.clone(),
            source: Source::File,
            icon: self.icon.as_ref().map_or_else(String::new, |i| {
                self.moved(i, &home).to_string_lossy().into_owned()
            }),
            entry: self
                .entries
                .first()
                .map(|e| self.dirs.share.join("applications").join(&e.file_name)),
            commands: self.commands(),
            name: self.name.clone(),
        };
        app.save(&self.dirs)?;
        refresh(&self.dirs);
        let action = if self.installed.is_some() {
            "replaced"
        } else {
            "installed"
        };
        history::add(&self.dirs, action, "file", &self.name, &self.version);
        Ok(app)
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
    let version = installed_version(name, dirs).unwrap_or_default();
    fs::remove_dir_all(&home)?;
    refresh(dirs);
    history::add(dirs, "removed", "file", name, &version);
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

/// `1:2.3.4-5` is 2.3.4 to people: the rest is about the packaging.
fn plain_version(version: &str) -> String {
    let version = version.split_once(':').map_or(version, |(_, v)| v);
    let version = version.rsplit_once('-').map_or(version, |(v, _)| v);
    version.to_owned()
}

/// The programs a package puts where a terminal finds them.
fn commands(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    use std::os::unix::fs::PermissionsExt;
    let mut found = Vec::new();
    for place in ["usr/bin", "bin", "usr/games"] {
        for file in fs::read_dir(root.join(place)).into_iter().flatten() {
            let name = file?.file_name();
            let Some(program) = archive::resolve(root, &Path::new(place).join(&name)) else {
                continue;
            };
            let info = fs::metadata(root.join(&program))?;
            let name = name.to_string_lossy().into_owned();
            if info.is_file() && info.permissions().mode() & 0o100 != 0 {
                found.push((name, program));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Drivers, VPNs and servers need parts that run for the whole system.
fn check_services(root: &Path, title: &str) -> Option<Problem> {
    let places = [
        "usr/lib/systemd/system",
        "lib/systemd/system",
        "etc/init.d",
        "usr/lib/modules",
        "lib/modules",
        "usr/src",
    ];
    let has = |place: &str| fs::read_dir(root.join(place)).is_ok_and(|mut d| d.next().is_some());
    places.into_iter().any(has).then(|| Problem {
        text: format!("{title} needs parts that run for the whole system."),
        parts: Vec::new(),
    })
}

/// Finds out, without running it, whether the program can work outside /usr.
fn check_program(root: &Path, program: &Path, title: &str) -> Result<Option<Problem>> {
    let problem = |text: String| {
        Ok(Some(Problem {
            text,
            parts: Vec::new(),
        }))
    };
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
                    return problem(format!(
                        "{title} only works when it is installed for the whole system."
                    ));
                }
            }
        }
    }

    if goblin::elf::Elf::parse(&bytes).is_err() {
        if !bytes.starts_with(b"#!") {
            return problem(format!("{title} has a program this computer cannot run."));
        }
        return Ok(None);
    }
    let missing = missing_libraries(root, path)?;
    if missing.is_empty() {
        return Ok(None);
    }
    Ok(Some(Problem {
        text: format!(
            "{title} needs parts this system does not have: {}",
            missing.join(", ")
        ),
        parts: missing.iter().map(|l| format!("{l}{NATIVE}")).collect(),
    }))
}

/// How packages mark a library for this kind of processor, next to a plain 32-bit one.
const NATIVE: &str = if cfg!(target_pointer_width = "64") {
    "()(64bit)"
} else {
    ""
};

/// Libraries that neither the system nor the package has. Looks through the package's
/// own libraries too: an app often needs something only through one of its plugins.
fn missing_libraries(root: &Path, program: PathBuf) -> Result<Vec<String>> {
    let known = system_libraries(true)?;
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    let mut places: Vec<PathBuf> = Vec::new();
    let mut todo = vec![program];
    while let Some(file) = todo.pop() {
        let bytes = fs::read(&file)?;
        let Ok(elf) = goblin::elf::Elf::parse(&bytes) else {
            continue;
        };
        let beside = file.parent().context("no program folder")?;
        let origin = |path: &str| {
            let inside = path
                .strip_prefix("$ORIGIN")
                .or(path.strip_prefix("${ORIGIN}"))?;
            Some(beside.join(inside.trim_start_matches('/')))
        };
        let listed = elf.runpaths.iter().chain(&elf.rpaths);
        let listed = listed.flat_map(|paths| paths.split(':')).filter_map(origin);
        for place in listed.chain([beside.to_owned(), beside.join("lib")]) {
            if !places.contains(&place) {
                places.push(place);
            }
        }
        for library in &elf.libraries {
            if !seen.insert((*library).to_owned()) {
                continue;
            }
            let bundled = places.iter().find_map(|place| {
                let inside = place.strip_prefix(root).ok()?.join(library);
                archive::resolve(root, &inside).map(|f| root.join(f))
            });
            match bundled {
                Some(file) => todo.push(file),
                None if known.contains(*library) => (),
                None => missing.push((*library).to_owned()),
            }
        }
    }
    missing.sort();
    Ok(missing)
}

/// Steam and older games also need the 32-bit versions of common libraries.
/// Nothing in the package shows which, except that it names packages for `i386`.
fn check_32_bit(control: &str, title: &str) -> Result<Option<Problem>> {
    let needs = control.lines().any(|l| {
        let (key, value) = l.split_once(':').unwrap_or_default();
        matches!(key, "Depends" | "Pre-Depends" | "Recommends") && value.contains("i386")
    });
    let parts = ["libc.so.6", "libGL.so.1"];
    if !needs || system_libraries(false)?.contains(parts[0]) {
        return Ok(None);
    }
    Ok(Some(Problem {
        text: format!("{title} needs 32-bit parts this system does not have."),
        parts: parts.map(str::to_owned).to_vec(),
    }))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn system_libraries(native: bool) -> Result<HashSet<String>> {
    let out = Command::new("/sbin/ldconfig")
        .arg("-p")
        .output()
        .context("could not run ldconfig")?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text
        .lines()
        .filter(|l| {
            !cfg!(target_pointer_width = "64")
                || l.split("=>").next().unwrap_or(l).contains("64") == native
        })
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
    let image = |f: &PathBuf| f.extension().is_some_and(|e| e == "png" || e == "svg");
    let matches = |f: &PathBuf| {
        image(f)
            && (f.file_stem() == Some(OsStr::new(name)) || f.file_name() == Some(OsStr::new(name)))
    };
    let size = |f: &PathBuf| {
        // Drawings scale to any size; otherwise trust the file size over the folder name.
        (
            f.extension() == Some(OsStr::new("svg")),
            fs::metadata(f).map_or(0, |m| m.len()),
        )
    };
    let icons = files_below(&root.join("usr/share/icons")).unwrap_or_default();
    if let Some(icon) = icons.into_iter().filter(matches).max_by_key(size) {
        return Some(icon);
    }
    // Others keep it with the app, sometimes only under the first part of its name.
    let all = files_below(root).unwrap_or_default();
    let start = name.split(['-', '_']).next().unwrap_or(name);
    let similar = |f: &PathBuf| {
        let near = |p: &Path| p.to_string_lossy().to_lowercase().contains("icon");
        let named = f
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(start));
        image(f) && named && f.parent().is_some_and(near)
    };
    // Chrome only has `product_logo_256.png`, next to the program.
    let logo = |f: &PathBuf| {
        let named = f.file_stem().map(|n| n.to_string_lossy().to_lowercase());
        image(f) && f.starts_with(root.join("opt")) && named.is_some_and(|n| n.contains("logo"))
    };
    let largest = |kind: &dyn Fn(&PathBuf) -> bool| {
        let found = all.iter().filter(|f| kind(f)).max_by_key(|f| size(f));
        found.cloned()
    };
    largest(&matches)
        .or_else(|| largest(&similar))
        .or_else(|| largest(&logo))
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
