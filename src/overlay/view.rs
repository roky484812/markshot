//! A widget that draws with a callback using GTK snapshots (render nodes), so
//! the frozen full-screen image is a GPU texture and redrawing on every
//! pointer move stays smooth.

use std::cell::RefCell;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

type DrawFn = Box<dyn Fn(&RegionView, &gtk::Snapshot)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct RegionView {
        pub draw: RefCell<Option<DrawFn>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RegionView {
        const NAME: &'static str = "MarkShotRegionView";
        type Type = super::RegionView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for RegionView {}

    impl WidgetImpl for RegionView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if let Some(draw) = self.draw.borrow().as_ref() {
                draw(&self.obj(), snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct RegionView(ObjectSubclass<imp::RegionView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RegionView {
    pub fn new() -> Self {
        glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("focusable", true)
            .build()
    }

    /// Set the function that draws the widget.
    pub fn set_draw_func(&self, draw: impl Fn(&RegionView, &gtk::Snapshot) + 'static) {
        self.imp().draw.replace(Some(Box::new(draw)));
        self.queue_draw();
    }

    /// Drop the draw function (and whatever it captured).
    pub fn clear_draw_func(&self) {
        self.imp().draw.take();
    }
}

impl Default for RegionView {
    fn default() -> Self {
        Self::new()
    }
}
