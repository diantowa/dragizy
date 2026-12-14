//! What the window shows without a file: every app Dragizy installed, to open or remove.

use super::{RESTART, Ui, pill};
use adw::prelude::*;
use dragizy::apps::{App, Source};
use dragizy::{Dirs, update};
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

const ROW_ICON: i32 = 40;

pub struct List {
    pub page: gtk::Stack,
    rows: gtk::ListBox,
    /// Comes up while an app is dragged, to drop it on.
    trash: gtk::Revealer,
    pub choose: gtk::Button,
    /// Says that there is a newer Dragizy, and which one.
    pub update: gtk::Revealer,
    pub newer: RefCell<Option<String>>,
    update_text: gtk::Label,
    update_notes: gtk::Button,
    update_button: gtk::Button,
    restart_button: gtk::Button,
}

impl List {
    pub fn new() -> Self {
        let choose = pill("Choose a File…", true);
        let empty = adw::StatusPage::builder()
            .icon_name("package-x-generic-symbolic")
            .title("Drop an app here")
            .description("Apps you install show up in this window.")
            .child(&choose)
            .css_classes(["compact"])
            .build();
        let rows = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .valign(gtk::Align::Start)
            .build();
        let hint = gtk::Label::builder()
            .label("Drop a file here to install it. Start dragging an app to remove it.")
            .css_classes(["dim-label", "caption"])
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(16)
            .margin_top(6)
            .margin_bottom(20)
            .margin_start(24)
            .margin_end(24)
            .build();
        content.append(&rows);
        content.append(&hint);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(
                &adw::Clamp::builder()
                    .maximum_size(540)
                    .child(&content)
                    .build(),
            )
            .build();
        let can = gtk::Box::builder()
            .spacing(10)
            .css_classes(["trash"])
            .build();
        can.append(&gtk::Image::from_icon_name("user-trash-symbolic"));
        can.append(&gtk::Label::new(Some("Drop here to remove")));
        let trash = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .child(&can)
            .build();
        let apps = gtk::Overlay::builder().child(&scrolled).build();
        apps.add_overlay(&trash);
        let update_text = gtk::Label::builder()
            .hexpand(true)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let update_notes = action("What’s New", "What’s new in this version of Dragizy");
        let update_button = action("Update", "Update Dragizy");
        let restart_button = action("Restart", "Restart Dragizy");
        for button in [&update_button, &restart_button] {
            button.remove_css_class("flat");
            button.add_css_class("suggested-action");
        }
        restart_button.set_visible(false);
        let bar = gtk::Box::builder()
            .spacing(6)
            .css_classes(["update"])
            .build();
        bar.append(&update_text);
        for button in [&update_notes, &update_button, &restart_button] {
            bar.append(button);
        }
        let update = gtk::Revealer::builder().child(&bar).build();
        let page = gtk::Stack::new();
        page.add_named(&empty, Some("empty"));
        page.add_named(&apps, Some("apps"));
        Self {
            page,
            rows,
            trash,
            choose,
            update,
            newer: RefCell::default(),
            update_text,
            update_notes,
            update_button,
            restart_button,
        }
    }
}

impl Ui {
    pub fn show_apps(self: &Rc<Self>) {
        let apps = Dirs::for_user().map(|d| App::list(&d)).unwrap_or_default();
        self.list.rows.remove_all();
        for app in &apps {
            self.list.rows.append(&self.row(app));
        }
        let shown = if apps.is_empty() { "empty" } else { "apps" };
        self.list.page.set_visible_child_name(shown);
        self.window.set_title(Some("Applications"));
        self.show_page("apps");
    }

    /// Lets an app be dropped on the trash. The question is the same as for the button.
    pub fn accept_removals(self: &Rc<Self>) {
        let drop = gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gdk::DragAction::MOVE);
        let ui = Rc::downgrade(self);
        drop.connect_drop(move |_, value, _, _| {
            let Some(ui) = ui.upgrade() else { return false };
            let Ok(object) = value.get::<glib::BoxedAnyObject>() else {
                return false;
            };
            let Ok(app) = object.try_borrow::<App>() else {
                return false;
            };
            ui.ask_remove(&app);
            true
        });
        if let Some(can) = self.list.trash.child() {
            can.add_controller(drop);
        }
    }

    /// Makes a row something to drag, and shows the trash for as long as it is.
    fn drag_to_trash(&self, row: &adw::ActionRow, icon: &gtk::Image, app: &App) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .content(&gdk::ContentProvider::for_value(
                &glib::BoxedAnyObject::new(app.clone()).to_value(),
            ))
            .build();
        let (icon, lifted, trash) = (icon.clone(), row.downgrade(), self.list.trash.clone());
        source.connect_drag_begin(move |source, _| {
            let picture = gtk::WidgetPaintable::new(Some(&icon)).current_image();
            source.set_icon(Some(&picture), ROW_ICON / 2, ROW_ICON / 2);
            if let Some(row) = lifted.upgrade() {
                row.add_css_class("lifted");
            }
            trash.set_reveal_child(true);
        });
        let (lifted, trash) = (row.downgrade(), self.list.trash.clone());
        source.connect_drag_end(move |_, _, _| {
            if let Some(row) = lifted.upgrade() {
                row.remove_css_class("lifted");
            }
            trash.set_reveal_child(false);
        });
        row.add_controller(source);
    }

    fn row(self: &Rc<Self>, app: &App) -> adw::ActionRow {
        let from = match app.source {
            Source::File => "from a file",
            Source::System => "from your system, with its updates",
        };
        let subtitle = match app.commands.as_slice() {
            [] => format!("{}, {from}", app.version),
            commands => format!("Type {} in a terminal", commands.join(" or ")),
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&app.title))
            .subtitle(glib::markup_escape_text(&subtitle))
            .subtitle_lines(1)
            .build();
        let icon = gtk::Image::builder().pixel_size(ROW_ICON).build();
        if app.icon.starts_with('/') {
            icon.set_from_gicon(&gio::FileIcon::new(&gio::File::for_path(&app.icon)));
        } else if !app.icon.is_empty() {
            icon.set_icon_name(Some(&app.icon));
        } else if app.entry.is_none() {
            icon.set_icon_name(Some("utilities-terminal"));
        } else {
            icon.set_icon_name(Some("application-x-executable"));
        }
        row.add_prefix(&icon);
        self.drag_to_trash(&row, &icon, app);

        if let Some(entry) = app.entry.clone() {
            let open = action("Open", &format!("Open {}", app.title));
            self.on_click(&open, move |ui| {
                if let Err(error) = ui.launch(&entry) {
                    ui.toasts.add_toast(adw::Toast::new(&error));
                }
            });
            row.add_suffix(&open);
        }
        let full = format!("Remove {}", app.title);
        let remove = action("", &full);
        remove.set_icon_name("user-trash-symbolic");
        remove.set_tooltip_text(Some(&full));
        remove.add_css_class("remove");
        let app = app.clone();
        self.on_click(&remove, move |ui| ui.ask_remove(&app));
        row.add_suffix(&remove);
        row
    }

    fn ask_remove(self: &Rc<Self>, app: &App) {
        let mut body = "Its data and settings stay on this computer.".to_owned();
        if app.source == Source::System {
            body += " Removing it asks for your password.";
        }
        let ask = adw::AlertDialog::builder()
            .heading(format!("Remove {}?", app.title))
            .body(body)
            .close_response("cancel")
            .default_response("cancel")
            .build();
        ask.add_responses(&[("cancel", "Cancel"), ("remove", "Remove")]);
        ask.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        let (ui, app) = (self.clone(), app.clone());
        glib::spawn_future_local(async move {
            if ask.choose_future(Some(&ui.window)).await != "remove" {
                return;
            }
            let hold = ui.window.application().map(|a| a.hold());
            ui.list.rows.set_sensitive(false);
            let title = app.title.clone();
            let removed = gio::spawn_blocking(move || app.remove(&Dirs::for_user()?)).await;
            ui.list.rows.set_sensitive(true);
            let said = match removed {
                Ok(Ok(())) => format!("{title} was removed"),
                Ok(Err(error)) => error.to_string(),
                Err(_) => "Something went wrong.".into(),
            };
            ui.toasts.add_toast(
                adw::Toast::builder()
                    .title(glib::markup_escape_text(&said))
                    .timeout(6)
                    .build(),
            );
            ui.show_apps();
            drop(hold);
        });
    }

    /// Looks for a newer Dragizy without holding anything up, and offers it above the list.
    pub fn look_for_update(self: &Rc<Self>) {
        self.on_click(&self.list.update_notes, |ui| {
            if let Some(version) = ui.list.newer.borrow().as_ref() {
                let page = gtk::UriLauncher::new(&update::notes(version));
                page.launch(Some(&ui.window), gio::Cancellable::NONE, |_| ());
            }
        });
        self.on_click(&self.list.update_button, |ui| ui.update());
        self.on_click(&self.list.restart_button, |ui| {
            RESTART.store(true, Ordering::Relaxed);
            let windows = ui.window.application().map(|a| a.windows());
            for window in windows.unwrap_or_default() {
                window.close();
            }
        });
        let ui = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = gio::spawn_blocking(|| update::available(&Dirs::for_user().ok()?)).await;
            if let (Ok(Some(version)), Some(ui)) = (found, ui.upgrade()) {
                let text = format!("Dragizy {version} is ready");
                ui.list.update_text.set_label(&text);
                ui.list.newer.replace(Some(version));
                let apps = ui.pages.visible_child_name().as_deref() == Some("apps");
                ui.list.update.set_reveal_child(apps);
            }
        });
    }

    fn update(self: &Rc<Self>) {
        let Some(version) = self.list.newer.borrow().clone() else {
            return;
        };
        let button = &self.list.update_button;
        button.set_sensitive(false);
        button.set_label("Updating…");
        let hold = self.window.application().map(|a| a.hold());
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let name = version.clone();
            let done = gio::spawn_blocking(move || update::install(&name)).await;
            let list = &ui.list;
            let error = match done {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error.to_string()),
                Err(_) => Some("Something went wrong.".into()),
            };
            if let Some(error) = error {
                list.update_button.set_sensitive(true);
                list.update_button.set_label("Try Again");
                let error = adw::Toast::new(&glib::markup_escape_text(&error));
                ui.toasts.add_toast(error);
            } else {
                let text = format!("Dragizy {version} is installed");
                list.update_text.set_label(&text);
                list.update_button.set_visible(false);
                list.restart_button.set_visible(true);
            }
            drop(hold);
        });
    }
}

fn action(label: &str, full: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(full)]);
    button
}
