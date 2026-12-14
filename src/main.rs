//! The window: drag the app onto the Applications folder to install it.

mod stage;

use adw::prelude::*;
use dragizy::{Dirs, Installed, Package};
use futures_channel::mpsc;
use futures_util::StreamExt;
use gtk::{gdk, gio, glib};
use stage::{Outcome, Stage};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const APP_ID: &str = "app.dragizy.Dragizy";
const ICON_SIZE: i32 = 112;

fn main() -> glib::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("dragizy {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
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
        Ui::new(app);
    });
    app.connect_open(|app, files, _| {
        for file in files {
            Ui::new(app).load(file.path());
        }
    });
    app.run()
}

struct Ui {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    pages: gtk::Stack,
    problem: adw::StatusPage,
    app: gtk::Box,
    app_icon: gtk::Image,
    app_name: gtk::Label,
    detail: gtk::Label,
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
    installed: RefCell<Option<Installed>>,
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

        let stage = Stage::new();
        let status_title = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-2"])
            .build();
        let status_text = gtk::Label::builder()
            .wrap(true)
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

        let choose = pill("Choose a File…", true);
        let empty = adw::StatusPage::builder()
            .icon_name("package-x-generic-symbolic")
            .title("Drop a .deb here")
            .child(&choose)
            .build();
        let problem = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title("This app can’t be installed")
            .build();
        let checking = gtk::Spinner::builder()
            .spinning(true)
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();

        let pages = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        pages.add_named(&empty, Some("empty"));
        pages.add_named(&checking, Some("checking"));
        pages.add_named(&install, Some("install"));
        pages.add_named(&problem, Some("problem"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&pages));
        let view = adw::ToolbarView::builder().content(&toasts).build();
        view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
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
            problem,
            app: app_box,
            app_icon,
            app_name,
            detail,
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
            installed: RefCell::default(),
            load: Cell::default(),
        });
        ui.connect_drag(&target);
        ui.connect_shortcuts();
        ui.connect_files(&choose);
        ui.open.connect_clicked({
            let ui = Rc::downgrade(&ui);
            move |_| {
                if let Some(ui) = ui.upgrade() {
                    ui.open_app();
                }
            }
        });
        ui.again.connect_clicked({
            let ui = Rc::downgrade(&ui);
            move |_| {
                if let Some(ui) = ui.upgrade() {
                    let file = ui.file.borrow().clone();
                    ui.load(file);
                }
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
        ui.window.present();
        ui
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

    /// A .deb can also be chosen, or dropped anywhere on the window.
    fn connect_files(self: &Rc<Self>, choose: &gtk::Button) {
        choose.connect_clicked({
            let ui = Rc::downgrade(self);
            move |_| {
                let Some(ui) = ui.upgrade() else { return };
                let filter = gtk::FileFilter::new();
                filter.add_suffix("deb");
                filter.set_name(Some("Apps (.deb)"));
                let dialog = gtk::FileDialog::builder().default_filter(&filter).build();
                glib::spawn_future_local(async move {
                    if let Ok(file) = dialog.open_future(Some(&ui.window)).await {
                        ui.load(file.path());
                    }
                });
            }
        });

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
        self.pages.set_visible_child_name("checking");

        let ui = self.clone();
        glib::spawn_future_local(async move {
            let opened =
                gio::spawn_blocking(move || Package::open(&file, &Dirs::for_user()?)).await;
            if load != ui.load.get() {
                return;
            }
            match opened {
                Ok(Ok(package)) => ui.show_package(package),
                Ok(Err(error)) => ui.show_problem(&error.to_string()),
                Err(_) => ui.show_problem("This file could not be read."),
            }
        });
    }

    fn show_problem(&self, reason: &str) {
        self.problem
            .set_description(Some(&glib::markup_escape_text(reason)));
        self.pages.set_visible_child_name("problem");
    }

    fn show_package(&self, package: Package) {
        let picture = load_icon(package.icon.as_deref(), self.window.scale_factor());
        match &picture {
            Some(picture) => self.app_icon.set_paintable(Some(picture)),
            None => self
                .app_icon
                .set_icon_name(Some("application-x-executable")),
        }
        self.window.set_title(Some(&package.title));
        self.app_name.set_label(&package.title);
        let version = match &package.installed {
            Some(old) if *old == package.version => {
                format!("Version {old} is already installed. Drag to install it again.")
            }
            Some(old) => format!("Replaces {old} with {}", package.version),
            None => format!("Version {}", package.version),
        };
        self.detail.set_label(&format!(
            "{version}\nWho made this file is not checked. Only install apps you trust."
        ));
        self.app
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Install {}",
                package.title
            ))]);
        self.package.replace(Some(package));
        self.stage.clear();
        self.before.remove_css_class("gone");
        self.status.set_visible(false);
        self.pages.set_visible_child_name("install");
        self.app.grab_focus();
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
        let work = gio::spawn_blocking(move || {
            package.install_with(|part, step| {
                let _ = sender.unbounded_send((part, step.to_owned()));
                #[cfg(debug_assertions)] // to look at the slow case: DRAGIZY_SLOW=2000
                if let Some(ms) = std::env::var("DRAGIZY_SLOW")
                    .ok()
                    .and_then(|v| v.parse().ok())
                {
                    std::thread::sleep(Duration::from_millis(ms));
                }
            })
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
                Ok(Ok(installed)) => {
                    ui.installed.replace(Some(installed));
                    let _ = ui.stage.progress(1.0).await;
                    ui.show_result(&format!("{title} is ready"), "", &ui.open);
                    ui.stage.finish(Outcome::Done).await;
                }
                failed => {
                    let reason = match failed {
                        Ok(Err(error)) => error.to_string(),
                        _ => "Something went wrong. Nothing else on your computer changed.".into(),
                    };
                    ui.show_result(&format!("{title} was not installed"), &reason, &ui.again);
                    ui.stage.finish(Outcome::Problem).await;
                }
            }
            drop(hold);
        });
    }

    fn show_result(&self, title: &str, text: &str, next: &gtk::Button) {
        self.status_title.set_label(title);
        self.status_text.set_label(text);
        self.status_text.set_visible(!text.is_empty());
        next.set_visible(true);
        self.window.set_default_widget(Some(next));
        next.grab_focus();
        self.status_title.announce(
            &format!("{title}. {text}"),
            gtk::AccessibleAnnouncementPriority::High,
        );
        // Shown one frame later, so it fades in instead of starting out visible.
        let next = next.clone();
        glib::timeout_add_local_once(Duration::from_millis(30), move || {
            next.add_css_class("shown");
        });
    }

    fn open_app(&self) {
        let installed = self.installed.borrow();
        let Some(installed) = installed.as_ref() else {
            return;
        };
        let context = WidgetExt::display(&self.window).app_launch_context();
        let id = installed.desktop_file.file_name().map(PathBuf::from);
        let entry = gio::AppInfo::all()
            .into_iter()
            .find(|a| a.id().map(PathBuf::from) == id);
        let opened = match entry {
            Some(entry) => entry.launch(&[], Some(&context)),
            // The menu has not noticed the new app yet.
            None => gio::AppInfo::create_from_commandline(
                glib::shell_quote(&installed.program),
                None,
                gio::AppInfoCreateFlags::NONE,
            )
            .and_then(|a| a.launch(&[], Some(&context))),
        };
        match opened {
            Ok(()) => self.window.close(),
            Err(error) => self.toasts.add_toast(adw::Toast::new(error.message())),
        }
    }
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
