//! One screen in the terminal: the apps you installed, and the steps to install another.

use crate::terminal::{describe, how_to_open, origin, plain};
use anyhow::{Result, ensure};
use dragizy::apps::{App, Source};
use dragizy::check::{Checked, check, install_native, install_parts};
use dragizy::{Dirs, update};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Gauge, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
use ratatui::{DefaultTerminal, Frame};
use std::io::{IsTerminal, stdout};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// What is on the screen.
enum Page {
    Apps,
    /// Choosing a file: what was typed so far.
    Files(String),
    Working {
        title: String,
        steps: Vec<String>,
        part: f64,
    },
    Ready(Box<Checked>),
    Remove(App),
}

/// What other threads report.
enum News {
    Step(f64, String),
    Checked(Box<Checked>),
    /// What to say when it is over, and the app that came.
    Over(String, Option<App>),
    Newer(String),
}

struct Screen {
    dirs: Dirs,
    page: Page,
    apps: Vec<App>,
    files: Vec<PathBuf>,
    chosen: ListState,
    /// The file that is being looked at, to look again once parts were added.
    file: PathBuf,
    said: String,
    newer: Option<String>,
    sender: Sender<News>,
    news: Receiver<News>,
}

pub fn run() -> Result<()> {
    ensure!(
        stdout().is_terminal() && std::io::stdin().is_terminal(),
        "This needs a terminal. See: dragizy --help"
    );
    let dirs = Dirs::for_user()?;
    let (sender, news) = channel();
    let mut screen = Screen {
        apps: App::list(&dirs),
        page: Page::Apps,
        files: Vec::new(),
        chosen: ListState::default().with_selected(Some(0)),
        file: PathBuf::new(),
        said: String::new(),
        newer: None,
        sender,
        news,
        dirs,
    };
    screen.work(|dirs, sender| {
        if let Some(version) = update::available(dirs) {
            let _ = sender.send(News::Newer(version));
        }
    });
    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste);
    let result = screen.run(&mut terminal);
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}

impl Screen {
    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        loop {
            while let Ok(news) = self.news.try_recv() {
                self.hear(news);
            }
            terminal.draw(|frame| self.draw(frame))?;
            if !event::poll(Duration::from_millis(100))? {
                continue;
            }
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    let stop = key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('c');
                    if (stop && !self.is_installing()) || self.press(key.code, terminal)? {
                        return Ok(());
                    }
                }
                // Dragging a file onto a terminal types its path.
                Event::Paste(text) if !matches!(self.page, Page::Working { .. }) => {
                    self.look_for_files();
                    self.page = Page::Files(pasted(&text));
                }
                _ => {}
            }
        }
    }

    /// Closing now would leave an app half done.
    fn is_installing(&self) -> bool {
        matches!(self.page, Page::Working { .. })
    }

    /// Runs something beside the screen.
    fn work(&self, job: impl FnOnce(&Dirs, &Sender<News>) + Send + 'static) {
        let (dirs, sender) = (self.dirs.clone(), self.sender.clone());
        std::thread::spawn(move || job(&dirs, &sender));
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Step(now, step) => {
                if let Page::Working { steps, part, .. } = &mut self.page {
                    *part = now;
                    if steps.last() != Some(&step) {
                        steps.push(step);
                    }
                }
            }
            News::Checked(checked) => self.page = Page::Ready(checked),
            News::Over(said, app) => {
                self.go_home(said);
                if let Some(app) = app {
                    self.chosen.select(self.apps.iter().position(|a| *a == app));
                }
            }
            News::Newer(version) => self.newer = Some(version),
        }
    }

    fn go_home(&mut self, said: String) {
        self.said = plain(&said);
        self.apps = App::list(&self.dirs);
        self.page = Page::Apps;
        let last = self.apps.len().saturating_sub(1);
        self.chosen
            .select(Some(self.chosen.selected().unwrap_or(0).min(last)));
    }

    fn wait_for(&mut self, title: String) {
        self.said.clear();
        self.page = Page::Working {
            title,
            steps: Vec::new(),
            part: 0.0,
        };
    }

    /// True if that was the key to leave.
    fn press(&mut self, key: KeyCode, terminal: &mut DefaultTerminal) -> Result<bool> {
        match &mut self.page {
            Page::Apps => match key {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(true),
                KeyCode::Char('i' | 'a' | '+') => {
                    self.look_for_files();
                    self.page = Page::Files(String::new());
                }
                KeyCode::Char('r') | KeyCode::Delete => {
                    if let Some(app) = self.app() {
                        self.said.clear();
                        self.page = Page::Remove(app);
                    }
                }
                KeyCode::Char('u') => {
                    if let Some(version) = self.newer.take() {
                        self.wait_for(format!("Updating to Dragizy {version}"));
                        self.work(move |_, sender| {
                            let said = match update::install(&version) {
                                Ok(()) => {
                                    format!("Dragizy {version} is installed. Start it again.")
                                }
                                Err(error) => error.to_string(),
                            };
                            let _ = sender.send(News::Over(said, None));
                        });
                    }
                }
                KeyCode::Enter => {
                    if let Some(app) = self.app() {
                        self.said = self.open(&app);
                    }
                }
                key => self.move_by(key),
            },
            Page::Files(typed) => match key {
                KeyCode::Esc => self.go_home(String::new()),
                KeyCode::Backspace => {
                    typed.pop();
                    self.chosen.select(Some(0));
                }
                KeyCode::Char(letter) => {
                    typed.push(letter);
                    self.chosen.select(Some(0));
                }
                KeyCode::Enter => match self.file_meant() {
                    Some(file) => self.look_at(file),
                    None => self.said = "There is no such file.".into(),
                },
                key => self.move_by(key),
            },
            Page::Working { .. } => {}
            Page::Ready(_) => match key {
                KeyCode::Enter => self.accept(terminal)?,
                KeyCode::Esc | KeyCode::Char('q') => self.go_home(String::new()),
                _ => {}
            },
            Page::Remove(app) => match key {
                KeyCode::Enter => {
                    let app = app.clone();
                    let remove = |app: &App, dirs: &Dirs| match app.remove(dirs) {
                        Ok(()) => format!("{} was removed. Its settings stay.", app.title),
                        Err(error) => error.to_string(),
                    };
                    let said = match app.source {
                        Source::File => remove(&app, &self.dirs),
                        Source::System => aside(terminal, || remove(&app, &self.dirs))?,
                    };
                    self.go_home(said);
                }
                KeyCode::Esc | KeyCode::Char('q') => self.go_home(String::new()),
                _ => {}
            },
        }
        Ok(false)
    }

    fn move_by(&mut self, key: KeyCode) {
        match key {
            KeyCode::Down => self.chosen.select_next(),
            KeyCode::Up => self.chosen.select_previous(),
            KeyCode::Char('j') => self.chosen.select_next(),
            KeyCode::Char('k') => self.chosen.select_previous(),
            KeyCode::Home => self.chosen.select_first(),
            KeyCode::End => self.chosen.select_last(),
            _ => {}
        }
    }

    fn app(&self) -> Option<App> {
        self.apps.get(self.chosen.selected()?).cloned()
    }

    fn open(&self, app: &App) -> String {
        let Some(entry) = app.entry.as_ref().filter(|_| app.commands.is_empty()) else {
            return how_to_open(app, &self.dirs);
        };
        let opened = Command::new("gio")
            .arg("launch")
            .arg(entry)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match opened {
            Ok(_) => format!("Opening {}", plain(&app.title)),
            Err(error) => error.to_string(),
        }
    }

    /// The app files in the downloads folder, the newest first.
    fn look_for_files(&mut self) {
        let files = std::fs::read_dir(downloads())
            .into_iter()
            .flatten()
            .flatten();
        let mut files: Vec<_> = files
            .filter(|f| {
                let name = f.file_name().to_string_lossy().to_lowercase();
                [".deb", ".rpm", ".appimage"]
                    .iter()
                    .any(|e| name.ends_with(e))
            })
            .map(|f| (f.metadata().and_then(|m| m.modified()).ok(), f.path()))
            .collect();
        files.sort_by(|a, b| b.cmp(a));
        self.files = files.into_iter().map(|(_, path)| path).collect();
        self.said.clear();
        self.chosen.select(Some(0));
    }

    /// The files that fit what was typed.
    fn fitting(&self) -> Vec<&PathBuf> {
        let Page::Files(typed) = &self.page else {
            return Vec::new();
        };
        let typed = typed.to_lowercase();
        self.files
            .iter()
            .filter(|f| file_name(f).to_lowercase().contains(&typed))
            .collect()
    }

    fn file_meant(&self) -> Option<PathBuf> {
        if let Page::Files(typed) = &self.page
            && !typed.is_empty()
        {
            let path = match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
                (Some(rest), Some(home)) => Path::new(&home).join(rest),
                _ => PathBuf::from(typed),
            };
            if path.is_file() {
                return Some(path);
            }
        }
        let fitting = self.fitting();
        fitting.get(self.chosen.selected()?).map(|f| (*f).clone())
    }

    fn look_at(&mut self, file: PathBuf) {
        self.wait_for(format!("Checking {}", file_name(&file)));
        self.file = file.clone();
        self.work(move |dirs, sender| {
            let report = |part: f64, step: &str| {
                let _ = sender.send(News::Step(part, step.to_owned()));
            };
            let news = match check(&file, dirs, report) {
                Ok(checked) => News::Checked(Box::new(checked)),
                Err(error) => News::Over(error.to_string(), None),
            };
            let _ = sender.send(news);
        });
    }

    /// Does what the page with the result of the check offers.
    fn accept(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        let Page::Ready(checked) = std::mem::replace(&mut self.page, Page::Apps) else {
            return Ok(());
        };
        match offer(&checked) {
            Offer::Install => {
                let package = checked.package;
                self.wait_for(format!("Installing {}", plain(&package.title)));
                self.work(move |dirs, sender| {
                    let title = package.title.clone();
                    let report = |part: f64, step: &str| {
                        let _ = sender.send(News::Step(part, step.to_owned()));
                    };
                    let news = match package.install_with(report) {
                        Ok(app) => News::Over(
                            format!("{title} is ready. {}", how_to_open(&app, dirs)),
                            Some(app),
                        ),
                        Err(error) => News::Over(error.to_string(), None),
                    };
                    let _ = sender.send(news);
                });
            }
            Offer::Parts => {
                let added = aside(terminal, || {
                    install_parts(&checked.parts, &self.dirs, &|_, step| {
                        println!("{}", plain(step))
                    })
                })?;
                match added {
                    Ok(()) => self.look_at(self.file.clone()),
                    Err(error) => self.go_home(error.to_string()),
                }
            }
            Offer::Native => {
                let Checked {
                    package, native, ..
                } = *checked;
                let said = aside(terminal, || {
                    let native = native.expect("it is what was offered");
                    let step = |_, step: &str| println!("{}", plain(step));
                    match install_native(&native, &package, &self.dirs, &step) {
                        Ok(app) => {
                            format!("{} is ready. {}", app.title, how_to_open(&app, &self.dirs))
                        }
                        Err(error) => error.to_string(),
                    }
                })?;
                self.go_home(said);
            }
            Offer::Nothing => self.go_home(String::new()),
        }
        Ok(())
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [body, said, keys] = Layout::vertical([
            Constraint::Min(5),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let mut title = vec![" Dragizy ".bold()];
        if let Some(version) = &self.newer {
            title.push(format!("· {version} is ready, press u ").green());
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().dim())
            .title(Line::from(title))
            .padding(Padding::symmetric(2, 1));
        let inside = block.inner(body);
        frame.render_widget(block, body);

        let hints: &[(&str, &str)] = match &self.page {
            Page::Apps if self.apps.is_empty() => &[("i", "install"), ("q", "quit")],
            Page::Apps => &[
                ("↑↓", "choose"),
                ("enter", "open"),
                ("i", "install"),
                ("r", "remove"),
                ("q", "quit"),
            ],
            Page::Files(_) => &[("↑↓", "choose"), ("enter", "check it"), ("esc", "back")],
            Page::Working { .. } => &[],
            Page::Ready(checked) => match offer(checked) {
                Offer::Install => &[("enter", "install"), ("esc", "back")],
                Offer::Parts => &[("enter", "add them, with your password"), ("esc", "back")],
                Offer::Native => &[("enter", "install your system’s version"), ("esc", "back")],
                Offer::Nothing => &[("esc", "back")],
            },
            Page::Remove(_) => &[("enter", "remove"), ("esc", "keep it")],
        };
        match &self.page {
            Page::Apps if self.apps.is_empty() => {
                let text = "Nothing yet.\n\nPress i to choose a .deb, .rpm or AppImage, \
                            or drag a file onto this terminal.";
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), inside);
            }
            Page::Apps => {
                let rows = self.apps.iter().map(|app| {
                    let commands = match app.commands.as_slice() {
                        [] => String::new(),
                        commands => format!(", type {}", commands.join(" or ")),
                    };
                    (
                        plain(&app.title),
                        plain(&format!("{}, {}{commands}", app.version, origin(app))),
                    )
                });
                let list = list(rows.collect());
                frame.render_stateful_widget(list, inside, &mut self.chosen);
            }
            Page::Files(typed) => {
                let [top, rest] =
                    Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(inside);
                let hint = "File: ";
                // The end of a long path is the part that matters.
                let room = usize::from(top.width).saturating_sub(hint.len() + 1).max(1);
                let skip = typed.chars().count().saturating_sub(room);
                let shown: String = typed.chars().skip(skip).collect();
                let mut line = vec![hint.bold(), Span::raw(shown.clone())];
                if typed.is_empty() {
                    line.push("type a name, or drag the file here".dim());
                }
                frame.render_widget(Line::from(line), top);
                let at = Span::raw(shown).width() + hint.len();
                frame.set_cursor_position((top.x + at as u16, top.y));
                let rows: Vec<_> = self
                    .fitting()
                    .into_iter()
                    .map(|f| (plain(&file_name(f)), String::new()))
                    .collect();
                if rows.is_empty() && typed.is_empty() {
                    let text = format!("No app files in {}.", downloads().display());
                    frame.render_widget(Paragraph::new(text.dim()), rest);
                } else {
                    frame.render_stateful_widget(list(rows), rest, &mut self.chosen);
                }
            }
            Page::Working { title, steps, part } => draw_steps(frame, inside, title, steps, *part),
            Page::Ready(checked) => {
                let lines = describe(checked).into_iter().enumerate().map(|(i, line)| {
                    let line = Line::raw(plain(&line));
                    if i == 0 { line.bold() } else { line }
                });
                let text: Vec<_> = lines.flat_map(|l| [l, Line::default()]).collect();
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), inside);
            }
            Page::Remove(app) => {
                let mut text = vec![
                    Line::from(format!("Remove {}?", plain(&app.title))).bold(),
                    Line::default(),
                    Line::from("Its data and settings stay on this computer."),
                ];
                if app.source == Source::System {
                    text.push(Line::from("Removing it asks for your password."));
                }
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), inside);
            }
        }
        let wrapped = Paragraph::new(self.said.as_str()).wrap(Wrap { trim: true });
        frame.render_widget(wrapped, pad(said));
        let hints = hints
            .iter()
            .flat_map(|(key, what)| [Span::from(*key).bold(), format!(" {what}   ").dim()]);
        frame.render_widget(Line::from_iter(hints), pad(keys));
    }
}

/// What can be done with a file that was checked.
enum Offer {
    Install,
    Parts,
    Native,
    Nothing,
}

fn offer(checked: &Checked) -> Offer {
    if checked.package.problem.is_none() {
        Offer::Install
    } else if !checked.parts.is_empty() {
        Offer::Parts
    } else if checked.native.as_ref().is_some_and(|n| !n.installed) {
        Offer::Native
    } else {
        Offer::Nothing
    }
}

/// Leaves the screen for something that may ask for a password in the terminal.
fn aside<T>(terminal: &mut DefaultTerminal, job: impl FnOnce() -> T) -> Result<T> {
    ratatui::restore();
    let result = job();
    *terminal = ratatui::init();
    execute!(stdout(), EnableBracketedPaste)?;
    Ok(result)
}

fn draw_steps(frame: &mut Frame, area: Rect, title: &str, steps: &[String], part: f64) {
    let [head, bar, rest] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Min(1),
    ])
    .areas(area);
    frame.render_widget(Line::from(title).bold(), head);
    let gauge = Gauge::default()
        .ratio(part.clamp(0.0, 1.0))
        .gauge_style(Style::new().blue())
        .use_unicode(true);
    frame.render_widget(gauge, Rect { height: 1, ..bar });
    let skip = steps.len().saturating_sub(usize::from(rest.height));
    let lines = steps.iter().enumerate().skip(skip).map(|(i, step)| {
        let done = i + 1 < steps.len();
        let mark = if done { "✓ ".green() } else { "· ".into() };
        Line::from(vec![mark, Span::raw(plain(step))])
    });
    frame.render_widget(Paragraph::new(lines.collect::<Vec<_>>()), rest);
}

/// Rows with a name, and something about it behind.
fn list(rows: Vec<(String, String)>) -> List<'static> {
    let wide = rows.iter().map(|(name, _)| Span::raw(name).width()).max();
    let wide = wide.unwrap_or(0).min(40);
    let rows = rows.into_iter().map(|(name, about)| {
        let space = wide.saturating_sub(Span::raw(&name).width()) + 3;
        ListItem::new(Line::from(vec![
            Span::raw(name),
            Span::raw(" ".repeat(space)),
            about.dim(),
        ]))
    });
    List::new(rows)
        .highlight_symbol("› ")
        .highlight_style(Style::new().bold())
}

fn pad(area: Rect) -> Rect {
    let side = 3.min(area.width / 2);
    Rect {
        x: area.x + side,
        width: area.width - side,
        ..area
    }
}

fn file_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The path in what a terminal types when a file is dropped on it.
fn pasted(text: &str) -> String {
    let text = text.trim().trim_matches(['\'', '"']);
    let text = text.strip_prefix("file://").unwrap_or(text);
    text.replace("\\ ", " ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn downloads() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let config = config.unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let named = text.lines().find_map(|l| {
        let path = l.strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
        Some(match path.strip_prefix("$HOME/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(path),
        })
    });
    named.unwrap_or_else(|| home.join("Downloads"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_paths_as_terminals_type_them() {
        for text in ["'/a/My App.deb' ", "/a/My\\ App.deb\n", "\"/a/My App.deb\""] {
            assert_eq!(super::pasted(text), "/a/My App.deb");
        }
    }
}
