use dragizy::{Dirs, Package, installed_version, remove};
use std::fs;
use std::io::Write;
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
            .filter(|l| !l.ends_with("test.deb") && !l.contains("mimeinfo.cache"))
            .map(str::to_owned)
            .collect()
    }
}

fn control(version: &str) -> String {
    format!("Package: my-app\nVersion: {version}\nArchitecture: all\nDescription: x\n")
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
    assert_eq!(installed.program, program);
    assert_eq!(
        fs::read_link(home.dirs.bin.join("my-app")).unwrap(),
        program
    );
    let entry = fs::read_to_string(&installed.desktop_file).unwrap();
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
fn says_why_a_package_will_not_work() {
    let home = Home::new();
    let entry = (
        "./usr/share/applications/a.desktop",
        &b"[Desktop Entry]\nName=Tool\nExec=tool\n"[..],
        0o644,
    );
    let fails = |control: &str, files: &[(&str, &[u8], u32)]| {
        home.open(&home.deb(control, files, &[])).unwrap_err()
    };

    assert!(
        fails(&control("1"), &[("./usr/bin/tool", b"#!/bin/sh\n", 0o755)]).contains("not an app")
    );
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
    assert!(home.open(&broken).unwrap_err().contains("not a .deb"));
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
    assert!(home.open(&deb).unwrap_err().contains("not an app"));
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
