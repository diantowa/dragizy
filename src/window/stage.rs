//! Draws what happens after the drop: the folder travels to the middle, becomes a progress
//! bar, and the bar becomes a check mark or an exclamation mark. One shape all the way.

use adw::prelude::*;
use adw::subclass::prelude::*;
use futures_channel::oneshot;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Done,
    Problem,
}

#[derive(Clone, Copy)]
struct Shape {
    width: f32,
    height: f32,
    radius: f32,
}

/// The front of the folder icon, which the bar grows out of.
const FOLDER: Shape = Shape {
    width: 92.0,
    height: 74.0,
    radius: 10.0,
};
const BAR: Shape = Shape {
    width: 280.0,
    height: 10.0,
    radius: 5.0,
};
const CIRCLE: Shape = Shape {
    width: 72.0,
    height: 72.0,
    radius: 36.0,
};
/// One sweep of light over the bar, in microseconds.
const SWEEP: i64 = 1_400_000;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Stage {
        pub folder: RefCell<Option<gdk::Paintable>>,
        /// Where the folder was on screen, its center, and how large it was drawn.
        pub from: Cell<(f32, f32)>,
        pub from_size: Cell<f32>,
        /// Each runs from 0 to 1, in this order.
        pub travel: Cell<f64>,
        pub to_bar: Cell<f64>,
        pub fill: Cell<f64>,
        pub to_mark: Cell<f64>,
        pub mark: Cell<f64>,
        pub outcome: Cell<Option<Outcome>>,
        pub sweep: Cell<f64>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub fill_animation: RefCell<Option<adw::TimedAnimation>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Stage {
        const NAME: &'static str = "DragizyStage";
        type Type = super::Stage;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Stage {}

    impl WidgetImpl for Stage {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(folder) = self.folder.borrow().clone() else {
                return;
            };
            let (from_x, y) = self.from.get();
            let x = mix(from_x, self.obj().width() as f32 / 2.0, self.travel.get());
            snapshot.translate(&graphene::Point::new(x, y));

            let to_bar = self.to_bar.get();
            // The picture is gone before the shape gets much flatter than it.
            let picture = (1.0 - to_bar * 4.0).max(0.0);
            if to_bar > 0.0 {
                snapshot.push_opacity((to_bar * 8.0).min(1.0));
                self.draw_shape(snapshot);
                snapshot.pop();
            }
            if picture > 0.0 {
                let size = mix(
                    self.from_size.get(),
                    folder.intrinsic_width() as f32,
                    self.travel.get(),
                );
                snapshot.push_opacity(picture);
                snapshot.save();
                snapshot.translate(&graphene::Point::new(-size / 2.0, -size / 2.0));
                folder.snapshot(snapshot, size.into(), size.into());
                snapshot.restore();
                snapshot.pop();
            }
        }
    }

    impl Stage {
        fn draw_shape(&self, snapshot: &gtk::Snapshot) {
            let to_mark = self.to_mark.get();
            let shape = between(between(FOLDER, BAR, self.to_bar.get()), CIRCLE, to_mark);
            let area = graphene::Rect::new(
                -shape.width / 2.0,
                -shape.height / 2.0,
                shape.width,
                shape.height,
            );
            // Deprecated, but the replacement needs libadwaita 1.6, newer than Ubuntu 24.04 has.
            #[allow(deprecated)]
            let accent = self.obj().style_context().lookup_color("accent_bg_color");
            let accent = accent.unwrap_or(gdk::RGBA::new(0.21, 0.52, 0.89, 1.0));
            let track = self.obj().color().with_alpha(0.14);
            let folder = gdk::RGBA::new(0.64, 0.79, 0.93, 1.0);
            let result = match self.outcome.get() {
                Some(Outcome::Problem) => gdk::RGBA::new(0.88, 0.11, 0.14, 1.0),
                _ => gdk::RGBA::new(0.15, 0.64, 0.41, 1.0),
            };

            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(area, shape.radius));
            snapshot.append_color(&track, &area);
            // On top and fading out: mixing the two colors would pass through a dull grey.
            let left = (1.0 - self.to_bar.get()).clamp(0.0, 1.0) as f32;
            snapshot.append_color(&folder.with_alpha(left), &area);
            let filled = shape.width * self.fill.get() as f32;
            let part = graphene::Rect::new(area.x(), area.y(), filled, shape.height);
            snapshot.append_color(&accent, &part);
            let busy = self.tick.borrow().is_some() && self.to_bar.get() > 0.9;
            if busy {
                let light = shape.width * 0.3;
                let left = mix(area.x() - light, area.x() + shape.width, self.sweep.get());
                let clear = accent.with_alpha(0.0);
                snapshot.append_linear_gradient(
                    &graphene::Rect::new(left, area.y(), light, shape.height),
                    &graphene::Point::new(left, 0.0),
                    &graphene::Point::new(left + light, 0.0),
                    &[
                        gsk::ColorStop::new(0.0, clear),
                        gsk::ColorStop::new(0.5, accent.with_alpha(0.45)),
                        gsk::ColorStop::new(1.0, clear),
                    ],
                );
            }
            if to_mark > 0.0 {
                snapshot.append_color(&result.with_alpha(to_mark.min(1.0) as f32), &area);
            }
            snapshot.pop();
            self.draw_mark(snapshot);
        }

        /// Draws the check or exclamation mark as if with a pen.
        fn draw_mark(&self, snapshot: &gtk::Snapshot) {
            let drawn = self.mark.get() as f32;
            if drawn <= 0.0 {
                return;
            }
            let pen = gsk::Stroke::new(6.0);
            pen.set_line_cap(gsk::LineCap::Round);
            pen.set_line_join(gsk::LineJoin::Round);
            let line = gsk::PathBuilder::new();
            if self.outcome.get() == Some(Outcome::Problem) {
                line.move_to(0.0, -16.0);
                line.line_to(0.0, 4.0);
            } else {
                line.move_to(-14.0, 1.0);
                line.line_to(-4.0, 11.0);
                line.line_to(15.0, -10.0);
            }
            let line = gsk::PathMeasure::new(&line.to_path());
            let part = gsk::PathBuilder::new();
            let end = line.point(line.length() * drawn.min(1.0));
            if let (Some(start), Some(end)) = (line.point(0.0), end) {
                part.add_segment(&line.path(), &start, &end);
            }
            snapshot.append_stroke(&part.to_path(), &pen, &gdk::RGBA::WHITE);
            if self.outcome.get() == Some(Outcome::Problem) {
                let dot = gsk::PathBuilder::new();
                dot.add_circle(&graphene::Point::new(0.0, 16.0), 3.5 * drawn);
                snapshot.append_fill(&dot.to_path(), gsk::FillRule::Winding, &gdk::RGBA::WHITE);
            }
        }
    }
}

glib::wrapper! {
    pub struct Stage(ObjectSubclass<imp::Stage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Stage {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("can-target", false)
            .build()
    }

    /// Takes over from `folder`, moves to the middle and turns into an empty bar.
    /// Returns the height of the middle of the bar.
    pub fn take(&self, folder: &gtk::Widget) -> f32 {
        let imp = self.imp();
        self.clear();
        let bounds = folder
            .compute_bounds(self)
            .unwrap_or_else(|| graphene::Rect::new(0.0, 0.0, 112.0, 112.0));
        let center = bounds.center();
        imp.from.set((center.x(), center.y()));
        imp.from_size.set(bounds.width());
        imp.folder.replace(Some(
            gtk::WidgetPaintable::new(Some(folder)).current_image(),
        ));
        self.queue_draw();
        center.y()
    }

    pub fn clear(&self) {
        let imp = self.imp();
        self.set_busy(false);
        if let Some(old) = imp.fill_animation.take() {
            old.pause();
        }
        imp.folder.take();
        imp.outcome.set(None);
        for value in [&imp.travel, &imp.to_bar, &imp.fill, &imp.to_mark, &imp.mark] {
            value.set(0.0);
        }
        self.queue_draw();
    }

    pub async fn become_bar(&self) {
        let travel = self.spring(|imp| &imp.travel);
        // The change starts while the folder is still arriving, so it reads as one move.
        glib::timeout_future(Duration::from_millis(180)).await;
        let to_bar = self.spring(|imp| &imp.to_bar);
        let _ = travel.await;
        let _ = to_bar.await;
        self.set_busy(true);
    }

    /// Moves the bar to this part of the whole. A newer call takes over from an older one.
    pub fn progress(&self, part: f64) -> oneshot::Receiver<()> {
        if let Some(old) = self.imp().fill_animation.take() {
            old.pause();
        }
        let animation = self.timed(|imp| &imp.fill, part, 250);
        let done = finished(&animation);
        animation.play();
        self.imp().fill_animation.replace(Some(animation));
        done
    }

    pub async fn finish(&self, outcome: Outcome) {
        self.set_busy(false);
        self.imp().outcome.set(Some(outcome));
        let circle = self.spring(|imp| &imp.to_mark);
        glib::timeout_future(Duration::from_millis(150)).await;
        let mark = self.timed(|imp| &imp.mark, 1.0, 250);
        let drawn = finished(&mark);
        mark.play();
        let _ = circle.await;
        let _ = drawn.await;
    }

    /// A light runs over the bar while work goes on, so a slow step does not look stuck.
    fn set_busy(&self, busy: bool) {
        let imp = self.imp();
        if let Some(tick) = imp.tick.take() {
            tick.remove();
        }
        if busy && self.settings().is_gtk_enable_animations() {
            let start = Cell::new(None);
            let tick = self.add_tick_callback(move |stage, clock| {
                let now = clock.frame_time();
                let since = now - start.get().unwrap_or(now);
                start.set(Some(now - since));
                stage.imp().sweep.set((since % SWEEP) as f64 / SWEEP as f64);
                stage.queue_draw();
                glib::ControlFlow::Continue
            });
            imp.tick.replace(Some(tick));
        }
        self.queue_draw();
    }

    fn spring(&self, value: fn(&imp::Stage) -> &Cell<f64>) -> oneshot::Receiver<()> {
        // Critically damped: it settles in about 0.4 s and never bounces.
        let spring = adw::SpringParams::new(1.0, 1.0, 320.0);
        let animation = adw::SpringAnimation::new(self, 0.0, 1.0, spring, self.target(value));
        animation.set_epsilon(0.004);
        let done = finished(&animation);
        animation.play();
        done
    }

    fn timed(&self, value: fn(&imp::Stage) -> &Cell<f64>, to: f64, ms: u32) -> adw::TimedAnimation {
        let from = value(self.imp()).get();
        let animation = adw::TimedAnimation::new(self, from, to, ms, self.target(value));
        animation.set_easing(adw::Easing::EaseOutCubic);
        animation
    }

    fn target(&self, value: fn(&imp::Stage) -> &Cell<f64>) -> adw::CallbackAnimationTarget {
        let stage = self.downgrade();
        adw::CallbackAnimationTarget::new(move |now| {
            if let Some(stage) = stage.upgrade() {
                value(stage.imp()).set(now);
                stage.queue_draw();
            }
        })
    }
}

/// Resolves when the animation ends, at once if the user turned animations off.
fn finished(animation: &impl IsA<adw::Animation>) -> oneshot::Receiver<()> {
    let (sender, receiver) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    animation.connect_done(move |_| {
        if let Some(sender) = sender.take() {
            let _ = sender.send(());
        }
    });
    receiver
}

fn mix(from: f32, to: f32, part: f64) -> f32 {
    from + (to - from) * part as f32
}

fn between(from: Shape, to: Shape, part: f64) -> Shape {
    Shape {
        width: mix(from.width, to.width, part),
        height: mix(from.height, to.height, part),
        radius: mix(from.radius, to.radius, part),
    }
}
