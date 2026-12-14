use dragizy::apps::App;
use dragizy::{Dirs, Kind, Package, installed_version, remove};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

struct Home {
    dir: TempDir,
    dirs: Dirs,
}

impl Home {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let at = |p: &str| dir.path().join(p);
        let dirs = Dirs {
            apps: at("opt"),
            bin: at("bin"),
            share: at("share"),
        };
        Self { dir, dirs }
    }

    fn deb(&self, control: &str, files: &[(&str, &[u8], u32)], links: &[(&str, &str)]) -> PathBuf {
        let mut data = tar::Builder::new(Vec::new());
        for (path, content, mode) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(*mode);
            data.append_data(&mut header, path, *content).unwrap();
        }
        for (path, target) in links {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            data.append_link(&mut header, path, target).unwrap();
        }
        let mut meta = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(control.len() as u64);
        header.set_mode(0o644);
        meta.append_data(&mut header, "./control", control.as_bytes())
            .unwrap();

        let path = self.dir.path().join("test.deb");
        let mut out = fs::File::create(&path).unwrap();
        out.write_all(b"!<arch>\n").unwrap();
        let members = [
            ("debian-binary", b"2.0\n".to_vec()),
            ("control.tar", meta.into_inner().unwrap()),
            ("data.tar.gz", gz(&data.into_inner().unwrap())),
        ];
        for (name, content) in members {
            writeln!(
                out,
                "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`",
                0,
                0,
                0,
                100644,
                content.len()
            )
            .unwrap();
            out.write_all(&content).unwrap();
            if content.len() % 2 == 1 {
                out.write_all(b"\n").unwrap();
            }
        }
        path
    }

    /// An app like most Electron ones: a folder in /opt and a link in /usr/bin.
    fn app(&self, version: &str, extra: &[(&str, &[u8], u32)]) -> PathBuf {
        let entry =
            b"[Desktop Entry]\nName=My App\nExec=my-app %U\nIcon=my-app\nTryExec=my-app\n\n\
                      [Desktop Action New]\nName=New\nExec=my-app --new\n";
        let mut files: Vec<(&str, &[u8], u32)> = vec![
            ("./opt/My App/my-app", b"#!/bin/sh\necho hi\n", 0o4755),
            ("./usr/share/applications/my-app.desktop", entry, 0o644),
            (
                "./usr/share/icons/hicolor/16x16/apps/my-app.png",
                b"small",
                0o644,
            ),
            (
                "./usr/share/icons/hicolor/256x256/apps/my-app.png",
                b"much larger",
                0o644,
            ),
        ];
        files.extend(extra);
        self.deb(
            &control(version),
            &files,
            &[("./usr/bin/my-app", "/opt/My App/my-app")],
        )
    }

    /// Files are a path, the content and the mode; a link has mode 0o120777.
    fn rpm(&self, processor: &str, needs: &[&str], files: &[(&str, &[u8], u32)]) -> PathBuf {
        let mut data = Vec::new();
        let mut add = |name: &str, content: &[u8], mode: u32| {
            let zero = 0;
            let (size, name_size) = (content.len(), name.len() + 1);
            data.extend(
                format!(
                    "070701{zero:08x}{mode:08x}{zero:08x}{zero:08x}{:08x}{zero:08x}{size:08x}\
                     {zero:08x}{zero:08x}{zero:08x}{zero:08x}{name_size:08x}{zero:08x}",
                    1
                )
                .as_bytes(),
            );
            data.extend(name.as_bytes());
            data.push(0);
            data.resize(data.len().next_multiple_of(4), 0);
            data.extend(content);
            data.resize(data.len().next_multiple_of(4), 0);
        };
        for (path, content, mode) in files {
            let mode = if mode & 0o170_000 == 0 {
                0o100_000 | mode
            } else {
                *mode
            };
            add(path, content, mode);
        }
        add("TRAILER!!!", b"", 0);

        let mut out = vec![0xed, 0xab, 0xee, 0xdb, 3, 0, 0, 0];
        out.resize(96, 0);
        out.extend(tags(&[(1000, &["signature"])]));
        out.resize(out.len().next_multiple_of(8), 0);
        out.extend(tags(&[
            (1000, &["my-app"]),
            (1001, &["2.0"]),
            (1022, &[processor]),
            (1049, needs),
            (1124, &["cpio"]),
            (1125, &["gzip"]),
        ]));
        out.extend(gz(&data));
        let path = self.dir.path().join("test.rpm");
        fs::write(&path, out).unwrap();
        path
    }

    /// A program of 64 bytes with an archive behind it.
    fn image(&self, name: &str, entry: &str) -> PathBuf {
        let mut header = vec![0; 64];
        header[..11].copy_from_slice(b"\x7fELF\x02\x01\x01\0AI\x02");
        header[16] = 2;
        header[18] = if cfg!(target_arch = "aarch64") {
            183
        } else {
            62
        };
        header[40] = 64;
        header[58] = 64;
        let mut archive = backhand::FilesystemWriter::default();
        let mode = backhand::NodeHeader::new(0o755, 0, 0, 0);
        let mut add = |path: &str, content: &[u8]| {
            let content = std::io::Cursor::new(content.to_vec());
            archive.push_file(content, path, mode).unwrap();
        };
        add("my-app.desktop", entry.as_bytes());
        add("my-app.png", b"\x89PNG picture");
        add("AppRun", b"#!/bin/sh\n");
        let path = self.dir.path().join(name);
        let mut out = std::io::Cursor::new(Vec::new());
        archive.write(&mut out).unwrap();
        fs::write(&path, [header, out.into_inner()].concat()).unwrap();
        path
    }

    fn open(&self, deb: &Path) -> Result<Package, String> {
        Package::open(deb, &self.dirs).map_err(|e| e.to_string())
    }

    /// Everything on disk except the package itself and generated caches.
    fn left(&self) -> Vec<String> {
        let out = std::process::Command::new("find")
            .arg(self.dir.path())
            .args(["!", "-type", "d"])
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        text.lines()
            .filter(|l| {
                !l.ends_with("test.deb")
                    && !l.ends_with("test.rpm")
                    && !l.ends_with("1.5.AppImage")
                    && !l.contains("mimeinfo.cache")
                    && !l.ends_with("history.tsv")
            })
            .map(str::to_owned)
            .collect()
    }
}

fn control(version: &str) -> String {
    format!("Package: my-app\nVersion: {version}\nArchitecture: all\nDescription: x\n")
}

/// A list of tagged texts as rpm writes them.
fn tags(values: &[(u32, &[&str])]) -> Vec<u8> {
    let (mut index, mut store) = (Vec::new(), Vec::new());
    for (tag, texts) in values {
        for part in [*tag, 8, store.len() as u32, texts.len() as u32] {
            index.extend(part.to_be_bytes());
        }
        for text in *texts {
            store.extend(text.as_bytes());
            store.push(0);
        }
    }
    let mut out = vec![0x8e, 0xad, 0xe8, 1, 0, 0, 0, 0];
    out.extend((values.len() as u32).to_be_bytes());
    out.extend((store.len() as u32).to_be_bytes());
    [out, index, store].concat()
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn installs_updates_and_removes_without_leftovers() {
    let home = Home::new();
    let package = home
        .open(&home.app(
            "1.0",
            &[("./usr/share/icons/hicolor/16x16/apps/old.png", b"x", 0o644)],
        ))
        .unwrap();
    assert_eq!(
        (package.title.as_str(), package.installed.as_deref()),
        ("My App", None)
    );
    assert_eq!(
        fs::read(package.icon.as_ref().unwrap()).unwrap(),
        b"much larger"
    );
    let installed = package.install().unwrap();

    let program = home.dirs.apps.join("my-app/opt/My App/my-app");
    assert_eq!(
        fs::read_link(home.dirs.bin.join("my-app")).unwrap(),
        program
    );
    let entry = fs::read_to_string(installed.entry.as_ref().unwrap()).unwrap();
    assert!(
        entry.contains(&format!("Exec=\"{}\" %U\n", program.display())),
        "{entry}"
    );
    assert!(
        entry.contains(&format!("Exec=\"{}\" --new\n", program.display())),
        "{entry}"
    );
    assert!(
        entry.contains("256x256/apps/my-app.png\n") && !entry.contains("TryExec"),
        "{entry}"
    );
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(&program).unwrap().permissions().mode();
    assert_eq!(mode & 0o7100, 0o100, "runs, but without setuid");

    let package = home.open(&home.app("2.0", &[])).unwrap();
    assert_eq!(package.installed.as_deref(), Some("1.0"));
    package.install().unwrap();
    assert_eq!(
        installed_version("my-app", &home.dirs).as_deref(),
        Some("2.0")
    );
    assert!(!home.left().iter().any(|f| f.ends_with("old.png")));

    remove("my-app", &home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
    assert!(remove("my-app", &home.dirs).is_err());
    assert!(remove("..", &home.dirs).is_err());
}

#[test]
fn opening_changes_nothing() {
    let home = Home::new();
    drop(home.open(&home.app("1.0", &[])).unwrap());
    assert_eq!(home.left(), Vec::<String>::new());
}

#[test]
fn leaves_other_peoples_files_alone() {
    let home = Home::new();
    fs::create_dir_all(&home.dirs.bin).unwrap();
    fs::write(home.dirs.bin.join("my-app"), "mine").unwrap();
    home.open(&home.app("1.0", &[])).unwrap().install().unwrap();
    remove("my-app", &home.dirs).unwrap();
    assert_eq!(fs::read(home.dirs.bin.join("my-app")).unwrap(), b"mine");

    let entry = home.dirs.share.join("applications/my-app.desktop");
    fs::write(&entry, "mine").unwrap();
    let error = home
        .open(&home.app("1.0", &[]))
        .unwrap()
        .install()
        .unwrap_err();
    assert!(error.to_string().contains("belongs to something else"));
    assert_eq!(fs::read(&entry).unwrap(), b"mine");
}

#[test]
fn installs_again_after_someone_deleted_the_folder() {
    let home = Home::new();
    let folder = home.dirs.apps.join("my-app");
    let entry = home.dirs.share.join("applications/my-app.desktop");
    let list = home.dirs.share.join("dragizy/apps/my-app.files");
    let command = home.dirs.bin.join("my-app");
    let install = || home.open(&home.app("1.0", &[])).unwrap().install();

    // Straight away, and after Dragizy was open in between.
    for look in [false, true] {
        install().unwrap();
        fs::remove_dir_all(&folder).unwrap();
        if look {
            assert_eq!(App::list(&home.dirs), []);
            assert!(!entry.exists());
            assert!(fs::symlink_metadata(&command).is_err());
        }
    }
    // Installed by 0.3.0, which kept no second list.
    install().unwrap();
    fs::remove_file(&list).unwrap();
    fs::remove_dir_all(&folder).unwrap();
    install().unwrap();
    assert!(command.exists());
    // Looking at the list adds the second one.
    fs::remove_file(&list).unwrap();
    assert_eq!(App::list(&home.dirs).len(), 1);
    assert!(list.exists());
    remove("my-app", &home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());

    // Not if the menu entry is someone else's by now.
    install().unwrap();
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&entry, "mine").unwrap();
    assert_eq!(App::list(&home.dirs), []);
    assert_eq!(fs::read(&entry).unwrap(), b"mine");
    assert!(install().is_err());
}

#[test]
fn says_why_a_package_will_not_work() {
    let home = Home::new();
    let entry = (
        "./usr/share/applications/a.desktop",
        &b"[Desktop Entry]\nName=Tool\nExec=tool\n"[..],
        0o644,
    );
    let fails = |control: &str, files: &[(&str, &[u8], u32)]| match home.open(&home.deb(
        control,
        files,
        &[],
    )) {
        Ok(package) => package.problem.clone().expect("a problem").text,
        Err(error) => error,
    };

    assert!(fails(&control("1"), &[("./usr/lib/libx.so", b"x", 0o644)]).contains("not an app"));
    assert!(
        fails(&control("1").replace("all", "mips"), &[entry]).contains("another kind of computer")
    );
    assert!(fails(&control("1").replace("my-app", "../x"), &[entry]).contains("invalid name"));
    let built_in = [
        entry,
        (
            "./usr/bin/tool",
            &b"#!/bin/sh\nexec python3 /usr/share/tool/main.py\n"[..],
            0o755,
        ),
        ("./usr/share/tool/main.py", &b""[..], 0o644),
    ];
    assert!(fails(&control("1"), &built_in).contains("whole system"));

    let broken = home.dir.path().join("broken.deb");
    fs::write(&broken, "hello").unwrap();
    assert!(home.open(&broken).unwrap_err().contains("not an app"));
    let whole = fs::read(home.app("1.0", &[])).unwrap();
    fs::write(&broken, &whole[..whole.len() / 2]).unwrap();
    assert!(home.open(&broken).is_err());
    fs::remove_file(&broken).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
}

#[test]
fn links_cannot_lead_out_of_the_package() {
    let home = Home::new();
    let entry = b"[Desktop Entry]\nName=Evil\nExec=evil\n";
    let files: [(&str, &[u8], u32); 1] = [("./usr/share/applications/evil.desktop", entry, 0o644)];
    let deb = home.deb(
        &control("1"),
        &files,
        &[("./usr/bin/evil", "../../../../../../bin/sh")],
    );
    let problem = home.open(&deb).unwrap().problem.unwrap();
    assert!(problem.text.contains("not an app"));
}

#[test]
fn clears_old_leftovers_only() {
    let home = Home::new();
    let (old, fresh) = (
        home.dirs.apps.join(".new.old"),
        home.dirs.apps.join(".new.fresh"),
    );
    for dir in [&old, &fresh] {
        fs::create_dir_all(dir.join("root")).unwrap();
    }
    let two_days = std::time::Duration::from_secs(2 * 24 * 60 * 60);
    let then = std::time::SystemTime::now() - two_days;
    fs::File::open(&old).unwrap().set_modified(then).unwrap();
    Package::open(&home.app("1.0", &[]), &home.dirs).unwrap();
    assert!(!old.exists() && fresh.exists());
}

#[test]
fn lists_what_it_installed() {
    use dragizy::apps::Source;
    use dragizy::history;
    let home = Home::new();
    assert!(App::list(&home.dirs).is_empty());
    let app = home.open(&home.app("1.0", &[])).unwrap().install().unwrap();
    assert_eq!((app.title.as_str(), app.source), ("My App", Source::File));
    assert!(Path::new(&app.icon).is_file() && app.commands.is_empty());
    assert_eq!(App::list(&home.dirs), std::slice::from_ref(&app));

    app.remove(&home.dirs).unwrap();
    assert!(App::list(&home.dirs).is_empty());
    assert_eq!(home.left(), Vec::<String>::new());

    let history = fs::read_to_string(history::file(&home.dirs)).unwrap();
    let lines: Vec<_> = history
        .lines()
        .map(|l| l.split_once('\t').unwrap().1)
        .collect();
    assert_eq!(
        lines,
        ["installed\tmy-app\t1.0\tfile", "removed\tmy-app\t1.0\tfile"]
    );
}

#[test]
fn installs_terminal_programs() {
    let home = Home::new();
    let files: [(&str, &[u8], u32); 3] = [
        ("./usr/bin/tool", b"#!/bin/sh\n", 0o755),
        ("./usr/bin/notes.txt", b"not a program", 0o644),
        ("./usr/lib/tool/real", b"#!/bin/sh\n", 0o755),
    ];
    let deb = home.deb(
        &control("1"),
        &files,
        &[("./usr/bin/tool2", "../lib/tool/real")],
    );
    let package = home.open(&deb).unwrap();
    assert_eq!(package.commands(), ["tool", "tool2"]);
    let app = package.install().unwrap();
    assert_eq!((app.entry.as_ref(), app.commands.len()), (None, 2));
    assert!(home.dirs.bin.join("tool2").is_file());
    app.remove(&home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
}

#[test]
fn leaves_whole_system_software_to_the_system() {
    let home = Home::new();
    let files: [(&str, &[u8], u32); 2] = [
        ("./usr/bin/vpn", b"#!/bin/sh\n", 0o755),
        ("./lib/systemd/system/vpn.service", b"", 0o644),
    ];
    let package = home.open(&home.deb(&control("1"), &files, &[])).unwrap();
    assert!(
        package
            .problem
            .as_ref()
            .unwrap()
            .text
            .contains("whole system")
    );
    assert!(package.install().is_err());
    assert_eq!(home.left(), Vec::<String>::new());
}

#[test]
fn understands_packages_that_count_on_their_script() {
    // The menu entry is next to the app, and nothing links to the program.
    let home = Home::new();
    let entry = b"[Desktop Entry]\nName=Player\nExec=player %U\nIcon=player-client\n";
    let files: [(&str, &[u8], u32); 4] = [
        ("./opt/player/player", b"#!/bin/sh\n", 0o755),
        ("./opt/player/player.desktop", entry, 0o644),
        ("./opt/player/icons/player-linux-16.png", b"small", 0o644),
        ("./opt/player/icons/player-linux-512.png", b"larger", 0o644),
    ];
    let package = home
        .open(&home.deb(&control("1:2.0-3"), &files, &[]))
        .unwrap();
    assert_eq!(
        (package.title.as_str(), package.version.as_str()),
        ("Player", "2.0")
    );
    assert!(
        package
            .icon
            .as_ref()
            .unwrap()
            .ends_with("player-linux-512.png")
    );
    let app = package.install().unwrap();
    let text = fs::read_to_string(app.entry.as_ref().unwrap()).unwrap();
    assert!(text.contains("my-app/opt/player/player %U"), "{text}");
    app.remove(&home.dirs).unwrap();

    // The menu entry is a link to one elsewhere in the package.
    let files = [
        ("./opt/player/player", &b"#!/bin/sh\n"[..], 0o755),
        ("./opt/player/p.desktop", &entry[..], 0o644),
    ];
    let link = (
        "./usr/share/applications/p.desktop",
        "/opt/player/p.desktop",
    );
    let package = home
        .open(&home.deb(&control("1"), &files, &[link]))
        .unwrap();
    assert_eq!(package.title, "Player");
}

#[test]
fn explains_other_kinds_of_files() {
    let home = Home::new();
    let cases: [(&str, &[u8], &str); 6] = [
        (
            "a.rpm",
            b"\xed\xab\xee\xdb\x03\x00\x00\x00 cut off",
            "damaged",
        ),
        (
            "a.AppImage",
            b"\x7fELF\x02\x01\x01\x00 and more",
            "very old kind",
        ),
        (
            "a",
            b"\x7fELF\x02\x01\x01\x00 and more",
            "without an installer",
        ),
        (
            "setup.exe",
            b"MZ\x90\x00\x03\x00\x00\x00 and more",
            "Windows",
        ),
        (
            "a.zip",
            b"PK\x03\x04\x14\x00\x00\x00 and more",
            "compressed folder",
        ),
        ("a.txt", b"only some text", "not an app"),
    ];
    for (name, content, expected) in cases {
        let file = home.dir.path().join(name);
        fs::write(&file, content).unwrap();
        let error = home.open(&file).unwrap_err();
        assert!(error.contains(expected), "{name}: {error}");
    }
}

const ENTRY: &[u8] = b"[Desktop Entry]\nName=My App\nExec=my-app %U\nIcon=my-app\n";

fn rpm_files() -> Vec<(&'static str, &'static [u8], u32)> {
    vec![
        ("./opt/my-app", b"", 0o040_755),
        ("./opt/my-app/my-app", b"#!/bin/sh\n", 0o4755),
        ("./usr/bin/my-app", b"/opt/my-app/my-app", 0o120_777),
        ("./usr/share/applications/my-app.desktop", ENTRY, 0o644),
        (
            "./usr/share/icons/hicolor/64x64/apps/my-app.png",
            b"icon",
            0o644,
        ),
    ]
}

#[test]
fn installs_and_removes_an_rpm() {
    let home = Home::new();
    let package = home.open(&home.rpm("noarch", &[], &rpm_files())).unwrap();
    assert_eq!(
        (
            package.kind,
            package.title.as_str(),
            package.version.as_str()
        ),
        (Kind::Rpm, "My App", "2.0")
    );
    package.install().unwrap();
    let program = fs::metadata(home.dirs.apps.join("my-app/opt/my-app/my-app")).unwrap();
    assert_eq!(program.permissions().mode() & 0o7777, 0o755);
    assert!(home.dirs.bin.join("my-app").exists());
    remove("my-app", &home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
}

#[test]
fn an_rpm_can_not_write_outside_its_folder() {
    let home = Home::new();
    let outside = home.rpm("noarch", &[], &[("../../evil", b"x", 0o644)]);
    assert!(home.open(&outside).unwrap_err().contains("damaged"));

    // A link first, then a file through it.
    let place = home.dir.path().to_str().unwrap().to_owned();
    let through: [(&str, &[u8], u32); 2] = [
        ("./out", place.as_bytes(), 0o120_777),
        ("./out/evil", b"x", 0o644),
    ];
    assert!(home.open(&home.rpm("noarch", &[], &through)).is_err());
    assert!(!home.dir.path().join("evil").exists());
}

#[test]
fn refuses_an_rpm_for_another_computer() {
    let home = Home::new();
    let other = home.rpm("s390x", &[], &rpm_files());
    assert!(home.open(&other).unwrap_err().contains("s390x"));
}

#[test]
fn installs_an_appimage_whole_and_keeps_the_file() {
    let home = Home::new();
    let entry = "[Desktop Entry]\nName=My App\nExec=AppRun --x %U\nIcon=my-app\n";
    let file = home.image("My-App-1.5.AppImage", entry);
    let package = home.open(&file).unwrap();
    assert_eq!(
        (
            package.kind,
            package.name.as_str(),
            package.version.as_str()
        ),
        (Kind::AppImage, "my-app", "1.5")
    );
    let app = package.install().unwrap();
    let installed = home.dirs.apps.join("my-app/app.AppImage");
    assert_eq!(fs::read(&installed).unwrap(), fs::read(&file).unwrap());
    let entry = fs::read_to_string(app.entry.unwrap()).unwrap();
    assert!(entry.contains(&format!("Exec={} --x %U", installed.display())));
    assert!(entry.contains("my-app/icon.png"));
    remove("my-app", &home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
    assert!(file.exists());
}

#[test]
fn another_kind_of_file_replaces_the_same_app() {
    let home = Home::new();
    home.open(&home.app("1.0", &[])).unwrap().install().unwrap();
    let entry = "[Desktop Entry]\nName=MY APP\nExec=AppRun\nIcon=my-app\n";
    let package = home.open(&home.image("Other-1.5.AppImage", entry)).unwrap();
    assert_eq!(package.installed.as_deref(), Some("1.0"));
    package.install().unwrap();
    assert_eq!(dragizy::apps::App::list(&home.dirs).len(), 1);
    assert_eq!(
        installed_version("my-app", &home.dirs).as_deref(),
        Some("1.5")
    );
    remove("my-app", &home.dirs).unwrap();
    assert_eq!(home.left(), Vec::<String>::new());
}
