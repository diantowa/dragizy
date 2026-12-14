//! The commands. Questions and progress go to the terminal, lists to wherever they are sent.

use crate::tui;
use anyhow::{Result, bail, ensure};
use dragizy::apps::{App, Source};
use dragizy::check::{Checked, check, install_native, install_parts};
use dragizy::{Dirs, history, update};
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

const HELP: &str = "\
Installs apps from .deb, .rpm and AppImage files, in your home folder and without a password.

  dragizy                    open the window, or the list below without a desktop
  dragizy FILE               open a file in the window
  dragizy install FILE...    check a file, then install it
  dragizy list               show what you installed
  dragizy remove NAME...     remove an app; its settings stay
  dragizy tui                all of this on one screen in the terminal
  dragizy update             get the newest Dragizy

  --yes, -y                  answer every question with yes
  --history                  show what was installed and removed, and when
  --version, --help
";

/// Runs a command. None if there is none: then there are only files, or nothing.
pub fn run(args: &[OsString]) -> Option<ExitCode> {
    let first = args.first()?.to_str()?;
    let yes = |arg: &&OsString| *arg == "--yes" || *arg == "-y";
    let (mut rest, mut agreed, mut only_names) = (Vec::new(), false, false);
    for arg in &args[1..] {
        if !only_names && yes(&arg) {
            agreed = true;
        } else if !only_names && arg == "--" {
            only_names = true;
        } else if !only_names && arg.to_string_lossy().starts_with('-') {
            return Some(misused(&format!("There is no option {}.", arg.display())));
        } else {
            rest.push(arg);
        }
    }
    let result = match first {
        "install" | "remove" if rest.is_empty() => {
            return Some(misused(&format!("Say what to {first}.")));
        }
        "install" => rest
            .iter()
            .try_for_each(|file| install(Path::new(file), agreed)),
        "remove" => rest
            .iter()
            .try_for_each(|name| remove(&name.to_string_lossy(), agreed)),
        "list" => list(),
        "tui" => tui::run(),
        "update" => update_dragizy(),
        "--version" | "-V" => print(&format!("dragizy {}\n", env!("CARGO_PKG_VERSION"))),
        "--help" | "-h" | "help" => print(HELP),
        "--history" => Dirs::for_user()
            .and_then(|d| print(&std::fs::read_to_string(history::file(&d)).unwrap_or_default())),
        option if option.starts_with('-') && option != "--" => {
            return Some(misused(&format!("There is no option {option}.")));
        }
        _ => return None,
    };
    Some(ended(result))
}

/// Without a desktop a file is installed right here, and the list is a screen.
pub fn without_window(files: &[OsString]) -> ExitCode {
    let files: Vec<_> = files.iter().filter(|f| *f != "--").collect();
    if files.is_empty() {
        if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
            return ended(tui::run());
        }
        return ended(print(HELP));
    }
    let unknown = files.iter().find(|f| !Path::new(f).exists());
    if let Some(word) = unknown {
        return misused(&format!(
            "There is no file or command “{}”.",
            word.display()
        ));
    }
    ended(files.iter().try_for_each(|f| install(Path::new(f), false)))
}

fn misused(reason: &str) -> ExitCode {
    eprintln!("{reason} See: dragizy --help");
    ExitCode::from(2)
}

fn ended(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Unlike `println`, this is fine with a reader that has seen enough, such as `head`.
fn print(text: &str) -> Result<()> {
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

/// What a file says about itself can't move the cursor or change colors.
pub fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn ask(question: &str, agreed: bool) -> Result<bool> {
    if agreed {
        return Ok(true);
    }
    ensure!(
        std::io::stdin().is_terminal(),
        "Nobody is here to answer “{question}” Add --yes to agree."
    );
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// Shows steps on one line that is written over, or one line each if it goes to a file.
fn steps() -> impl Fn(f64, &str) {
    let last = std::cell::RefCell::new(String::new());
    move |part, step| {
        if std::io::stderr().is_terminal() {
            eprint!("\r\x1b[K{:3.0}%  {}", part * 100.0, plain(step));
        } else if *last.borrow() != step {
            eprintln!("{}", plain(step));
            last.replace(step.to_owned());
        }
    }
}

fn clear_steps() {
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K");
    }
}

fn install(file: &Path, agreed: bool) -> Result<()> {
    let dirs = Dirs::for_user()?;
    let mut checked = look_at(file, &dirs)?;
    if !checked.parts.is_empty() {
        eprintln!("{}", plain(&describe(&checked).join("\n")));
        let question = "Your system can add them, with your password. Let it?";
        if !ask(question, agreed)? {
            bail!("Nothing was installed.");
        }
        let added = install_parts(&checked.parts, &dirs, &steps());
        clear_steps();
        added?;
        checked = look_at(file, &dirs)?;
    }
    for line in describe(&checked) {
        eprintln!("{}", plain(&line));
    }
    let Checked {
        package, native, ..
    } = checked;
    let title = plain(&package.title);
    let app = if package.problem.is_some() {
        // `describe` has said why. Another app than the one in the file is never taken
        // without being asked for it, so `--yes` is not enough.
        let Some(native) = native.filter(|n| !n.installed && !agreed) else {
            bail!("{title} was not installed.");
        };
        if !ask("Install your system’s version, with your password?", false)? {
            bail!("Nothing was installed.");
        }
        let app = install_native(&native, &package, &dirs, &steps());
        clear_steps();
        app?
    } else {
        if !ask(&format!("Install {title}?"), agreed)? {
            bail!("Nothing was installed.");
        }
        let app = package.install_with(steps());
        clear_steps();
        app?
    };
    eprintln!("{title} is ready. {}", how_to_open(&app, &dirs));
    Ok(())
}

fn look_at(file: &Path, dirs: &Dirs) -> Result<Checked> {
    let checked = check(file, dirs, steps());
    clear_steps();
    checked.map_err(|error| anyhow::anyhow!("{}: {error}", file.display()))
}

/// What a file is and whether it works here.
pub fn describe(checked: &Checked) -> Vec<String> {
    let package = &checked.package;
    let mut lines = vec![format!("{} {}", package.title, package.version)];
    if let Some(old) = &package.installed {
        lines.push(format!(
            "Replaces version {old}, which you installed before. Your settings stay."
        ));
    }
    if let Some(problem) = &package.problem {
        lines.push(problem.text.clone());
    } else {
        lines.push("Works on this system. Goes in your home folder, without a password.".into());
        lines.push("Who made this file is not checked. Only install apps you trust.".into());
    }
    if let Some(native) = &checked.native {
        lines.push(if native.installed {
            format!("Your system already has version {}.", native.version)
        } else {
            format!(
                "Your system has its own version {}, from {}.",
                native.version, native.repository
            )
        });
    }
    lines
}

pub fn how_to_open(app: &App, dirs: &Dirs) -> String {
    if app.commands.is_empty() {
        return "It is in your app menu.".into();
    }
    let type_it = format!("Type {} in a terminal.", app.commands.join(" or "));
    let path = std::env::var_os("PATH").unwrap_or_default();
    if app.source == Source::System || std::env::split_paths(&path).any(|p| p == dirs.bin) {
        type_it
    } else {
        format!(
            "{type_it} If it is not found, add {} to your PATH.",
            dirs.bin.display()
        )
    }
}

pub fn origin(app: &App) -> &'static str {
    match app.source {
        Source::File => "from a file",
        Source::System => "from your system",
    }
}

fn list() -> Result<()> {
    let apps = App::list(&Dirs::for_user()?);
    if apps.is_empty() {
        eprintln!("Nothing yet. Install something with: dragizy install FILE");
        return Ok(());
    }
    let rows: Vec<_> = apps
        .iter()
        .map(|a| [plain(&a.name), plain(&a.version), plain(&a.title)])
        .collect();
    let wide = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let (name, version) = (wide(0), wide(1));
    let lines = rows.iter().zip(&apps).map(|(row, app)| {
        format!(
            "{:name$}  {:version$}  {} ({})\n",
            row[0],
            row[1],
            row[2],
            origin(app)
        )
    });
    print(&lines.collect::<String>())
}

/// By the name in the list, or by the title or command if only one app has it.
fn find(name: &str, dirs: &Dirs) -> Result<App> {
    let apps = App::list(dirs);
    let same = |a: &&App| a.name == name;
    let like = |a: &&App| {
        let words = [&a.name, &a.title].into_iter().chain(&a.commands);
        words
            .into_iter()
            .any(|w| w.to_lowercase() == name.to_lowercase())
    };
    let mut found: Vec<_> = apps.iter().filter(same).collect();
    if found.is_empty() {
        found = apps.iter().filter(like).collect();
    }
    match found.as_slice() {
        [app] => Ok((*app).clone()),
        [] => bail!("“{name}” is not in your list. See: dragizy list"),
        _ => bail!("There is more than one “{name}”. Remove it in the window or in: dragizy tui"),
    }
}

fn remove(name: &str, agreed: bool) -> Result<()> {
    let dirs = Dirs::for_user()?;
    let app = find(name, &dirs)?;
    let title = plain(&app.title);
    let password = match app.source {
        Source::File => "",
        Source::System => " This asks for your password.",
    };
    let question = format!(
        "Remove {title} {}? Its settings stay.{password}",
        plain(&app.version)
    );
    if !ask(&question, agreed)? {
        bail!("Nothing was removed.");
    }
    app.remove(&dirs)?;
    eprintln!("{title} was removed.");
    Ok(())
}

fn update_dragizy() -> Result<()> {
    let dirs = Dirs::for_user()?;
    let Some(version) = update::available(&dirs) else {
        eprintln!(
            "You have {}. No newer one was found.",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    };
    eprintln!("Getting Dragizy {version}");
    update::install(&version)?;
    eprintln!("Dragizy {version} is installed.");
    Ok(())
}
