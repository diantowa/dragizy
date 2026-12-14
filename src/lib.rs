//! Installs a .deb, .rpm or AppImage for the current user: no root, no package manager.
//!
//! Opening a package unpacks and checks it but changes nothing the user can see.
//! Installing then only moves a folder, so it feels instant.

mod appimage;
pub mod apps;
mod archive;
pub mod check;
mod deb;
mod entry;
pub mod history;
mod keys;
mod rpm;
pub mod system;
pub mod update;

use anyhow::{Context, Result, bail, ensure};
use apps::{App, Source};
use archive::Facts;
pub use archive::Kind;
use entry::Entry;
use std::collections::{HashMap, HashSet};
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
    pub kind: Kind,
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
    /// It is made for the whole system, so the system's own software app may take it.
    pub for_system: bool,
}

impl Package {
    /// Error messages from here are meant to be shown to the user.
    pub fn open(file: &Path, dirs: &Dirs) -> Result<Self> {
        Self::open_with(file, dirs, |_, _| ())
    }

    /// Calls `report` with how far along it is, from 0 to 1, and what it does now.
    pub fn open_with(file: &Path, dirs: &Dirs, report: impl Fn(f64, &str)) -> Result<Self> {
        fs::create_dir_all(&dirs.apps)?;
        clean_up(&dirs.apps);
        // Next to the apps, so installing is a rename and SELinux labels come out right.
        let staging = tempfile::Builder::new()
            .prefix(".new.")
            .tempdir_in(&dirs.apps)?;
        let root = staging.path().join("root");
        fs::create_dir(&root)?;
        let Facts {
            kind,
            mut name,
            mut version,
            processor,
            needs_32_bit,
        } = archive::unpack(file, &root, &|done| {
            report(done * 0.85, "Unpacking the app");
        })?;
        report(0.87, "Looking at what it needs");
        if let Some(processor) = processor.filter(|p| p != std::env::consts::ARCH) {
            bail!("This app is made for another kind of computer ({processor}).");
        }

        let image = kind == Kind::AppImage;
        let mut entries = if image {
            Entry::of_image(&root, Path::new(IMAGE))?
        } else {
            Entry::find(&root)?
        };
        // A package can have helper entries, such as link handlers, that are not the app.
        entries.sort_by_key(|e| e.hidden);
        let main = entries.first().filter(|e| !e.hidden || image);
        if let Some(main) = main.filter(|_| image) {
            name = plain_name(&main.title);
            version = main.version.clone().unwrap_or_default();
            if version.is_empty() {
                version = version_in(file).unwrap_or_default();
            }
            // Some write v1.2, which would read "Version v1.2".
            if let Some(number) = version.strip_prefix('v')
                && number.starts_with(|c: char| c.is_ascii_digit())
            {
                version = number.to_owned();
            }
        }
        ensure!(
            !image || !entries.is_empty(),
            "This AppImage does not say which app is in it, so it can’t go in your app menu."
        );
        let valid = |c: char| c.is_ascii_alphanumeric() || "+-._".contains(c);
        ensure!(
            !name.starts_with('.') && !name.is_empty() && name.chars().all(valid),
            "This package has an invalid name."
        );

        let (title, mut icon, mut programs) = match main {
            Some(main) => {
                let icon = find_icon(&root, &main.icon).or_else(|| image_icon(&root));
                let command = main.program.file_name().context("no program name")?;
                let command = command.to_string_lossy().into_owned();
                let program = vec![(command, main.program.clone())];
                (main.title.clone(), icon, program)
            }
            None => {
                entries.clear();
                (name.clone(), None, commands(&root)?)
            }
        };
        let mut problem = if programs.is_empty() {
            Some(Problem {
                text: "This package is not an app: it has nothing to open or to run.".into(),
                for_system: true,
                ..Problem::default()
            })
        } else {
            check_services(&root, &title)
        };
        if problem.is_none() && needs_32_bit {
            problem = check_32_bit(&title)?;
        }
        if image && let Some(main) = entries.first() {
            let known = system_libraries(true)?;
            let part = appimage::missing_part(file, |l| known.contains_key(l))?;
            problem = match (part, main.inner_program(&root)) {
                (Some(part), _) => Some(missing(&title, vec![part])),
                (None, Some(program)) => check_needs(&root, root.join(program), &title, true)?,
                (None, None) => None,
            };
            // Typed in a terminal it has its short name.
            programs[0].0 = main.command_name().unwrap_or_else(|| name.clone());
        } else {
            for (_, program) in &programs {
                if problem.is_none() {
                    problem = check_program(&root, program, &title)?;
                }
            }
        }

        // The same app from another kind of file takes the place of the old one.
        if let Some(same) = same_app(&name, &title, &entries, dirs) {
            name = same;
        }
        let root = if image {
            report(0.9, "Getting the files ready");
            let whole = staging.path().join("whole");
            icon = wrap_image(file, icon.as_deref(), &whole)?;
            fs::remove_dir_all(&root)?;
            whole
        } else {
            root
        };
        Ok(Self {
            kind,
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
        if self.entries.first().is_none_or(|e| e.terminal) {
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

        if !home.exists() {
            clear_leftovers(&self.name, &self.dirs);
        }

        report(0.15, "Getting the files ready");
        // Everything that can fail on the package's content happens before the old version goes.
        let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for entry in &self.entries {
            let icon = match self.kind {
                Kind::AppImage => self.icon.clone(),
                _ => find_icon(&self.root, &entry.icon),
            };
            let icon = icon.map(|i| self.moved(&i, &home));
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
        let mut ours = owned_files(&home);
        // Dragizy 0.3.0 and older kept the list of files only in the folder that is gone now.
        if !home.exists() && files.iter().any(|(to, _)| leads_into(to, &home)) {
            let entries = self.dirs.share.join("applications");
            let left = files.iter().map(|(to, _)| to);
            ours.extend(
                left.filter(|to| !to.starts_with(&entries) || leads_into(to, &home))
                    .cloned(),
            );
        }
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
            .filter(|(link, _)| {
                fs::symlink_metadata(link).is_err()
                    || ours.contains(link)
                    || leads_into(link, &home)
            })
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
        apps::keep_list(&self.name, &self.dirs)?;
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
    if is_running(&home) {
        let app = App::list(dirs).into_iter().find(|a| a.name == name);
        let title = app.map_or_else(|| name.to_owned(), |a| a.title);
        bail!("Quit {title} first, then try again.");
    }
    for file in owned_files(&home) {
        let _ = fs::remove_file(file);
    }
    let _ = fs::remove_file(apps::kept_list(name, dirs));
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
    listed_files(&home.join(".files"))
}

fn listed_files(list: &Path) -> HashSet<PathBuf> {
    let list = fs::read_to_string(list).unwrap_or_default();
    list.lines().map(PathBuf::from).collect()
}

/// Whether this menu entry or command opens something in the app's folder.
fn leads_into(file: &Path, home: &Path) -> bool {
    match fs::read_link(file) {
        Ok(to) => to.starts_with(home),
        Err(_) => {
            file.extension() == Some(OsStr::new("desktop"))
                && fs::read_to_string(file)
                    .is_ok_and(|text| text.contains(&format!("{}/", home.display())))
        }
    }
}

/// Clears the menu entry, icons and commands of an app whose folder someone deleted by hand.
/// They lead nowhere, and they would be in the way of installing it again.
fn clear_leftovers(name: &str, dirs: &Dirs) {
    let (home, list) = (dirs.apps.join(name), apps::kept_list(name, dirs));
    let files = listed_files(&list);
    // Without the folder for all apps, its disk may just not be there right now.
    if files.is_empty() || home.exists() || !dirs.apps.is_dir() {
        return;
    }
    let checkable =
        |f: &&PathBuf| f.starts_with(&dirs.bin) || f.extension() == Some(OsStr::new("desktop"));
    // The same app may have come back in another way. Then the icons are in use.
    let taken = files
        .iter()
        .filter(checkable)
        .any(|f| fs::symlink_metadata(f).is_ok() && !leads_into(f, &home));
    for file in &files {
        if leads_into(file, &home) || (!taken && !checkable(&file)) {
            let _ = fs::remove_file(file);
        }
    }
    let _ = fs::remove_file(list);
    refresh(dirs);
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

/// What an AppImage is called in its folder. Without a version, so that an app which updates
/// itself puts the new one in the same place.
const IMAGE: &str = "app.AppImage";

/// A folder with the AppImage as it is, and its icon.
fn wrap_image(file: &Path, icon: Option<&Path>, root: &Path) -> Result<Option<PathBuf>> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir(root)?;
    let to = root.join(IMAGE);
    fs::copy(file, &to).context("There is not enough room for this app.")?;
    fs::set_permissions(&to, fs::Permissions::from_mode(0o755))?;
    let Some(icon) = icon else { return Ok(None) };
    let bytes = fs::read(icon)?;
    let kind = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else {
        "svg"
    };
    let to = root.join("icon").with_extension(kind);
    fs::write(&to, bytes)?;
    Ok(Some(to))
}

/// Every AppImage has its icon under this name as well.
fn image_icon(root: &Path) -> Option<PathBuf> {
    let icon = archive::resolve(root, Path::new(".DirIcon")).map(|f| root.join(f))?;
    let start = fs::read(&icon).ok()?;
    (start.starts_with(b"\x89PNG") || contains(&start, b"<svg")).then_some(icon)
}

/// "My App" becomes `my-app`, as most packages would call it.
fn plain_name(title: &str) -> String {
    let letters = title.chars().map(|c| match c {
        c if c.is_ascii_alphanumeric() || c == '.' || c == '+' => c.to_ascii_lowercase(),
        _ => '-',
    });
    let name: String = letters.collect();
    let parts: Vec<_> = name.split('-').filter(|p| !p.is_empty()).collect();
    parts.join("-").trim_start_matches('.').to_owned()
}

/// The version in a file name such as `Obsidian-1.15.1.AppImage`.
fn version_in(file: &Path) -> Option<String> {
    let name = file.file_stem()?.to_string_lossy().into_owned();
    let parts = name.split(['-', '_', ' ']);
    let version = |p: &&str| {
        let number = p.strip_prefix('v').unwrap_or(p);
        number.contains('.') && number.starts_with(|c: char| c.is_ascii_digit())
    };
    let found = parts.into_iter().find(version)?;
    Some(found.trim_start_matches('v').to_owned())
}

/// The name under which this app is installed, if it came from another kind of file then.
fn same_app(name: &str, title: &str, entries: &[Entry], dirs: &Dirs) -> Option<String> {
    let main = entries.first()?;
    let at = dirs.share.join("applications").join(&main.file_name);
    let apps = App::list(dirs).into_iter();
    let mut files = apps.filter(|a| a.source == Source::File);
    let same = files.find(|app| {
        app.name != name
            && app.entry.as_ref().is_some_and(|entry| {
                *entry == at || app.title.to_lowercase() == title.to_lowercase()
            })
    });
    // Unless it is there under its own name too: then that one is meant.
    same.filter(|_| installed_version(name, dirs).is_none())
        .map(|a| a.name)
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
        for_system: true,
    })
}

/// Finds out, without running it, whether the program can work outside /usr.
fn check_program(root: &Path, program: &Path, title: &str) -> Result<Option<Problem>> {
    let problem = |text: String| {
        Ok(Some(Problem {
            text,
            parts: Vec::new(),
            for_system: true,
        }))
    };
    let path = root.join(program);
    let bytes = fs::read(&path)?;

    // A program in its own folder finds its files next to itself. One in /usr/bin may
    // instead have the place of its files built in, and that place will not exist.
    if program.starts_with("usr/bin") || program.starts_with("usr/games") {
        for shared in ["usr/share", "usr/lib", "usr/lib64"] {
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
                    ".build-id",
                    "licenses",
                    "appdata",
                    "bash-completion",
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
    check_needs(root, path, title, false)
}

fn check_needs(root: &Path, program: PathBuf, title: &str, image: bool) -> Result<Option<Problem>> {
    let needs = needs(root, program, image)?;
    if !needs.missing.is_empty() {
        return Ok(Some(missing(title, needs.missing)));
    }
    Ok(needs.newer.map(|newer| Problem {
        text: format!(
            "{title} is made for a newer system than this one. It needs {newer}. Its website \
             may have a version for older systems."
        ),
        ..Problem::default()
    }))
}

fn missing(title: &str, parts: Vec<String>) -> Problem {
    Problem {
        text: format!(
            "{title} needs parts this system does not have: {}",
            parts.join(", ")
        ),
        parts: parts
            .iter()
            .map(|p| {
                if p.contains(".so") {
                    format!("{p}{NATIVE}")
                } else {
                    p.clone()
                }
            })
            .collect(),
        for_system: false,
    }
}

/// How packages mark a library for this kind of processor, next to a plain 32-bit one.
const NATIVE: &str = if cfg!(target_pointer_width = "64") {
    "()(64bit)"
} else {
    ""
};

#[derive(Default)]
struct Needs {
    /// Libraries that neither the system nor the package has.
    missing: Vec<String>,
    /// A version of one that is newer than the system's, such as `GLIBC_2.42`.
    newer: Option<String>,
}

/// Looks through the package's own libraries too: an app often needs something only through
/// one of its plugins. An AppImage sets up its own places for libraries, so there every
/// folder counts.
fn needs(root: &Path, program: PathBuf, image: bool) -> Result<Needs> {
    let known = system_libraries(true)?;
    let mut offers: HashMap<String, HashSet<String>> = HashMap::new();
    let mut needs = Needs::default();
    let mut seen = HashSet::new();
    let mut places: Vec<PathBuf> = Vec::new();
    if image {
        for file in files_below(root)? {
            let library = file
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".so"));
            if let Some(folder) = file.parent().filter(|_| library)
                && !places.iter().any(|p| p == folder)
            {
                places.push(folder.to_owned());
            }
        }
    }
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
        let mut from_system = HashSet::new();
        for library in &elf.libraries {
            let bundled = places.iter().find_map(|place| {
                let inside = place.strip_prefix(root).ok()?.join(library);
                archive::resolve(root, &inside).map(|f| root.join(f))
            });
            match bundled {
                Some(file) if seen.insert((*library).to_owned()) => todo.push(file),
                Some(_) => (),
                None if known.contains_key(*library) => {
                    from_system.insert(*library);
                }
                None if seen.insert((*library).to_owned()) => {
                    needs.missing.push((*library).to_owned());
                }
                None => (),
            }
        }
        for (library, version) in versions(&elf) {
            if needs.newer.is_some() || !from_system.contains(library) {
                continue;
            }
            let offered = offers
                .entry(library.to_owned())
                .or_insert_with(|| offered_versions(&known[library]));
            // Without any the library has no versions at all, which is fine too.
            if !offered.is_empty() && !offered.contains(version) {
                needs.newer = Some(version.to_owned());
            }
        }
    }
    needs.missing.sort();
    Ok(needs)
}

/// The versions of libraries that a program asks for, each with the library.
fn versions<'a>(elf: &goblin::elf::Elf<'a>) -> Vec<(&'a str, &'a str)> {
    let mut found = Vec::new();
    for need in elf.verneed.iter().flat_map(|n| n.iter()) {
        let library = elf.dynstrtab.get_at(need.vn_file);
        for version in need.iter() {
            // Weak ones are optional.
            let weak = version.vna_flags & 2 != 0;
            if let (Some(library), Some(name), false) =
                (library, elf.dynstrtab.get_at(version.vna_name), weak)
            {
                found.push((library, name));
            }
        }
    }
    found
}

fn offered_versions(library: &Path) -> HashSet<String> {
    let bytes = fs::read(library).unwrap_or_default();
    let Ok(elf) = goblin::elf::Elf::parse(&bytes) else {
        return HashSet::new();
    };
    let names = elf.verdef.iter().flat_map(|d| d.iter()).flat_map(|d| {
        // The first is its own name, others are what it builds on.
        d.iter()
            .next()
            .and_then(|a| elf.dynstrtab.get_at(a.vda_name))
    });
    names.map(str::to_owned).collect()
}

/// Steam and older games also need the 32-bit versions of common libraries.
fn check_32_bit(title: &str) -> Result<Option<Problem>> {
    let parts = ["libc.so.6", "libGL.so.1"];
    if system_libraries(false)?.contains_key(parts[0]) {
        return Ok(None);
    }
    Ok(Some(Problem {
        text: format!("{title} needs 32-bit parts this system does not have."),
        parts: parts.map(str::to_owned).to_vec(),
        for_system: false,
    }))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The libraries that the system knows, and where they are.
fn system_libraries(native: bool) -> Result<HashMap<String, PathBuf>> {
    // A few systems have none. Programs that bring everything along still work there.
    let Ok(out) = Command::new("/sbin/ldconfig").arg("-p").output() else {
        return Ok(HashMap::new());
    };
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(text
        .lines()
        .filter(|l| {
            !cfg!(target_pointer_width = "64")
                || l.split("=>").next().unwrap_or(l).contains("64") == native
        })
        .filter_map(|l| {
            let (name, path) = l.split_once(" => ")?;
            Some((name.split_whitespace().next()?.to_owned(), path.into()))
        })
        // The first one listed is the one that is used.
        .rev()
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
