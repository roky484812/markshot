//! Region selection: the frozen screenshot shown full screen on every monitor,
//! with a selection rectangle, resize handles, magnifier and action bar.
//!
//! One undecorated window per monitor shows that monitor's part of the frozen
//! image. All windows share one [`State`]; selections use global logical
//! coordinates, so they can span monitors. The result is cropped from the
//! frozen image, so the overlay itself never appears in it.

mod action_bar;
pub mod region;
mod view;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk};
use image::RgbaImage;

use crate::capture::{self, geometry, geometry::Rect};
use crate::output::clipboard;
use crate::settings::{COPY_TO_CLIPBOARD, LAST_REGION, REMEMBER_LAST_REGION, SHOW_MAGNIFIER};
use action_bar::BarAction;
use region::{DragKind, Handle, RectF, Selection};
use view::RegionView;

/// How close (logical px) the pointer must be to grab a handle.
const HIT_RADIUS: f64 = 12.0;
const HANDLE_RADIUS: f32 = 5.0;
const BAR_MARGIN: f64 = 10.0;
const LABEL_GAP: f64 = 6.0;
/// Pixels shown across the magnifier (odd, so the pointer pixel is the centre).
const MAGNIFIER_PIXELS: u32 = 15;
const MAGNIFIER_CELL: f32 = 10.0;
const MAGNIFIER_OFFSET: f32 = 24.0;

const ACCENT: gdk::RGBA = gdk::RGBA::new(0.208, 0.518, 0.894, 1.0);
const WHITE: gdk::RGBA = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
const SHADE: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.45);
const SHADE_LIGHT: gdk::RGBA = gdk::RGBA::new(0.0, 0.0, 0.0, 0.25);

/// What the user chose to do with the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The normal pipeline (save and/or copy, per settings).
    Capture,
    /// Clipboard only, nothing saved.
    Copy,
}

pub struct Selected {
    pub image: RgbaImage,
    pub action: Action,
    /// Whether the image was already put on the clipboard (done while the
    /// overlay still had focus, which GNOME requires).
    pub copied: bool,
}

struct Screen {
    area: RectF,
    scale: f64,
    window: gtk::Window,
    view: RegionView,
    bar: gtk::Box,
    size_label: gtk::Label,
    hint: gtk::Label,
}

struct State {
    app: adw::Application,
    settings: gio::Settings,
    desktop: Arc<RgbaImage>,
    texture: gdk::Texture,
    /// The logical desktop area the frozen image covers.
    layout: Rect,
    selection: Selection,
    /// Last pointer position (global logical coordinates).
    pointer: Option<(f64, f64)>,
    show_magnifier: bool,
    copy_mode: bool,
    screens: Vec<Screen>,
    /// Taken when the overlay finishes; `None` means it's closed.
    sender: Option<async_channel::Sender<Option<Selected>>>,
    /// An accepted selection is being cropped; ignore further input.
    busy: bool,
    magnifier: RefCell<Option<((i64, i64), gdk::Texture)>>,
}

type Shared = Rc<RefCell<State>>;

impl State {
    /// The monitor scale to resample to, if the selection lies on one monitor.
    fn native_scale(&self, r: &RectF) -> Option<f64> {
        self.screens
            .iter()
            .find(|s| s.area.encloses(r))
            .map(|s| s.scale)
    }

    /// Size in pixels of the image the selection will produce.
    fn output_size(&self, r: &RectF) -> (u32, u32) {
        let (px, resize) = geometry::output_geometry(
            self.desktop.dimensions(),
            self.layout,
            r.to_rect(),
            self.native_scale(r),
        );
        resize.unwrap_or((px.width.max(0) as u32, px.height.max(0) as u32))
    }

    fn areas(&self) -> Vec<RectF> {
        self.screens.iter().map(|s| s.area).collect()
    }

    fn magnifier_visible(&self) -> bool {
        self.show_magnifier
            && match self.selection.drag_kind() {
                None => self.selection.rect().is_none(),
                Some(kind) => kind != DragKind::Move,
            }
    }
}

/// Show the overlay over `desktop` (a screenshot of the whole desktop) and
/// wait for the user. `None` means cancelled.
pub async fn select_region(
    app: &adw::Application,
    settings: &gio::Settings,
    desktop: RgbaImage,
    copy_mode: bool,
) -> Option<Selected> {
    let display = gdk::Display::default()?;
    let monitors: Vec<gdk::Monitor> = display
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .collect();
    let rects: Vec<Rect> = monitors.iter().map(capture::logical_rect).collect();
    let layout = geometry::bounding_box(&rects)?;

    let (sender, receiver) = async_channel::bounded(1);
    let shared: Shared = Rc::new(RefCell::new(State {
        app: app.clone(),
        settings: settings.clone(),
        texture: clipboard::texture(&desktop),
        desktop: Arc::new(desktop),
        layout,
        selection: Selection::new(RectF::from(layout)),
        pointer: None,
        show_magnifier: settings.boolean(SHOW_MAGNIFIER),
        copy_mode,
        screens: Vec::new(),
        sender: Some(sender),
        busy: false,
        magnifier: RefCell::new(None),
    }));

    let screens: Vec<Screen> = monitors
        .iter()
        .enumerate()
        .map(|(i, monitor)| build_screen(&shared, i, monitor))
        .collect();
    let windows: Vec<gtk::Window> = screens.iter().map(|s| s.window.clone()).collect();
    shared.borrow_mut().screens = screens;

    restore_last_region(&shared);
    refresh(&shared);
    for window in windows {
        window.present();
    }

    receiver.recv().await.ok().flatten()
}

fn build_screen(shared: &Shared, index: usize, monitor: &gdk::Monitor) -> Screen {
    let weak = Rc::downgrade(shared);
    let area = RectF::from(capture::logical_rect(monitor));
    let copy_mode = shared.borrow().copy_mode;

    let view = RegionView::new();
    view.set_cursor_from_name(Some("crosshair"));
    {
        let weak = weak.clone();
        view.set_draw_func(move |view, snapshot| {
            if let Some(shared) = weak.upgrade()
                && let Ok(state) = shared.try_borrow()
            {
                draw(&state, index, view, snapshot);
            }
        });
    }

    let hint = gtk::Label::builder()
        .label(if copy_mode {
            "Select an area to copy  ·  Enter to copy  ·  Esc to cancel"
        } else {
            "Drag to select an area  ·  Enter to capture  ·  Ctrl+C to copy  ·  Esc to cancel"
        })
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .can_target(false)
        .css_classes(["markshot-overlay-hint"])
        .build();

    let size_label = gtk::Label::builder()
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .can_target(false)
        .visible(false)
        .css_classes(["markshot-size-label"])
        .build();

    let bar = {
        let weak = weak.clone();
        action_bar::build(copy_mode, move |action| {
            let Some(shared) = weak.upgrade() else { return };
            match action {
                BarAction::Capture => accept(&shared, Action::Capture),
                BarAction::Copy => accept(&shared, Action::Copy),
                BarAction::Cancel => finish(&shared, None),
            }
        })
    };

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&view));
    overlay.add_overlay(&hint);
    overlay.add_overlay(&size_label);
    overlay.add_overlay(&bar);

    let window = gtk::Window::builder()
        .application(&shared.borrow().app)
        .title("MarkShot: Select an Area")
        .decorated(false)
        .css_classes(["markshot-overlay"])
        .child(&overlay)
        .build();
    window.fullscreen_on_monitor(monitor);

    add_pointer_controllers(&weak, &view, area);

    let keys = gtk::EventControllerKey::new();
    {
        let weak = weak.clone();
        keys.connect_key_pressed(move |_, keyval, _, modifiers| match weak.upgrade() {
            Some(shared) => handle_key(&shared, index, keyval, modifiers),
            None => glib::Propagation::Proceed,
        });
    }
    window.add_controller(keys);

    // Alt+F4 or the compositor closing one window cancels the whole overlay.
    window.connect_close_request(move |_| {
        if let Some(shared) = weak.upgrade() {
            glib::idle_add_local_once(move || finish(&shared, None));
        }
        glib::Propagation::Stop
    });

    Screen {
        area,
        scale: monitor.scale(),
        window,
        view,
        bar,
        size_label,
        hint,
    }
}

/// Drag, click and motion handling on one screen's view.
fn add_pointer_controllers(weak: &std::rc::Weak<RefCell<State>>, view: &RegionView, area: RectF) {
    let global = move |x: f64, y: f64| (x + area.x, y + area.y);

    // Drags keep reporting coordinates relative to the window they started
    // in, even past its edges, so selections can continue onto other monitors.
    let drag = gtk::GestureDrag::new();
    {
        let weak = weak.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let Some(shared) = weak.upgrade() else { return };
            {
                let mut st = shared.borrow_mut();
                if st.busy {
                    return;
                }
                let (gx, gy) = global(x, y);
                st.selection.begin(gx, gy, HIT_RADIUS);
                st.pointer = Some((gx, gy));
            }
            refresh(&shared);
        });
    }
    {
        let weak = weak.clone();
        drag.connect_drag_update(move |gesture, dx, dy| {
            let Some(shared) = weak.upgrade() else { return };
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            {
                let mut st = shared.borrow_mut();
                if st.busy {
                    return;
                }
                let (gx, gy) = global(sx + dx, sy + dy);
                st.selection.update(gx, gy);
                st.pointer = Some((gx, gy));
            }
            refresh(&shared);
        });
    }
    {
        let weak = weak.clone();
        drag.connect_drag_end(move |gesture, _, _| {
            let Some(shared) = weak.upgrade() else { return };
            let cursor = {
                let mut st = shared.borrow_mut();
                if st.busy {
                    return;
                }
                st.selection.end();
                st.pointer
                    .map(|(x, y)| st.selection.hit(x, y, HIT_RADIUS).cursor())
            };
            if let (Some(cursor), Some(widget)) = (cursor, gesture.widget()) {
                widget.set_cursor_from_name(Some(cursor));
            }
            refresh(&shared);
        });
    }
    view.add_controller(drag);

    // Double-click inside the selection accepts it; right-click clears it,
    // or cancels when there is nothing selected.
    let click = gtk::GestureClick::builder().button(0).build();
    {
        let weak = weak.clone();
        click.connect_pressed(move |gesture, n_press, x, y| {
            let Some(shared) = weak.upgrade() else { return };
            let (gx, gy) = global(x, y);
            let (inside, has_selection, copy_mode) = {
                let st = shared.borrow();
                (
                    st.selection.rect().is_some_and(|r| r.contains(gx, gy)),
                    st.selection.rect().is_some(),
                    st.copy_mode,
                )
            };
            match gesture.current_button() {
                gdk::BUTTON_PRIMARY if n_press == 2 && inside => {
                    accept(&shared, default_action(copy_mode));
                }
                gdk::BUTTON_SECONDARY if has_selection => {
                    shared.borrow_mut().selection.set(None);
                    refresh(&shared);
                }
                gdk::BUTTON_SECONDARY => finish(&shared, None),
                _ => {}
            }
        });
    }
    view.add_controller(click);

    let motion = gtk::EventControllerMotion::new();
    {
        let weak = weak.clone();
        motion.connect_motion(move |controller, x, y| {
            let Some(shared) = weak.upgrade() else { return };
            let cursor = {
                let mut st = shared.borrow_mut();
                let (gx, gy) = global(x, y);
                st.pointer = Some((gx, gy));
                // Keep the cursor of the drag in progress.
                st.selection
                    .drag_kind()
                    .is_none()
                    .then(|| st.selection.hit(gx, gy, HIT_RADIUS).cursor())
            };
            if let (Some(cursor), Some(widget)) = (cursor, controller.widget()) {
                widget.set_cursor_from_name(Some(cursor));
            }
            let st = shared.borrow();
            if st.show_magnifier {
                for screen in &st.screens {
                    screen.view.queue_draw();
                }
            }
        });
    }
    view.add_controller(motion);
}

fn default_action(copy_mode: bool) -> Action {
    if copy_mode {
        Action::Copy
    } else {
        Action::Capture
    }
}

fn handle_key(
    shared: &Shared,
    index: usize,
    keyval: gdk::Key,
    modifiers: gdk::ModifierType,
) -> glib::Propagation {
    if shared.borrow().busy {
        return glib::Propagation::Stop;
    }
    let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
    let step = if ctrl { 10.0 } else { 1.0 };

    let arrow = match keyval {
        gdk::Key::Left | gdk::Key::KP_Left => Some((-step, 0.0)),
        gdk::Key::Right | gdk::Key::KP_Right => Some((step, 0.0)),
        gdk::Key::Up | gdk::Key::KP_Up => Some((0.0, -step)),
        gdk::Key::Down | gdk::Key::KP_Down => Some((0.0, step)),
        _ => None,
    };
    if let Some((dx, dy)) = arrow {
        {
            let mut st = shared.borrow_mut();
            if shift {
                st.selection.grow(dx, dy);
            } else {
                st.selection.nudge(dx, dy);
            }
        }
        refresh(shared);
        return glib::Propagation::Stop;
    }

    match keyval.to_lower() {
        gdk::Key::Escape => finish(shared, None),
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => {
            let copy_mode = shared.borrow().copy_mode;
            accept(shared, default_action(copy_mode));
        }
        gdk::Key::c if ctrl => accept(shared, Action::Copy),
        gdk::Key::a if ctrl => {
            {
                let mut st = shared.borrow_mut();
                let areas = st.areas();
                let target = st
                    .pointer
                    .and_then(|(x, y)| areas.iter().position(|a| a.contains(x, y)))
                    .unwrap_or(index);
                if let Some(area) = areas.get(target) {
                    st.selection.set(Some(*area));
                }
            }
            refresh(shared);
        }
        gdk::Key::space => {
            {
                let mut st = shared.borrow_mut();
                st.show_magnifier = !st.show_magnifier;
            }
            refresh(shared);
        }
        _ => return glib::Propagation::Proceed,
    }
    glib::Propagation::Stop
}

fn restore_last_region(shared: &Shared) {
    let mut st = shared.borrow_mut();
    if !st.settings.boolean(REMEMBER_LAST_REGION) {
        return;
    }
    if let Some((x, y, w, h)) = st.settings.value(LAST_REGION).get::<(i32, i32, i32, i32)>()
        && w > 0
        && h > 0
    {
        st.selection.set(Some(RectF::from(Rect::new(x, y, w, h))));
    }
}

/// Update the action bar, size label and hint, and redraw every screen.
fn refresh(shared: &Shared) {
    let st = shared.borrow();
    let selection = st.selection.rect();
    let dragging = st.selection.drag_kind().is_some();
    let areas = st.areas();

    let bar_screen = selection
        .filter(|_| !dragging)
        .and_then(|r| region::pick_monitor(&areas, r.x + r.width / 2.0, r.bottom() - 1.0, &r));
    let label_screen = selection.and_then(|r| region::pick_monitor(&areas, r.x, r.y, &r));
    let size_text = selection.map(|r| {
        let (w, h) = st.output_size(&r);
        format!("{w} × {h}")
    });

    for (i, screen) in st.screens.iter().enumerate() {
        screen.view.queue_draw();
        screen.hint.set_visible(selection.is_none() && !dragging);

        match selection {
            Some(r) if bar_screen == Some(i) => {
                screen.bar.set_visible(true);
                let (width, height) = natural_size(screen.bar.upcast_ref());
                let (x, y) = region::place_bar(&r, width, height, &screen.area, BAR_MARGIN);
                set_position(screen.bar.upcast_ref(), &screen.area, x, y);
            }
            _ => screen.bar.set_visible(false),
        }

        match (selection, &size_text) {
            (Some(r), Some(text)) if label_screen == Some(i) => {
                screen.size_label.set_text(text);
                screen.size_label.set_visible(true);
                let (width, height) = natural_size(screen.size_label.upcast_ref());
                let (x, y) = region::place_label(&r, width, height, &screen.area, LABEL_GAP);
                set_position(screen.size_label.upcast_ref(), &screen.area, x, y);
            }
            _ => screen.size_label.set_visible(false),
        }
    }
}

/// Natural size of `widget` without its margins (which we use for positioning;
/// GTK's measurements include them).
fn natural_size(widget: &gtk::Widget) -> (f64, f64) {
    let (_, natural) = widget.preferred_size();
    (
        f64::from(natural.width() - widget.margin_start() - widget.margin_end()),
        f64::from(natural.height() - widget.margin_top() - widget.margin_bottom()),
    )
}

/// Place an overlay child (aligned top-left) at global (`x`, `y`).
fn set_position(widget: &gtk::Widget, area: &RectF, x: f64, y: f64) {
    widget.set_margin_start((x - area.x).round().max(0.0) as i32);
    widget.set_margin_top((y - area.y).round().max(0.0) as i32);
}

/// Crop the selection, copy it if wanted (while we still have focus), close.
fn accept(shared: &Shared, action: Action) {
    let job = {
        let mut st = shared.borrow_mut();
        if st.busy || st.sender.is_none() {
            return;
        }
        let Some(r) = st.selection.rect() else { return };
        st.busy = true;

        let rect = r.to_rect();
        if st.settings.boolean(REMEMBER_LAST_REGION)
            && let Err(err) = st.settings.set_value(
                LAST_REGION,
                &(rect.x, rect.y, rect.width, rect.height).to_variant(),
            )
        {
            eprintln!("markshot: could not remember the region: {err}");
        }
        let copy = action == Action::Copy || st.settings.boolean(COPY_TO_CLIPBOARD);
        (
            Arc::clone(&st.desktop),
            st.layout,
            rect,
            st.native_scale(&r),
            copy,
            st.app.clone(),
        )
    };
    let (desktop, layout, rect, scale, copy, app) = job;

    let shared = Rc::clone(shared);
    glib::spawn_future_local(async move {
        let cropped =
            gio::spawn_blocking(move || capture::crop_logical(&desktop, layout, rect, scale)).await;
        let Ok(Some(image)) = cropped else {
            eprintln!("markshot: the selection could not be cropped");
            finish(&shared, None);
            return;
        };
        let focused = shared.borrow().screens.iter().any(|s| s.window.is_active());
        let copied = copy && focused;
        if copied {
            clipboard::copy(&app, &clipboard::texture(&image));
        }
        finish(
            &shared,
            Some(Selected {
                image,
                action,
                copied,
            }),
        );
    });
}

/// Close every overlay window and deliver the result (once).
fn finish(shared: &Shared, result: Option<Selected>) {
    let (screens, sender) = {
        let mut st = shared.borrow_mut();
        let Some(sender) = st.sender.take() else {
            return;
        };
        (std::mem::take(&mut st.screens), sender)
    };
    for screen in screens {
        screen.view.clear_draw_func();
        screen.window.destroy();
    }
    let _ = sender.try_send(result);
}

fn draw(st: &State, index: usize, view: &RegionView, snapshot: &gtk::Snapshot) {
    let Some(screen) = st.screens.get(index) else {
        return;
    };
    let area = screen.area;
    let (w, h) = (view.width() as f32, view.height() as f32);

    // The frozen desktop, positioned so this monitor's part fills the window.
    snapshot.append_texture(
        &st.texture,
        &graphene::Rect::new(
            (f64::from(st.layout.x) - area.x) as f32,
            (f64::from(st.layout.y) - area.y) as f32,
            st.layout.width as f32,
            st.layout.height as f32,
        ),
    );

    match st.selection.rect() {
        None => snapshot.append_color(&SHADE_LIGHT, &graphene::Rect::new(0.0, 0.0, w, h)),
        Some(r) => {
            let x0 = (r.x - area.x) as f32;
            let y0 = (r.y - area.y) as f32;
            let x1 = (r.right() - area.x) as f32;
            let y1 = (r.bottom() - area.y) as f32;

            // Shade everything outside the selection.
            let shade = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (ax, bx) = (ax.clamp(0.0, w), bx.clamp(0.0, w));
                let (ay, by) = (ay.clamp(0.0, h), by.clamp(0.0, h));
                if bx > ax && by > ay {
                    snapshot.append_color(&SHADE, &graphene::Rect::new(ax, ay, bx - ax, by - ay));
                }
            };
            shade(0.0, 0.0, w, y0);
            shade(0.0, y1, w, h);
            shade(0.0, y0, x0, y1);
            shade(x1, y0, w, y1);

            // Border just outside the selection, so it never covers content.
            let outline = graphene::Rect::new(x0 - 2.0, y0 - 2.0, x1 - x0 + 4.0, y1 - y0 + 4.0);
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(outline, 0.0),
                &[2.0; 4],
                &[ACCENT; 4],
            );

            if st.selection.drag_kind() != Some(DragKind::Create) {
                for handle in Handle::ALL {
                    let (hx, hy) = handle.point(&r);
                    draw_handle(snapshot, (hx - area.x) as f32, (hy - area.y) as f32);
                }
            }
        }
    }

    if st.magnifier_visible()
        && let Some((gx, gy)) = st.pointer
        && area.contains(gx, gy)
    {
        draw_magnifier(
            st,
            snapshot,
            (gx, gy),
            ((gx - area.x) as f32, (gy - area.y) as f32),
            (w, h),
        );
    }
}

fn draw_handle(snapshot: &gtk::Snapshot, x: f32, y: f32) {
    let r = HANDLE_RADIUS;
    let circle =
        gsk::RoundedRect::from_rect(graphene::Rect::new(x - r, y - r, 2.0 * r, 2.0 * r), r);
    snapshot.push_rounded_clip(&circle);
    snapshot.append_color(&WHITE, circle.bounds());
    snapshot.pop();
    snapshot.append_border(&circle, &[1.5; 4], &[ACCENT; 4]);
}

/// A zoomed view of the pixels around the pointer, for pixel-exact edges.
fn draw_magnifier(
    st: &State,
    snapshot: &gtk::Snapshot,
    (gx, gy): (f64, f64),
    (lx, ly): (f32, f32),
    (w, h): (f32, f32),
) {
    let sx = f64::from(st.desktop.width()) / f64::from(st.layout.width);
    let sy = f64::from(st.desktop.height()) / f64::from(st.layout.height);
    let px = ((gx - f64::from(st.layout.x)) * sx).floor() as i64;
    let py = ((gy - f64::from(st.layout.y)) * sy).floor() as i64;

    let texture = {
        let mut cache = st.magnifier.borrow_mut();
        match cache.as_ref() {
            Some((at, texture)) if *at == (px, py) => texture.clone(),
            _ => {
                let texture = clipboard::texture(&sample_pixels(&st.desktop, px, py));
                *cache = Some(((px, py), texture.clone()));
                texture
            }
        }
    };

    let size = MAGNIFIER_PIXELS as f32 * MAGNIFIER_CELL;
    let mut mx = lx + MAGNIFIER_OFFSET;
    if mx + size > w {
        mx = lx - MAGNIFIER_OFFSET - size;
    }
    let mut my = ly + MAGNIFIER_OFFSET;
    if my + size > h {
        my = ly - MAGNIFIER_OFFSET - size;
    }
    let bounds = graphene::Rect::new(mx.max(0.0), my.max(0.0), size, size);
    let frame = gsk::RoundedRect::from_rect(bounds, 8.0);

    snapshot.push_rounded_clip(&frame);
    snapshot.append_scaled_texture(&texture, gsk::ScalingFilter::Nearest, &bounds);
    let centre = (MAGNIFIER_PIXELS / 2) as f32 * MAGNIFIER_CELL;
    let cell = graphene::Rect::new(
        bounds.x() + centre,
        bounds.y() + centre,
        MAGNIFIER_CELL,
        MAGNIFIER_CELL,
    );
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(cell.inset_r(-1.0, -1.0), 0.0),
        &[1.0; 4],
        &[gdk::RGBA::BLACK; 4],
    );
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(cell, 0.0),
        &[1.0; 4],
        &[WHITE; 4],
    );
    snapshot.pop();
    snapshot.append_border(&frame, &[2.0; 4], &[WHITE; 4]);
}

/// The `MAGNIFIER_PIXELS`² pixels centred on (`cx`, `cy`); outside the image is dark grey.
fn sample_pixels(desktop: &RgbaImage, cx: i64, cy: i64) -> RgbaImage {
    let n = MAGNIFIER_PIXELS;
    let half = i64::from(n / 2);
    RgbaImage::from_fn(n, n, |x, y| {
        let (sx, sy) = (cx - half + i64::from(x), cy - half + i64::from(y));
        if (0..i64::from(desktop.width())).contains(&sx)
            && (0..i64::from(desktop.height())).contains(&sy)
        {
            *desktop.get_pixel(sx as u32, sy as u32)
        } else {
            image::Rgba([32, 32, 32, 255])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnifier_samples_around_the_pointer() {
        let mut desktop = RgbaImage::from_pixel(100, 100, image::Rgba([0, 0, 0, 255]));
        desktop.put_pixel(50, 50, image::Rgba([255, 0, 0, 255]));
        let half = MAGNIFIER_PIXELS / 2;

        let sample = sample_pixels(&desktop, 50, 50);
        assert_eq!(sample.dimensions(), (MAGNIFIER_PIXELS, MAGNIFIER_PIXELS));
        assert_eq!(sample.get_pixel(half, half).0, [255, 0, 0, 255]);

        // At the corner, the part outside the image is filled.
        let corner = sample_pixels(&desktop, 0, 0);
        assert_eq!(corner.get_pixel(0, 0).0, [32, 32, 32, 255]);
        assert_eq!(corner.get_pixel(half, half).0, [0, 0, 0, 255]);
    }
}
