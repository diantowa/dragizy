//! The picture on the welcome page: an app glides into a folder, and together they are
//! Dragizy's icon. Plays once. With animations turned off it is simply the icon.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, OnceCell};
use std::time::Duration;

/// The same shapes and colors as `data/app.dragizy.Dragizy.svg`, which is 128 wide.
const BACK: &str = "M8 45a12 12 0 0 1 12-12h21c4.5 0 7 1.5 9.5 4.5l2.7 3.2c1.2 1.5 2.8 2.3 \
                    4.8 2.3h50a12 12 0 0 1 12 12v51a12 12 0 0 1-12 12H20A12 12 0 0 1 8 106z";
const TILE: f32 = 68.0;
const BANDS: [&str; 9] = [
    "#2f62ff", "#6fa0ff", "#b9d1ff", "#fff1e0", "#ffd0a3", "#ffa066", "#ff6a3d", "#e63a4d",
    "#b01a5c",
];

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Demo {
        /// 0 is beside the folder, 1 is in it.
        pub travel: Cell<f64>,
        pub animation: OnceCell<adw::SpringAnimation>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Demo {
        const NAME: &'static str = "DragizyDemo";
        type Type = super::Demo;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Demo {}

    impl WidgetImpl for Demo {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let at = self.travel.get() as f32;
            let mix = |from: f32, to: f32| from + (to - from) * at;
            // Makes room for the app beside it, and ends in the middle.
            let middle = (self.obj().width() as f32 - 128.0) / 2.0;
            snapshot.translate(&graphene::Point::new(mix(middle + 36.0, middle), 18.0));

            let back = gsk::Path::parse(BACK).expect("a valid path");
            snapshot.push_fill(&back, gsk::FillRule::Winding);
            fade(snapshot, 33.0, 118.0, "#2a49e6", "#0f1c74");
            snapshot.pop();

            // Up from the side, over the edge, and down into the folder.
            let curve = |from: f32, over: f32, to: f32| {
                let left = 1.0 - at;
                left * left * from + 2.0 * left * at * over + at * at * to
            };
            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                curve(-34.0, 20.0, 65.0),
                curve(76.0, -6.0, 40.0),
            ));
            snapshot.rotate(mix(0.0, -9.0));
            let half = TILE / 2.0;
            let area = graphene::Rect::new(-half, -half, TILE, TILE);
            let shape = gsk::RoundedRect::from_rect(area, 17.5);
            let outline = gsk::PathBuilder::new();
            outline.add_rounded_rect(&shape);
            let outline = outline.to_path();
            snapshot.push_fill(&outline, gsk::FillRule::Winding);
            for (i, band) in BANDS.iter().enumerate() {
                if i == 0 {
                    snapshot.append_color(&color(band), &area);
                    continue;
                }
                let circle = gsk::PathBuilder::new();
                let radius = 12.0 + 8.0 * (BANDS.len() - 1 - i) as f32;
                circle.add_circle(&graphene::Point::new(33.0, 36.0), radius);
                snapshot.append_fill(&circle.to_path(), gsk::FillRule::Winding, &color(band));
            }
            snapshot.pop();
            let edge = gdk::RGBA::WHITE.with_alpha(0.38);
            snapshot.append_stroke(&outline, &gsk::Stroke::new(1.6), &edge);
            snapshot.restore();

            let front = graphene::Rect::new(8.0, 68.0, 112.0, 50.0);
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(front, 12.0));
            fade(snapshot, 68.0, 118.0, "#a5c9ff", "#3d74f0");
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Demo(ObjectSubclass<imp::Demo>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Demo {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("width-request", 210)
            .property("height-request", 146)
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .build()
    }

    /// A moment after the page is there, so it is not missed.
    pub fn play(&self) {
        if !adw::is_animations_enabled(self) {
            self.imp().travel.set(1.0);
            return;
        }
        let demo = self.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(800), move || {
            let Some(demo) = demo.upgrade() else { return };
            let animation = demo.imp().animation.get_or_init(|| {
                let target = demo.downgrade();
                let target = adw::CallbackAnimationTarget::new(move |value| {
                    if let Some(demo) = target.upgrade() {
                        demo.imp().travel.set(value);
                        demo.queue_draw();
                    }
                });
                // Settles in about 0.9 seconds, without swinging past the end.
                let spring = adw::SpringParams::new(1.0, 1.0, 60.0);
                adw::SpringAnimation::new(&demo, 0.0, 1.0, spring, target)
            });
            animation.play();
        });
    }
}

fn color(text: &str) -> gdk::RGBA {
    gdk::RGBA::parse(text).expect("a valid color")
}

/// Fills what is clipped with two colors, from one height to another.
fn fade(snapshot: &gtk::Snapshot, top: f32, bottom: f32, from: &str, to: &str) {
    snapshot.append_linear_gradient(
        &graphene::Rect::new(0.0, top, 128.0, bottom - top),
        &graphene::Point::new(0.0, top),
        &graphene::Point::new(0.0, bottom),
        &[
            gsk::ColorStop::new(0.0, color(from)),
            gsk::ColorStop::new(1.0, color(to)),
        ],
    );
}
