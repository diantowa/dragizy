//! The first page ever shown: what Dragizy can do, and whether it may open app files.
//! Everything else is explained when it comes up, not here.

use super::{APP_ID, Ui, demo::Demo, pill};
use adw::prelude::*;
use dragizy::{Dirs, Kind};
use gtk::{gio, glib};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const ABOUT: [(&str, &str, &str); 3] = [
    (
        "folder-download-symbolic",
        "Drag an app in",
        "Open a .deb, .rpm or AppImage and drag the app onto the folder.",
    ),
    (
        "object-select-symbolic",
        "Know before you install",
        "It checks whether the app works here, and can get what is missing.",
    ),
    (
        "user-trash-symbolic",
        "Drag it out again",
        "Everything you installed is in one list, with a trash.",
    ),
];

pub struct Welcome {
    pub page: gtk::Box,
    demo: Demo,
    /// What comes in one after the other.
    parts: Vec<gtk::Widget>,
    yes: gtk::Button,
    no: gtk::Button,
}

impl Welcome {
    pub fn new() -> Self {
        let demo = Demo::new();
        demo.set_valign(gtk::Align::Center);
        let title = gtk::Label::builder()
            .label("Welcome to Dragizy")
            .xalign(0.0)
            .css_classes(["title-2"])
            .build();
        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        words.append(&title);
        let mut parts: Vec<gtk::Widget> = vec![title.upcast()];
        for (icon, head, text) in ABOUT {
            let row = gtk::Box::builder().spacing(12).build();
            row.append(
                &gtk::Image::builder()
                    .icon_name(icon)
                    .valign(gtk::Align::Start)
                    .margin_top(2)
                    .css_classes(["accent"])
                    .build(),
            );
            let both = gtk::Box::new(gtk::Orientation::Vertical, 2);
            for (line, class) in [(head, "heading"), (text, "dim-label")] {
                let line = gtk::Label::builder()
                    .label(line)
                    .xalign(0.0)
                    .wrap(true)
                    .max_width_chars(34)
                    .css_classes([class])
                    .build();
                both.append(&line);
            }
            row.append(&both);
            words.append(&row);
            parts.push(row.upcast());
        }
        let top = gtk::Box::builder().spacing(16).vexpand(true).build();
        top.append(&demo);
        top.append(&words);

        let (yes, no) = (pill("", true), pill("Not Now", false));
        let choices = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        choices.append(&no);
        choices.append(&yes);
        let page = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_start(16)
            .margin_end(28)
            .margin_bottom(24)
            .build();
        page.append(&top);
        page.append(&choices);
        parts.push(choices.upcast());
        for part in &parts {
            part.add_css_class("late");
        }
        Self {
            page,
            demo,
            parts,
            yes,
            no,
        }
    }

    fn play(&self) {
        self.demo.play();
        for (i, part) in self.parts.iter().enumerate() {
            let part = part.downgrade();
            let wait = Duration::from_millis(100 * (i as u64 + 1));
            glib::timeout_add_local_once(wait, move || {
                if let Some(part) = part.upgrade() {
                    part.add_css_class("shown");
                }
            });
        }
    }
}

/// Has another name than the one of 0.2, which only knew .deb files: everyone is asked once
/// more.
fn seen() -> Option<PathBuf> {
    Some(Dirs::for_user().ok()?.share.join("dragizy/welcomed-to-0.3"))
}

/// Dragizy's own menu entry, if some of the files it knows open with something else now.
fn could_open_files() -> Option<gio::AppInfo> {
    let id = format!("{APP_ID}.desktop");
    let is_ours = |app: &gio::AppInfo| app.id().is_some_and(|i| i == id);
    let opens = |kind: Kind| gio::AppInfo::default_for_type(kind.mime(), false);
    if Kind::ALL
        .map(opens)
        .iter()
        .flatten()
        .filter(|app| is_ours(app))
        .count()
        == Kind::ALL.len()
    {
        return None;
    }
    // None as well if it is not installed, only tried out.
    gio::AppInfo::all().into_iter().find(is_ours)
}

impl Ui {
    /// Shows the welcome page instead of the list, the first time only.
    pub fn welcome(self: &Rc<Self>) {
        if seen().is_none_or(|file| file.exists()) {
            return;
        }
        let welcome = &self.welcome;
        let ours = could_open_files();
        welcome.no.set_visible(ours.is_some());
        welcome.yes.set_label(if ours.is_some() {
            "Open These Files with Dragizy"
        } else {
            "Get Started"
        });
        self.on_click(&welcome.no, |ui| ui.leave_welcome());
        self.on_click(&welcome.yes, move |ui| {
            for kind in Kind::ALL {
                let ours = ours.as_ref();
                if let Some(Err(error)) = ours.map(|o| o.set_as_default_for_type(kind.mime())) {
                    ui.toasts.add_toast(adw::Toast::new(error.message()));
                }
            }
            ui.leave_welcome();
        });
        self.window.set_title(Some("Welcome to Dragizy"));
        self.show_page("welcome");
        welcome.yes.grab_focus();
        let ui = Rc::downgrade(self);
        welcome.page.connect_map(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.welcome.play();
            }
        });
    }

    fn leave_welcome(self: &Rc<Self>) {
        if let Some(file) = seen() {
            let _ = file.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(file, "");
        }
        self.show_apps();
    }
}
