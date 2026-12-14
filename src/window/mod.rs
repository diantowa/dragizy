//! The window: drag the app onto the Applications folder to install it.

mod demo;
mod list;
mod stage;
mod welcome;

use adw::prelude::*;
use dragizy::apps::App;
use dragizy::check::{Checked, check, install_native, install_parts};
use dragizy::system::Native;
use dragizy::{Dirs, Kind, Package, Problem, update};
use futures_channel::mpsc;
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use list::List;
use stage::{Outcome, Stage};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use welcome::Welcome;

const APP_ID: &str = "app.dragizy.Dragizy";
const ICON_SIZE: i32 = 112;
/// Whether to start the updated Dragizy once this one has ended.
static RESTART: AtomicBool = AtomicBool::new(false);

/// `files` are opened right away; without any the list of apps is shown.
pub fn run(files: &[OsString]) -> ExitCode {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_startup(|app| {
        app.set_accels_for_action("window.close", &["Escape", "<Ctrl>w"]);
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(
            &gdk::Display::default().expect("no display"),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
    app.connect_activate(|app| {
        let ui = Ui::new(app);
        ui.show_apps();
        ui.welcome();
        // Only now, so the first thing on screen is the right page.
        ui.window.present();
    });
    app.connect_open(|app, files, _| {
        for file in files {
            let ui = Ui::new(app);
            ui.load(file.path());
            ui.window.present();
        }
    });
    // No options of GTK: every one was looked at before.
    let mut args = vec!["dragizy".to_owned(), "--".to_owned()];
    args.extend(files.iter().map(|f| f.to_string_lossy().into_owned()));
    let code = app.run_with_args(&args);
    // Only now, so an install in another window was not cut off.
    if RESTART.load(Ordering::Relaxed)
        && let Ok(dirs) = Dirs::for_user()
    {
        let _ = Command::new(update::program(&dirs)).spawn();
    }
    code.into()
}

struct Ui {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    pages: gtk::Stack,
    checking: gtk::ProgressBar,
    steps: gtk::Label,
    header: adw::HeaderBar,
    back: gtk::Button,
    add: gtk::Button,
    list: List,
    welcome: Welcome,
    problem: adw::StatusPage,
    /// What can be done about it.
    add_parts: gtk::Button,
    open_native: gtk::Button,
    use_system: gtk::Button,
    open_software: gtk::Button,
    report: gtk::Button,
    app: gtk::Box,
    app_icon: gtk::Image,
    app_name: gtk::Label,
    detail: gtk::Label,
    /// Goes between the system's version and the file.
    switch: gtk::Button,
    /// What is on screen before the drop, the folder in it, and what is drawn after.
    before: gtk::Box,
    folder: gtk::Overlay,
    stage: Stage,
    status: gtk::Box,
    status_title: gtk::Label,
    status_text: gtk::Label,
    open: gtk::Button,
    again: gtk::Button,
    /// The file on screen, and its package once it is checked and until it is installed.
    file: RefCell<Option<PathBuf>>,
    package: RefCell<Option<Package>>,
    /// The same app from the system's own packages, and whether that one is chosen.
    native: RefCell<Option<Native>>,
    from_system: Cell<bool>,
    /// What to ask the system for, so the file works.
    parts: RefCell<Vec<String>>,
    /// The menu entry that Open starts.
    entry: RefCell<Option<PathBuf>>,
    /// Counts loads, so a slow check of an earlier file cannot replace a later one.
    load: Cell<u32>,
}

impl Ui {
    fn new(app: &adw::Application) -> Rc<Self> {
        let app_icon = icon();
        let app_name = name_label("");
        let app_box = tile(&app_icon, &app_name);
        app_box.set_focusable(true);
        app_box.add_css_class("app");

        let folder = gtk::Overlay::builder().child(&icon()).build();
        if let Some(image) = folder.child().and_downcast::<gtk::Image>() {
            image.set_icon_name(Some("folder"));
        }
        let grid = gtk::Image::builder()
            .icon_name("view-app-grid-symbolic")
            .pixel_size(34)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .margin_top(12)
            .css_classes(["grid"])
            .build();
        folder.add_overlay(&grid);
        let target = tile(&folder, &name_label("Applications"));
        target.add_css_class("target");

        let arrow = gtk::Image::builder()
            .icon_name("go-next-symbolic")
            .pixel_size(36)
            .css_classes(["arrow"])
            .build();
        let row = gtk::CenterBox::builder()
            .start_widget(&app_box)
            .center_widget(&arrow)
            .end_widget(&target)
            .vexpand(true)
            .build();
        let detail = gtk::Label::builder()
            .wrap(true)
            .max_width_chars(60)
            .justify(gtk::Justification::Center)
            .css_classes(["dim-label", "caption"])
            .build();
        let before = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .margin_start(36)
            .margin_end(36)
            .margin_bottom(24)
            .css_classes(["before"])
            .build();
        before.append(&row);
        before.append(&detail);
        let switch = gtk::Button::builder()
            .halign(gtk::Align::Center)
            .margin_top(6)
            .css_classes(["flat", "caption"])
            .visible(false)
            .build();
        before.append(&switch);

        let stage = Stage::new();
        let status_title = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-2"])
            .build();
        let status_text = gtk::Label::builder()
            .wrap(true)
            .max_width_chars(60)
            .justify(gtk::Justification::Center)
            .css_classes(["dim-label"])
            .build();
        let open = pill("Open", true);
        let again = pill("Try Again", false);
        let buttons = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .margin_top(10)
            .build();
        for button in [&open, &again] {
            button.set_visible(false);
            button.add_css_class("late");
            buttons.append(button);
        }
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .valign(gtk::Align::Start)
            .margin_start(36)
            .margin_end(36)
            .css_classes(["status"])
            .visible(false)
            .build();
        status.append(&status_title);
        status.append(&status_text);
        status.append(&buttons);
        let install = gtk::Overlay::builder().child(&before).build();
        install.add_overlay(&stage);
        install.add_overlay(&status);

        let list = List::new();
        let problem = adw::StatusPage::builder().css_classes(["compact"]).build();
        let add_parts = pill("Install the Missing Part", true);
        let open_native = pill("Open", true);
        let use_system = pill("Use the System’s Version", false);
        let open_software = pill("Open with Your System", true);
        let report = pill("Report This App…", false);
        let choices = gtk::Box::builder()
            .halign(gtk::Align::Center)
            .spacing(10)
            .build();
        for button in [
            &add_parts,
            &open_native,
            &use_system,
            &open_software,
            &report,
        ] {
            button.set_visible(false);
            choices.append(button);
        }
        problem.set_child(Some(&choices));
        let checking = gtk::ProgressBar::builder().show_text(true).build();
        // Room for all its lines from the start, so the bar stays where it is.
        let steps = gtk::Label::builder()
            .xalign(0.0)
            .yalign(0.0)
            .height_request(84)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["dim-label", "caption"])
            .build();
        let busy = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .width_request(340)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        busy.append(&checking);
        busy.append(&steps);

        let pages = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        pages.add_named(&list.page, Some("apps"));
        pages.add_named(&busy, Some("checking"));
        pages.add_named(&install, Some("install"));
        pages.add_named(&problem, Some("problem"));
        let welcome = Welcome::new();
        pages.add_named(&welcome.page, Some("welcome"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&pages));
        let view = adw::ToolbarView::builder().content(&toasts).build();
        let header = adw::HeaderBar::new();
        let back = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("All Applications")
            .build();
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Install an App…")
            .build();
        header.pack_start(&back);
        header.pack_start(&add);
        view.add_top_bar(&header);
        view.add_top_bar(&list.update);
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Install App")
            .default_width(560)
            .default_height(380)
            .resizable(false)
            .content(&view)
            .build();

        let ui = Rc::new(Self {
            window,
            toasts,
            pages,
            checking,
            steps,
            header,
            back,
            add,
            list,
            welcome,
            problem,
            add_parts,
            open_native,
            use_system,
            open_software,
            report,
            app: app_box,
            app_icon,
            app_name,
            detail,
            switch,
            before,
            folder,
            stage,
            status,
            status_title,
            status_text,
            open,
            again,
            file: RefCell::default(),
            package: RefCell::default(),
            native: RefCell::default(),
            from_system: Cell::default(),
            parts: RefCell::default(),
            entry: RefCell::default(),
            load: Cell::default(),
        });
        ui.connect_drag(&target);
        ui.connect_shortcuts();
        ui.connect_files();
        ui.accept_removals();
        ui.look_for_update();
        ui.on_click(&ui.open, |ui| ui.open_app());
        ui.on_click(&ui.open_native, |ui| ui.open_app());
        ui.on_click(&ui.again, |ui| {
            let file = ui.file.borrow().clone();
            ui.load(file);
        });
        ui.on_click(&ui.switch, |ui| {
            ui.from_system.set(!ui.from_system.get());
            ui.show_source();
        });
        ui.on_click(&ui.use_system, |ui| {
            ui.from_system.set(true);
            ui.show_package();
        });
        ui.on_click(&ui.back, |ui| {
            ui.load.set(ui.load.get() + 1);
            ui.package.take();
            ui.show_apps();
        });
        ui.on_click(&ui.add_parts, Self::add_missing_parts);
        ui.on_click(&ui.report, Self::report);
        ui.on_click(&ui.open_software, |ui| {
            let package = ui.package.borrow();
            let app = package.as_ref().and_then(|p| system_software(p.kind));
            let file = ui.file.borrow().as_ref().map(gio::File::for_path);
            let (Some(app), Some(file)) = (app, file) else {
                return;
            };
            let context = WidgetExt::display(&ui.window).app_launch_context();
            match app.launch(&[file], Some(&context)) {
                Ok(()) => ui.window.close(),
                Err(error) => ui.toasts.add_toast(adw::Toast::new(error.message())),
            }
        });
        ui.window.connect_close_request({
            let ui = Rc::downgrade(&ui);
            move |window| {
                // The program ends with its last window, so delete the unpacked copy now.
                window.set_visible(false);
                if let Some(ui) = ui.upgrade() {
                    ui.load.set(ui.load.get() + 1);
                    ui.package.take();
                }
                glib::Propagation::Proceed
            }
        });
        // The window owns the state: it lives exactly as long as the window is open.
        let keep = RefCell::new(Some(ui.clone()));
        ui.window.connect_destroy(move |_| {
            keep.take();
        });
        ui
    }

    fn on_click(self: &Rc<Self>, button: &gtk::Button, act: impl Fn(&Rc<Self>) + 'static) {
        let ui = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                act(&ui);
            }
        });
    }

    fn connect_drag(self: &Rc<Self>, target: &gtk::Box) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::COPY)
            .build();
        source.connect_prepare({
            let ui = Rc::downgrade(self);
            move |source, x, y| {
                let ui = ui.upgrade()?;
                ui.package.borrow().as_ref()?;
                // Keep the icon under the pointer exactly where it was grabbed.
                let at = gtk::graphene::Point::new(x as f32, y as f32);
                let at = ui.app.compute_point(&ui.app_icon, &at)?;
                let half = ICON_SIZE / 2;
                let grab = |v: f32| {
                    if (0.0..ICON_SIZE as f32).contains(&v) {
                        v as i32
                    } else {
                        half
                    }
                };
                source.set_icon(ui.app_icon.paintable().as_ref(), grab(at.x()), grab(at.y()));
                // Only this window understands this value, so nothing else accepts the drop.
                let token = glib::BoxedAnyObject::new(ui.window.id());
                Some(gdk::ContentProvider::for_value(&token.to_value()))
            }
        });
        source.connect_drag_begin({
            let app = self.app.downgrade();
            move |_, _| {
                if let Some(app) = app.upgrade() {
                    app.remove_css_class("teach");
                    app.add_css_class("lifted");
                }
            }
        });
        source.connect_drag_end({
            let app = self.app.downgrade();
            move |_, _, _| {
                if let Some(app) = app.upgrade() {
                    app.remove_css_class("lifted");
                }
            }
        });
        self.app.add_controller(source);

        let drop = gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gdk::DragAction::COPY);
        drop.connect_drop({
            let ui = Rc::downgrade(self);
            move |_, value, _, _| {
                let Some(ui) = ui.upgrade() else { return false };
                let ours = value
                    .get::<glib::BoxedAnyObject>()
                    .is_ok_and(|v| v.try_borrow::<u32>().is_ok_and(|id| *id == ui.window.id()));
                if ours {
                    ui.install();
                }
                ours
            }
        });
        target.add_controller(drop);
    }

    /// Double-click or Enter does the same as dragging.
    fn connect_shortcuts(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        click.connect_released({
            let ui = Rc::downgrade(self);
            move |_, presses, _, _| {
                if let Some(ui) = ui.upgrade().filter(|_| presses == 2) {
                    ui.install();
                }
            }
        });
        self.app.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let ui = Rc::downgrade(self);
            move |_, key, _, _| {
                let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space);
                match ui.upgrade().filter(|_| enter) {
                    Some(ui) => {
                        ui.install();
                        glib::Propagation::Stop
                    }
                    None => glib::Propagation::Proceed,
                }
            }
        });
        self.app.add_controller(keys);
    }

    /// A file can also be chosen, or dropped anywhere on the window.
    fn connect_files(self: &Rc<Self>) {
        for button in [&self.list.choose, &self.add] {
            self.on_click(button, |ui| {
                let ui = ui.clone();
                let filter = gtk::FileFilter::new();
                for suffix in ["deb", "rpm", "AppImage"] {
                    filter.add_suffix(suffix);
                }
                filter.set_name(Some("Apps (.deb, .rpm, .AppImage)"));
                let dialog = gtk::FileDialog::builder().default_filter(&filter).build();
                glib::spawn_future_local(async move {
                    if let Ok(file) = dialog.open_future(Some(&ui.window)).await {
                        ui.load(file.path());
                    }
                });
            });
        }

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.connect_drop({
            let ui = Rc::downgrade(self);
            move |_, value, _, _| {
                let file = value.get::<gdk::FileList>().ok();
                let file = file.and_then(|list| list.files().into_iter().next());
                match (ui.upgrade(), file) {
                    (Some(ui), Some(file)) => {
                        ui.load(file.path());
                        true
                    }
                    _ => false,
                }
            }
        });
        self.window.add_controller(drop);
    }

    fn load(self: &Rc<Self>, file: Option<PathBuf>) {
        let Some(file) = file else {
            self.show_problem("Save the file on this computer first, then open it again.");
            return;
        };
        self.package.take();
        self.file.replace(Some(file.clone()));
        self.load.set(self.load.get() + 1);
        let load = self.load.get();
        let progress = self.show_checking("Checking the app…");

        let ui = self.clone();
        glib::spawn_future_local(async move {
            let opened = gio::spawn_blocking(move || {
                let report = |part: f64, step: &str| {
                    let _ = progress.unbounded_send((part, step.to_owned()));
                };
                check(&file, &Dirs::for_user()?, report)
            })
            .await;
            if load != ui.load.get() {
                return;
            }
            match opened {
                Ok(Ok(opened)) => ui.show_opened(opened),
                Ok(Err(error)) => ui.show_problem(&error.to_string()),
                Err(_) => ui.show_problem("This file could not be read."),
            }
        });
    }

    /// Shows a bar, and under it the steps that are sent: how far along, and what it does.
    fn show_checking(self: &Rc<Self>, text: &str) -> mpsc::UnboundedSender<(f64, String)> {
        let (sender, mut steps) = mpsc::unbounded::<(f64, String)>();
        self.checking.set_text(Some(text));
        self.checking.set_fraction(0.0);
        self.steps.set_label("");
        self.show_page("checking");
        let (ui, load) = (Rc::downgrade(self), self.load.get());
        glib::spawn_future_local(async move {
            let mut seen: Vec<String> = Vec::new();
            while let Some((part, step)) = steps.next().await {
                let Some(ui) = ui.upgrade().filter(|ui| ui.load.get() == load) else {
                    return;
                };
                ui.checking.set_fraction(part);
                if seen.last() != Some(&step) {
                    seen.push(step);
                    ui.steps.set_label(&listed(&seen));
                }
            }
        });
        sender
    }

    fn show_page(&self, name: &str) {
        let apps = name == "apps";
        self.pages.set_visible_child_name(name);
        self.header.set_show_title(apps);
        self.back.set_visible(!apps && name != "welcome");
        let filled = self.list.page.visible_child_name().as_deref() == Some("apps");
        self.add.set_visible(apps && filled);
        let update = self.list.newer.borrow().is_some();
        self.list.update.set_reveal_child(apps && update);
    }

    fn show_problem(&self, reason: &str) {
        self.show_message("This app can’t be installed", reason, &[]);
    }

    /// The app's icon with an exclamation mark on its corner.
    fn with_mark(&self, icon: Option<&Path>) -> gdk::Paintable {
        let scale = self.window.scale_factor();
        let icon = load_icon(icon, scale).unwrap_or_else(|| {
            gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&self.window))
                .lookup_icon(
                    "package-x-generic",
                    &["application-x-executable"],
                    ICON_SIZE,
                    scale,
                    gtk::TextDirection::None,
                    gtk::IconLookupFlags::empty(),
                )
        });
        let side = ICON_SIZE as f32;
        let rect = gtk::graphene::Rect::new;
        let picture = gtk::Snapshot::new();
        icon.snapshot(&picture, side.into(), side.into());
        let pill = |area: gtk::graphene::Rect, color: gdk::RGBA| {
            let round = area.width().min(area.height()) / 2.0;
            picture.push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(area, round));
            picture.append_color(&color, &area);
            picture.pop();
        };
        let at = side - 42.0;
        pill(rect(at, at, 42.0, 42.0), gdk::RGBA::WHITE);
        pill(
            rect(at + 3.0, at + 3.0, 36.0, 36.0),
            gdk::RGBA::new(0.90, 0.38, 0.0, 1.0),
        );
        pill(rect(at + 18.5, at + 11.0, 5.0, 12.5), gdk::RGBA::WHITE);
        pill(rect(at + 18.5, at + 26.0, 5.0, 5.0), gdk::RGBA::WHITE);
        picture
            .to_paintable(Some(&gtk::graphene::Size::new(side, side)))
            .expect("the picture is not empty")
    }

    fn show_message(&self, title: &str, text: &str, choices: &[&gtk::Button]) {
        let icon = self.package.borrow().as_ref().and_then(|p| p.icon.clone());
        self.problem
            .set_paintable(Some(&self.with_mark(icon.as_deref())));
        self.problem.set_title(&glib::markup_escape_text(title));
        self.problem
            .set_description(Some(&glib::markup_escape_text(text)));
        for button in [
            &self.add_parts,
            &self.open_native,
            &self.use_system,
            &self.open_software,
            &self.report,
        ] {
            button.set_visible(choices.contains(&button));
        }
        self.show_page("problem");
        if let Some(first) = choices.first() {
            first.grab_focus();
        }
    }

    /// The file that was dropped goes first. The system's version is there if it fails.
    fn show_opened(&self, opened: Checked) {
        let Checked {
            package,
            native,
            entry,
            parts,
        } = opened;
        let (kind, title) = (package.kind, package.title.clone());
        let problem = package.problem.clone();
        self.package.replace(Some(package));
        self.from_system.set(false);
        self.native.replace(native.clone());
        let can_open = entry.is_some();
        self.entry.replace(entry);
        self.add_parts.set_label(if parts.len() == 1 {
            "Install the Missing Part"
        } else {
            "Install the Missing Parts"
        });
        let can_fix = !parts.is_empty();
        self.parts.replace(parts);

        let Some(problem) = problem else {
            return self.show_package();
        };
        match native {
            Some(native) if native.installed => {
                let text = format!(
                    "Your system has version {} and keeps it up to date.",
                    native.version
                );
                let open = [&self.open_native];
                let choices = if can_open { &open[..] } else { &[] };
                self.show_message(&format!("{title} is already installed"), &text, choices);
            }
            native if can_fix => {
                let text = format!(
                    "{title} uses a few parts that are not on this computer yet.\n\
                     Your system can add them. It asks for your password."
                );
                let choices = [&self.add_parts, &self.use_system];
                let count = if native.is_some() { 2 } else { 1 };
                self.show_message("Something is missing", &text, &choices[..count]);
            }
            Some(_) => {
                self.from_system.set(true);
                self.show_package();
            }
            None => {
                let Problem { mut text, .. } = problem;
                let mut heading = "This app can’t be installed".to_owned();
                let mut choices = vec![&self.report];
                if problem.for_system && system_software(kind).is_some() {
                    text = "Dragizy only puts apps in your home folder.\n\
                            Your system can install this file itself, with your password."
                        .into();
                    heading = format!("{title} is for the whole system");
                    choices.insert(0, &self.open_software);
                }
                self.show_message(&heading, &text, &choices);
            }
        }
    }

    fn show_package(&self) {
        let package = self.package.borrow();
        let Some(package) = package.as_ref() else {
            return;
        };
        let picture = load_icon(package.icon.as_deref(), self.window.scale_factor());
        match &picture {
            Some(picture) => self.app_icon.set_paintable(Some(picture)),
            None => self
                .app_icon
                .set_icon_name(Some(if package.commands().is_empty() {
                    "application-x-executable"
                } else {
                    "utilities-terminal"
                })),
        }
        self.window.set_title(Some(&package.title));
        self.app_name.set_label(&package.title);
        self.app
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Install {}",
                package.title
            ))]);
        self.stage.clear();
        self.before.remove_css_class("gone");
        self.status.set_visible(false);
        self.show_page("install");
        self.show_source();
    }

    /// Says where the app will come from, under the drag.
    fn show_source(&self) {
        let (package, native) = (self.package.borrow(), self.native.borrow());
        let Some(package) = package.as_ref() else {
            return;
        };
        if let Some(native) = native.as_ref().filter(|_| self.from_system.get()) {
            let first = match &package.problem {
                Some(problem) => format!(
                    "{} Your system has its own version.",
                    sentence(&problem.text)
                ),
                None => "This version gets updates with your system.".into(),
            };
            self.detail.set_text(&format!(
                "{first}\nVersion {} from {}. Installing asks for your password.",
                native.version, native.repository
            ));
            self.switch
                .set_label(&format!("Use My File Instead ({})", package.version));
        } else {
            let version = match &package.installed {
                Some(old) if *old == package.version => {
                    format!("Version {old} is already installed. Drag to install it again.")
                }
                Some(old) => format!(
                    "Replaces {old} with {}. Your settings stay.",
                    package.version
                ),
                None => match native.as_ref().filter(|n| n.installed) {
                    Some(n) => format!(
                        "Version {}. Your system already has {}.",
                        package.version, n.version
                    ),
                    None => format!("Version {}", package.version),
                },
            };
            self.detail.set_text(&format!(
                "{version}\nWho made this file is not checked. Only install apps you trust."
            ));
            if let Some(native) = native.as_ref() {
                self.switch
                    .set_label(&format!("Your System Also Has {}", native.version));
            }
        }
        self.switch.set_visible(
            native.as_ref().is_some_and(|n| !n.installed) && package.problem.is_none(),
        );
        self.app.grab_focus();
        // Shows how, until the first app is installed.
        let new_here = Dirs::for_user().is_ok_and(|d| App::list(&d).is_empty());
        if new_here {
            self.detail.set_markup(&format!(
                "<b>Drag the icon onto the folder to install it.</b>\n{}",
                glib::markup_escape_text(&self.detail.text())
            ));
            self.app.add_css_class("teach");
        }
    }

    fn install(self: &Rc<Self>) {
        // Taking it makes a second drop or key press do nothing.
        let Some(package) = self.package.take() else {
            return;
        };
        let title = package.title.clone();
        let middle = self.stage.take(self.folder.upcast_ref());
        self.before.add_css_class("gone");
        self.status.set_margin_top(middle as i32 + 50);
        self.status_title.set_label(&format!("Installing {title}"));
        self.status_text.set_label("");
        for button in [&self.open, &self.again] {
            button.set_visible(false);
            button.remove_css_class("shown");
        }
        self.status.remove_css_class("shown");
        self.status.set_visible(true);

        let (sender, mut steps) = mpsc::unbounded();
        let native = self.native.borrow().clone();
        let native = native.filter(|_| self.from_system.get());
        let work = gio::spawn_blocking(move || {
            let report = |part: f64, step: &str| {
                let _ = sender.unbounded_send((part, step.to_owned()));
                #[cfg(debug_assertions)] // to look at the slow case: DRAGIZY_SLOW=2000
                if let Some(ms) = std::env::var("DRAGIZY_SLOW")
                    .ok()
                    .and_then(|v| v.parse().ok())
                {
                    std::thread::sleep(Duration::from_millis(ms));
                }
            };
            match native {
                Some(native) => install_native(&native, &package, &Dirs::for_user()?, &report),
                None => package.install_with(report),
            }
        });
        // Closing the window now must not cut the work off halfway.
        let hold = self.window.application().map(|app| app.hold());
        let ui = self.clone();
        glib::spawn_future_local(async move {
            ui.stage.become_bar().await;
            ui.status.add_css_class("shown");
            let still = Rc::new(Cell::new(true));
            glib::timeout_add_local_once(Duration::from_secs(5), {
                let (label, title, still) = (ui.status_title.clone(), title.clone(), still.clone());
                move || {
                    if still.get() {
                        label.set_label(&format!("Still installing {title}"));
                    }
                }
            });
            while let Some((part, step)) = steps.next().await {
                ui.status_text.set_label(&step);
                drop(ui.stage.progress(part));
            }
            let result = work.await;
            still.set(false);
            match result {
                Ok(Ok(app)) => {
                    let first = Dirs::for_user().is_ok_and(|d| App::list(&d).len() == 1);
                    let text = match app.commands.as_slice() {
                        [] if first => "From now on it is in your app menu.".into(),
                        [] => String::new(),
                        commands => format!("Type {} in a terminal.", commands.join(" or ")),
                    };
                    let next = app.entry.is_some().then_some(&ui.open);
                    ui.entry.replace(app.entry.clone());
                    let _ = ui.stage.progress(1.0).await;
                    ui.show_result(&format!("{title} is ready"), &text, next);
                    ui.stage.finish(Outcome::Done).await;
                }
                failed => {
                    let reason = match failed {
                        Ok(Err(error)) => error.to_string(),
                        _ => "Something went wrong. Nothing else on your computer changed.".into(),
                    };
                    ui.show_result(
                        &format!("{title} was not installed"),
                        &reason,
                        Some(&ui.again),
                    );
                    ui.stage.finish(Outcome::Problem).await;
                }
            }
            drop(hold);
        });
    }

    fn show_result(&self, title: &str, text: &str, next: Option<&gtk::Button>) {
        self.status_title.set_label(title);
        self.status_text.set_label(text);
        self.status_text.set_visible(!text.is_empty());
        self.status_title.announce(
            &format!("{title}. {text}"),
            gtk::AccessibleAnnouncementPriority::High,
        );
        let Some(next) = next else { return };
        next.set_visible(true);
        self.window.set_default_widget(Some(next));
        next.grab_focus();
        // Shown one frame later, so it fades in instead of starting out visible.
        let next = next.clone();
        glib::timeout_add_local_once(Duration::from_millis(30), move || {
            next.add_css_class("shown");
        });
    }

    /// Asks the system for the libraries the file lacks, then looks at the file again.
    fn add_missing_parts(self: &Rc<Self>) {
        let parts = self.parts.borrow().clone();
        let progress = self.show_checking("Installing what is missing…");
        let work = gio::spawn_blocking(move || {
            let report = |part: f64, step: &str| {
                let _ = progress.unbounded_send((part, step.to_owned()));
            };
            install_parts(&parts, &Dirs::for_user()?, &report)
        });
        let hold = self.window.application().map(|app| app.hold());
        let ui = self.clone();
        glib::spawn_future_local(async move {
            match work.await {
                Ok(Ok(())) => {
                    let said = match ui.parts.borrow().len() {
                        1 => "Your system added the missing part".to_owned(),
                        count => format!("Your system added the {count} missing parts"),
                    };
                    ui.toasts.add_toast(adw::Toast::new(&said));
                    let file = ui.file.borrow().clone();
                    ui.load(file);
                }
                failed => {
                    let reason = match failed {
                        Ok(Err(error)) => error.to_string(),
                        _ => "Something went wrong.".into(),
                    };
                    ui.show_message("The part was not installed", &reason, &[&ui.add_parts]);
                }
            }
            drop(hold);
        });
    }

    /// Opens a filled-in form on GitHub. Nothing is sent until the user sends it there.
    fn report(self: &Rc<Self>) {
        let package = self.package.borrow();
        let (Some(package), Some(file)) = (package.as_ref(), self.file.borrow().clone()) else {
            return;
        };
        let problem = package.problem.as_ref().map(|p| p.text.clone());
        let (name, version) = (package.name.clone(), package.version.clone());
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let sum = gio::spawn_blocking(move || {
                let out = Command::new("sha256sum")
                    .arg("--")
                    .arg(file)
                    .output()
                    .ok()?;
                let text = String::from_utf8(out.stdout).ok()?;
                // A name with odd characters puts a backslash in front.
                let sum = text.split_whitespace().next()?.trim_start_matches('\\');
                Some(sum.to_owned())
            });
            let sum = sum.await.ok().flatten().unwrap_or_default();
            let system = glib::os_info("PRETTY_NAME").unwrap_or_default();
            let fields = [
                ("title", format!("{name}: does not work")),
                ("app", name),
                ("version", version),
                ("system", system.to_string()),
                ("sha256", sum),
                ("what", problem.unwrap_or_default()),
            ];
            let mut address =
                concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new?template=app.yml").to_owned();
            for (key, value) in fields {
                let value = glib::Uri::escape_string(&value, None, false);
                address += &format!("&{key}={value}");
            }
            let opened = gtk::UriLauncher::new(&address)
                .launch_future(Some(&ui.window))
                .await;
            if let Err(error) = opened {
                ui.toasts.add_toast(adw::Toast::new(error.message()));
            }
        });
    }

    fn open_app(&self) {
        let Some(entry) = self.entry.borrow().clone() else {
            return;
        };
        match self.launch(&entry) {
            Ok(()) => self.window.close(),
            Err(error) => self.toasts.add_toast(adw::Toast::new(&error)),
        }
    }

    fn launch(&self, entry: &Path) -> Result<(), String> {
        let context = WidgetExt::display(&self.window).app_launch_context();
        let app = gio::AppInfo::all()
            .into_iter()
            .find(|a| a.id().map(PathBuf::from).as_deref() == entry.file_name().map(Path::new));
        match app {
            Some(app) => app
                .launch(&[], Some(&context))
                .map_err(|e| e.message().to_owned()),
            // The menu has not noticed the new app yet.
            None => Command::new("gio")
                .arg("launch")
                .arg(entry)
                .spawn()
                .map(drop)
                .map_err(|e| e.to_string()),
        }
    }
}

/// The system's own app for installing this kind of file, if the system uses that kind.
fn system_software(kind: Kind) -> Option<gio::AppInfo> {
    let debian = Path::new("/var/lib/dpkg/status").exists();
    let fits = match kind {
        Kind::Deb => debian,
        Kind::Rpm => !debian && dragizy::system::find_program("rpm").is_some(),
        Kind::AppImage => false,
    };
    // Not the ones that only look into the file, such as an archive manager.
    let installs = |app: &gio::AppInfo| {
        let id = app.id().unwrap_or_default().to_lowercase();
        ["software", "discover", "installer", "yast", "myrlyn"]
            .iter()
            .any(|word| id.contains(word))
    };
    let apps = gio::AppInfo::all_for_type(kind.mime());
    fits.then(|| apps.into_iter().find(installs)).flatten()
}

/// The last few steps, with a check mark at the ones that are done.
fn listed(steps: &[String]) -> String {
    let now = steps.len() - 1;
    let line = |(i, step): (usize, &String)| {
        let mark = if i < now { "✓" } else { "○" };
        format!("{mark}  {step}")
    };
    let lines: Vec<_> = steps
        .iter()
        .enumerate()
        .skip(now.saturating_sub(3))
        .map(line)
        .collect();
    lines.join("\n")
}

fn sentence(text: &str) -> String {
    format!("{}.", text.trim_end_matches('.'))
}

fn icon() -> gtk::Image {
    gtk::Image::builder().pixel_size(ICON_SIZE).build()
}

fn load_icon(file: Option<&Path>, scale: i32) -> Option<gtk::IconPaintable> {
    let file = gio::File::for_path(file?);
    Some(gtk::IconPaintable::for_file(&file, ICON_SIZE, scale))
}

fn name_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(16)
        .css_classes(["heading"])
        .build()
}

fn tile(picture: &impl IsA<gtk::Widget>, name: &gtk::Label) -> gtk::Box {
    let tile = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .width_request(176)
        .valign(gtk::Align::Center)
        .css_classes(["tile"])
        .build();
    picture.set_halign(gtk::Align::Center);
    tile.append(picture);
    tile.append(name);
    tile
}

fn pill(label: &str, suggested: bool) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    if suggested {
        button.add_css_class("suggested-action");
    }
    button
}
