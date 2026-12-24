//! Region selection: the frozen screenshot shown full screen on every monitor,
//! with a selection rectangle, resize handles, magnifier, markers and the
//! Capture / Copy bar. As the launcher (`markshot --launcher`) it also has a
//! panel at the bottom to pick a region or a whole screen, the pointer and the
//! delay.
//!
//! One undecorated window per monitor shows that monitor's part of the frozen
//! image. All windows share one [`State`]; selections and markers use global
//! logical coordinates, so they can span monitors. The result is cropped from
//! the frozen image and the markers are burnt in, so the overlay's own UI never
//! appears in it.

mod action_bar;
pub mod countdown;
pub mod launcher_bar;
pub mod region;
mod toolbar;
mod view;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use image::RgbaImage;

use crate::annotate::model::{Annotation, Bounds, Document, Point, Shape, Style, Tool, WIDTHS};
use crate::annotate::render::{self, Background};
use crate::annotate::{self};
use crate::capture::{self, geometry, geometry::Rect, pointer::Cursor};
use crate::i18n::tr;
use crate::output::{clipboard, ocr};
use crate::settings::{
    self, CAPTURE_DELAY, COPY_TO_CLIPBOARD, INCLUDE_POINTER, LAST_REGION, LAUNCHER_MODE,
    MARKER_COLOR, MARKER_WIDTH, OCR_LANGUAGES, REMEMBER_LAST_REGION, SHOW_MAGNIFIER,
};
use action_bar::BarAction;
use launcher_bar::{LaunchMode, LauncherBar, LauncherEvent};
use region::{DragKind, Handle, Hit, RectF, Selection};
use toolbar::{Toolbar, ToolbarEvent};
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
/// How far (logical px) beyond a marker's ink a click still selects it.
const MARKER_SLACK: f64 = 4.0;
/// Size of a Pixelate block (logical px).
const MOSAIC_BLOCK: f64 = 10.0;
/// Border + padding of the text entry, so typed text lines up with the result.
const TEXT_ENTRY_INSET: f64 = 2.0;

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
    /// Recognise the text in the selection and copy it (tesseract).
    Text,
    /// Show the selection in a small window that stays on screen.
    Pin,
}

pub struct Selected {
    pub image: RgbaImage,
    pub action: Action,
    /// Whether the image (or, for [`Action::Text`], its text) was already put
    /// on the clipboard (done while the overlay still had focus, which GNOME
    /// requires).
    pub copied: bool,
    /// What reading the text gave; only for [`Action::Text`].
    pub text: Option<Result<String, String>>,
}

/// A launcher capture with a delay: the area to grab again after the countdown.
pub struct Delayed {
    /// Logical desktop area.
    pub rect: Rect,
    /// Monitor scale to resample to (see [`geometry::output_geometry`]).
    pub scale: Option<f64>,
    pub action: Action,
    pub delay: u32,
    /// Markers drawn before the delay, burnt into the new screenshot.
    pub markers: Document,
}

/// How the overlay ended (cancelling gives `None`).
pub enum Outcome {
    Done(Selected),
    Delayed(Delayed),
    /// The launcher's Window mode, where windows can't be found: let the
    /// desktop's own screenshot tool pick one.
    PickWindow,
}

/// How to open the overlay.
pub struct Options {
    /// What Enter and a double-click do: Copy for Quick Copy
    /// (`--copy-region`), Text for `--extract-text`, else Capture.
    pub default: Action,
    /// Show the launcher panel.
    pub launcher: bool,
    /// The pointer image for "Include pointer". The launcher always passes it
    /// (the option can be switched on in the panel).
    pub cursor: Option<Cursor>,
    /// Window frames (global logical, topmost first) for the launcher's
    /// Window mode; `None` when this session can't tell.
    pub windows: Option<Vec<Rect>>,
}

thread_local! {
    /// The open overlay, so a second launcher shortcut press can close it.
    static ACTIVE: RefCell<Weak<RefCell<State>>> = const { RefCell::new(Weak::new()) };
}

/// Close the open overlay, if any. Returns whether one was open.
pub fn close_active() -> bool {
    let active = ACTIVE.with_borrow(Weak::upgrade);
    match active {
        Some(shared) => {
            finish(&shared, None);
            true
        }
        None => false,
    }
}

struct Screen {
    area: RectF,
    scale: f64,
    window: gtk::Window,
    overlay: gtk::Overlay,
    view: RegionView,
    bar: gtk::Box,
    size_label: gtk::Label,
    hint: gtk::Label,
}

/// Launcher state (`markshot --launcher`).
struct Launcher {
    bar: LauncherBar,
    mode: LaunchMode,
    delay: u32,
    /// The screen whose overlay holds the panel: where the pointer first
    /// appeared (the first screen until then).
    screen: Cell<Option<usize>>,
    /// The region selection, kept while in Screen or Window mode.
    region: Option<RectF>,
    /// A screen or window was clicked (until then Screen mode follows the
    /// pointer's first position, Window mode the window under the pointer).
    picked: bool,
    /// Window frames for Window mode (clipped to the desktop, topmost
    /// first); `None` when this session can't tell.
    windows: Option<Vec<RectF>>,
}

/// A marker being dragged with the Select tool.
struct MarkerDrag {
    index: usize,
    /// The marker as it was, to record the move as one undoable change.
    before: Annotation,
    from: Point,
}

/// Text being typed for a Text marker.
struct TextEdit {
    entry: gtk::Text,
    at: Point,
    style: Style,
}

struct State {
    app: adw::Application,
    settings: gio::Settings,
    /// The frozen desktop as grabbed.
    plain: Arc<RgbaImage>,
    /// What is shown and cropped: `plain`, with the pointer drawn in when
    /// "Include pointer" is on and its position is known.
    desktop: Arc<RgbaImage>,
    texture: gdk::Texture,
    /// The logical desktop area the frozen image covers.
    layout: Rect,
    selection: Selection,
    /// Last pointer position (global logical coordinates).
    pointer: Option<(f64, f64)>,
    show_magnifier: bool,
    /// What Enter and a double-click do.
    default: Action,
    /// The pointer image for "Include pointer".
    cursor: Option<Cursor>,
    include_pointer: bool,
    /// The first pointer position seen: where the pointer was when the screen
    /// was frozen (it can't have moved before our windows appeared).
    frozen_pointer: Option<(f64, f64)>,
    screens: Vec<Screen>,
    /// Taken when the overlay finishes; `None` means it's closed.
    sender: Option<async_channel::Sender<Option<Outcome>>>,
    /// An accepted selection is being cropped; ignore further input.
    busy: bool,
    magnifier: RefCell<Option<((i64, i64), gdk::Texture)>>,
    /// The desktop's Pixelate mosaic and where it is drawn, made on first use.
    mosaic: RefCell<Option<(gdk::Texture, graphene::Rect)>>,

    tool: Tool,
    style: Style,
    doc: Document,
    /// The marker being drawn right now.
    draft: Option<Annotation>,
    /// The marker selected with the Select tool (index into `doc`).
    marker: Option<usize>,
    moving: Option<MarkerDrag>,
    text: Option<TextEdit>,
    toolbar: Toolbar,
    /// The screen whose overlay currently holds the toolbar.
    toolbar_screen: Cell<Option<usize>>,
    launcher: Option<Launcher>,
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

    fn layout_bounds(&self) -> graphene::Rect {
        graphene::Rect::new(
            self.layout.x as f32,
            self.layout.y as f32,
            self.layout.width as f32,
            self.layout.height as f32,
        )
    }

    /// What Pixelate markers draw from. The mosaic is only made once
    /// a Pixelate marker exists (it takes a moment on large desktops).
    fn background(&self) -> Background {
        let pixelates = self
            .doc
            .items()
            .iter()
            .chain(self.draft.as_ref())
            .any(|a| matches!(a.shape, Shape::Pixelate(..)));
        if pixelates && self.mosaic.borrow().is_none() {
            self.mosaic
                .replace(Some(desktop_mosaic(&self.desktop, self.layout)));
        }
        Background {
            mosaic: self.mosaic.borrow().clone(),
        }
    }

    /// Whether a drag (selecting, drawing or moving a marker) is in progress.
    fn dragging(&self) -> bool {
        self.selection.drag_kind().is_some() || self.draft.is_some() || self.moving.is_some()
    }

    /// Measures a Text marker's text (for selecting it).
    fn text_measure(&self) -> impl Fn(&str, &Style) -> (f64, f64) + use<> {
        let pango = self.screens.first().map(|s| s.view.pango_context());
        move |text: &str, style: &Style| {
            let Some(pango) = &pango else {
                return (0.0, 0.0);
            };
            let layout = render::text_layout(pango, text, style.text_size(), true);
            let (_, logical) = layout.pixel_extents();
            (
                f64::from(logical.x() + logical.width()),
                f64::from(logical.y() + logical.height()),
            )
        }
    }

    /// The marker the Select tool would pick at (`x`, `y`): only inside the
    /// selection, topmost first.
    fn marker_at(&self, x: f64, y: f64) -> Option<usize> {
        if self.tool != Tool::Select || !self.selection.rect().is_some_and(|r| r.contains(x, y)) {
            return None;
        }
        self.doc
            .hit(Point::new(x, y), MARKER_SLACK, &self.text_measure())
    }

    /// The style the toolbar shows: the selected marker's, else the one new
    /// markers get.
    fn shown_style(&self) -> Style {
        self.marker
            .and_then(|i| self.doc.items().get(i))
            .map_or(self.style, |a| a.style)
    }

    /// Region, unless the launcher is in Screen or Window mode.
    fn mode(&self) -> LaunchMode {
        self.launcher
            .as_ref()
            .map_or(LaunchMode::Region, |l| l.mode)
    }

    /// Whether a click picks a whole screen or window (no dragging).
    fn picks(&self) -> bool {
        self.mode() != LaunchMode::Region
    }

    /// Launcher delay; 0 outside the launcher (delays happen before the grab).
    fn delay(&self) -> u32 {
        self.launcher.as_ref().map_or(0, |l| l.delay)
    }

    /// Whether marker tools can be used now.
    fn drawing_possible(&self) -> bool {
        self.selection.rect().is_some()
    }

    /// Whether a click inside the selection draws (rather than moving it).
    fn drawing(&self) -> bool {
        self.tool.draws() && self.drawing_possible()
    }

    /// The screen containing (`x`, `y`).
    fn screen_at(&self, x: f64, y: f64) -> Option<usize> {
        self.screens.iter().position(|s| s.area.contains(x, y))
    }

    fn magnifier_visible(&self) -> bool {
        self.show_magnifier
            && self.mode() == LaunchMode::Region
            && self.draft.is_none()
            && match self.selection.drag_kind() {
                None => self.selection.rect().is_none(),
                Some(kind) => kind != DragKind::Move,
            }
    }

    /// Cursor for the pointer at (`x`, `y`) when nothing is being dragged.
    fn cursor_at(&self, x: f64, y: f64) -> &'static str {
        let mut hit = self.selection.hit(x, y, HIT_RADIUS);
        if self.picks() && matches!(hit, Hit::Handle(_)) {
            // A whole screen or window isn't resized.
            let inside = self.selection.rect().is_some_and(|r| r.contains(x, y));
            hit = if inside { Hit::Inside } else { Hit::Outside };
        }
        if !matches!(hit, Hit::Handle(_)) && self.marker_at(x, y).is_some() {
            return "move";
        }
        match (self.drawing(), hit) {
            (true, Hit::Handle(handle)) => handle.cursor(),
            (true, Hit::Outside) => "default",
            (true, Hit::Inside) if self.tool == Tool::Text => "text",
            (true, Hit::Inside) => "crosshair",
            (false, _) if self.picks() => "pointer",
            (false, hit) => hit.cursor(),
        }
    }
}

/// Show the overlay over `desktop` (a screenshot of the whole desktop) and
/// wait for the user. `None` means cancelled.
pub async fn select_region(
    app: &adw::Application,
    settings: &gio::Settings,
    desktop: RgbaImage,
    options: Options,
) -> Option<Outcome> {
    let Options {
        default,
        launcher,
        cursor,
        windows,
    } = options;
    let display = gdk::Display::default()?;
    let monitors: Vec<gdk::Monitor> = display
        .monitors()
        .iter::<gdk::Monitor>()
        .filter_map(Result::ok)
        .collect();
    let rects: Vec<Rect> = monitors.iter().map(capture::logical_rect).collect();
    let layout = geometry::bounding_box(&rects)?;

    let (sender, receiver) = async_channel::bounded(1);
    let shared: Shared = Rc::new_cyclic(|weak: &Weak<RefCell<State>>| {
        let toolbar = {
            let weak = weak.clone();
            Toolbar::new(move |event| {
                if let Some(shared) = weak.upgrade() {
                    on_toolbar(&shared, event);
                }
            })
        };
        let launcher = launcher.then(|| {
            let weak = weak.clone();
            let delay = settings::capture_delay(settings);
            let windows: Option<Vec<RectF>> = windows.map(|windows| {
                windows
                    .iter()
                    .map(|w| w.intersect(&layout))
                    .filter(|w| !w.is_empty())
                    .map(RectF::from)
                    .collect()
            });
            let mut mode = LaunchMode::from_id(settings.string(LAUNCHER_MODE).as_str());
            if mode == LaunchMode::Window && windows.is_none() {
                // Window mode would hand over to the desktop's picker straight away.
                mode = LaunchMode::Region;
            }
            Launcher {
                bar: LauncherBar::new(delay, windows.is_some(), move |event| {
                    if let Some(shared) = weak.upgrade() {
                        on_launcher(&shared, event);
                    }
                }),
                mode,
                delay,
                screen: Cell::new(None),
                region: None,
                picked: false,
                windows,
            }
        });
        let desktop = Arc::new(desktop);
        RefCell::new(State {
            app: app.clone(),
            settings: settings.clone(),
            texture: clipboard::texture(&desktop),
            plain: Arc::clone(&desktop),
            desktop,
            layout,
            selection: Selection::new(RectF::from(layout)),
            pointer: None,
            show_magnifier: settings.boolean(SHOW_MAGNIFIER),
            default,
            include_pointer: cursor.is_some() && settings.boolean(INCLUDE_POINTER),
            cursor,
            frozen_pointer: None,
            screens: Vec::new(),
            sender: Some(sender),
            busy: false,
            magnifier: RefCell::new(None),
            mosaic: RefCell::new(None),
            tool: Tool::Select,
            style: saved_style(settings),
            doc: Document::default(),
            draft: None,
            marker: None,
            moving: None,
            text: None,
            toolbar,
            toolbar_screen: Cell::new(None),
            launcher,
        })
    });
    ACTIVE.set(Rc::downgrade(&shared));

    let screens: Vec<Screen> = monitors
        .iter()
        .enumerate()
        .map(|(i, monitor)| build_screen(&shared, i, monitor))
        .collect();
    let windows: Vec<gtk::Window> = screens.iter().map(|s| s.window.clone()).collect();
    shared.borrow_mut().screens = screens;

    let mode = shared.borrow().mode();
    match mode {
        // Until the pointer shows which screen it is on.
        LaunchMode::Screen => select_screen(&mut shared.borrow_mut(), 0),
        // Nothing until the pointer is over a window.
        LaunchMode::Window => {}
        LaunchMode::Region => restore_last_region(&shared),
    }
    refresh(&shared);
    for window in windows {
        window.present();
        // Or a pinned screenshot would cover the overlay.
        capture::windows::keep_above(&window);
    }

    receiver.recv().await.ok().flatten()
}

/// The marker colour and width last used.
fn saved_style(settings: &gio::Settings) -> Style {
    let default = Style::default();
    let color = gdk::RGBA::parse(settings.string(MARKER_COLOR).as_str()).unwrap_or(default.color);
    let wanted = settings.double(MARKER_WIDTH);
    let width = WIDTHS
        .into_iter()
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(default.width);
    Style { color, width }
}

fn build_screen(shared: &Shared, index: usize, monitor: &gdk::Monitor) -> Screen {
    let weak = Rc::downgrade(shared);
    let area = RectF::from(capture::logical_rect(monitor));
    let (default, launcher) = {
        let st = shared.borrow();
        (st.default, st.launcher.is_some())
    };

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
        .label(if default == Action::Copy {
            tr("Select an area to copy  ·  Enter to copy  ·  Esc to cancel")
        } else if default == Action::Text {
            tr("Select an area with text  ·  Enter to copy the text  ·  Esc to cancel")
        } else if launcher {
            tr("Drag to select an area  ·  Enter to capture  ·  Ctrl+C to copy  ·  Esc to close")
        } else {
            tr("Drag to select an area, then mark it up  ·  Enter to capture  ·  Ctrl+C to copy  ·  Esc to cancel")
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
        action_bar::build(default, ocr::available(), move |action| {
            let Some(shared) = weak.upgrade() else { return };
            match action {
                BarAction::Accept(action) => accept(&shared, action),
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

    add_pointer_controllers(&weak, &view, index, area);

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
        overlay,
        view,
        bar,
        size_label,
        hint,
    }
}

/// Drag, click and motion handling on one screen's view.
fn add_pointer_controllers(
    weak: &Weak<RefCell<State>>,
    view: &RegionView,
    index: usize,
    area: RectF,
) {
    let global = move |x: f64, y: f64| (x + area.x, y + area.y);

    // Drags keep reporting coordinates relative to the window they started
    // in, even past its edges, so selections can continue onto other monitors.
    let drag = gtk::GestureDrag::new();
    {
        let weak = weak.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let Some(shared) = weak.upgrade() else { return };
            commit_text(&shared);
            let (gx, gy) = global(x, y);
            let text_at = {
                let mut st = shared.borrow_mut();
                if st.busy {
                    return;
                }
                note_pointer(&mut st, gx, gy);
                let mut hit = st.selection.hit(gx, gy, HIT_RADIUS);
                if st.picks() && matches!(hit, Hit::Handle(_)) {
                    hit = Hit::Inside; // a whole screen or window isn't resized
                }
                st.marker = None;
                let marker = (hit == Hit::Inside).then(|| st.marker_at(gx, gy)).flatten();
                if let Some(index) = marker {
                    // Select tool on a marker: select it and drag it along.
                    st.marker = Some(index);
                    st.moving = Some(MarkerDrag {
                        index,
                        before: st.doc.items()[index].clone(),
                        from: Point::new(gx, gy),
                    });
                    None
                } else if st.picks() && !(st.drawing() && hit == Hit::Inside) {
                    // Screen and Window mode: a click picks a screen or window.
                    let picked = pick_at(&mut st, gx, gy);
                    if let Some(launcher) = st.launcher.as_mut() {
                        launcher.picked = picked;
                    }
                    None
                } else if st.drawing() && hit == Hit::Outside {
                    // Markers only go inside the selection.
                    None
                } else if st.drawing() && hit == Hit::Inside {
                    let at = Point::new(gx, gy);
                    if st.tool == Tool::Text {
                        Some(at)
                    } else {
                        let next = st.doc.next_number();
                        st.draft = Annotation::begin(st.tool, at, st.style, next);
                        None
                    }
                } else {
                    st.selection.begin(gx, gy, HIT_RADIUS);
                    None
                }
            };
            if let Some(at) = text_at {
                begin_text(&shared, index, at);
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
                note_pointer(&mut st, gx, gy);
                if let Some(drag) = &st.moving {
                    let mut moved = drag.before.clone();
                    moved.translate(gx - drag.from.x, gy - drag.from.y);
                    let index = drag.index;
                    st.doc.preview(index, moved);
                } else if let Some(draft) = st.draft.as_mut() {
                    draft.extend(Point::new(gx, gy));
                } else {
                    st.selection.update(gx, gy);
                }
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
                if let Some(drag) = st.moving.take() {
                    // Record the whole move as one change.
                    let moved = st.doc.items()[drag.index].clone();
                    st.doc.preview(drag.index, drag.before);
                    st.doc.change(drag.index, moved);
                } else {
                    match st.draft.take() {
                        Some(draft) if draft.is_meaningful() => st.doc.push(draft),
                        Some(_) => {}
                        None => st.selection.end(),
                    }
                }
                st.pointer.map(|(x, y)| st.cursor_at(x, y))
            };
            if let (Some(cursor), Some(widget)) = (cursor, gesture.widget()) {
                widget.set_cursor_from_name(Some(cursor));
            }
            refresh(&shared);
        });
    }
    view.add_controller(drag);

    // Double-click inside the selection accepts it (with the Select tool);
    // right-click leaves a marker tool, else clears the selection or cancels.
    let click = gtk::GestureClick::builder().button(0).build();
    {
        let weak = weak.clone();
        click.connect_pressed(move |gesture, n_press, x, y| {
            let Some(shared) = weak.upgrade() else { return };
            let (gx, gy) = global(x, y);
            let (inside, has_selection, tool, default, picks) = {
                let st = shared.borrow();
                (
                    st.selection.rect().is_some_and(|r| r.contains(gx, gy)),
                    st.selection.rect().is_some(),
                    st.tool,
                    st.default,
                    st.picks(),
                )
            };
            match gesture.current_button() {
                gdk::BUTTON_PRIMARY if n_press == 2 && inside && tool == Tool::Select => {
                    accept(&shared, default);
                }
                gdk::BUTTON_SECONDARY if tool.draws() => set_tool(&shared, Tool::Select),
                gdk::BUTTON_SECONDARY if has_selection && picks => finish(&shared, None),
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
    let on_pointer = {
        let weak = weak.clone();
        move |controller: &gtk::EventControllerMotion, x: f64, y: f64| {
            let Some(shared) = weak.upgrade() else { return };
            let (cursor, moved) = {
                let mut st = shared.borrow_mut();
                let (gx, gy) = global(x, y);
                let before = st.selection.rect();
                note_pointer(&mut st, gx, gy);
                // Keep the cursor of the drag in progress.
                (
                    (!st.dragging()).then(|| st.cursor_at(gx, gy)),
                    st.selection.rect() != before,
                )
            };
            if let (Some(cursor), Some(widget)) = (cursor, controller.widget()) {
                widget.set_cursor_from_name(Some(cursor));
            }
            if moved {
                // Window mode: the window under the pointer is selected.
                refresh(&shared);
            }
            // The magnifier follows the pointer (and the cursor may just have
            // been drawn into the frozen screen).
            for screen in &shared.borrow().screens {
                screen.view.queue_draw();
            }
        }
    };
    // The window appearing under the pointer gives an enter event: that is
    // where the pointer was when the screen was frozen.
    motion.connect_enter(on_pointer.clone());
    motion.connect_motion(on_pointer);
    view.add_controller(motion);
}

/// Record the pointer position. The first one is where the pointer was when
/// the screen was frozen: it places the "Include pointer" cursor, the launcher
/// panel and, in Screen mode, the selected screen. Until a click, Window mode
/// selects the window under the pointer.
fn note_pointer(st: &mut State, x: f64, y: f64) {
    st.pointer = Some((x, y));
    let first = st.frozen_pointer.is_none();
    if first {
        st.frozen_pointer = Some((x, y));
        update_desktop(st);
        if let Some(launcher) = &st.launcher {
            launcher.screen.set(st.screen_at(x, y).or(Some(0)));
        }
    }
    let follow = st.launcher.as_ref().is_some_and(|l| {
        !l.picked
            && match l.mode {
                LaunchMode::Screen => first,
                LaunchMode::Window => st.draft.is_none(),
                LaunchMode::Region => false,
            }
    });
    if follow {
        pick_at(st, x, y);
    }
}

/// Screen or Window mode: select the screen or the topmost window at
/// (`x`, `y`). Returns whether there was one.
fn pick_at(st: &mut State, x: f64, y: f64) -> bool {
    match st.mode() {
        LaunchMode::Screen => match st.screen_at(x, y) {
            Some(i) => {
                select_screen(st, i);
                true
            }
            None => false,
        },
        LaunchMode::Window => {
            let window = st
                .launcher
                .as_ref()
                .and_then(|l| l.windows.as_ref())
                .and_then(|windows| windows.iter().find(|w| w.contains(x, y)).copied());
            st.selection.set(window);
            window.is_some()
        }
        LaunchMode::Region => false,
    }
}

/// Rebuild the shown desktop: the frozen one, with the pointer if wanted.
fn update_desktop(st: &mut State) {
    let desktop = match (&st.cursor, st.frozen_pointer) {
        (Some(cursor), Some(at)) if st.include_pointer => {
            let mut desktop = (*st.plain).clone();
            capture::pointer::composite(&mut desktop, st.layout, at, cursor);
            Arc::new(desktop)
        }
        _ => Arc::clone(&st.plain),
    };
    if !Arc::ptr_eq(&desktop, &st.desktop) {
        st.texture = clipboard::texture(&desktop);
        st.desktop = desktop;
        st.magnifier.replace(None);
        st.mosaic.replace(None);
    }
}

/// Select screen `index` whole (Screen mode).
fn select_screen(st: &mut State, index: usize) {
    if let Some(area) = st.screens.get(index).map(|s| s.area) {
        st.selection.set(Some(area));
    }
}

fn on_toolbar(shared: &Shared, event: ToolbarEvent) {
    match event {
        ToolbarEvent::Tool(tool) => set_tool(shared, tool),
        ToolbarEvent::Color(color) => {
            commit_text(shared);
            if restyle(shared, |style| style.color = color) {
                return;
            }
            let mut st = shared.borrow_mut();
            st.style.color = color;
            let _ = st.settings.set_string(MARKER_COLOR, &color.to_str());
            // Picking a colour means you want to draw.
            if !st.tool.draws() {
                st.tool = Tool::Pen;
            }
            drop(st);
            refresh(shared);
        }
        ToolbarEvent::Width(width) => {
            commit_text(shared);
            if restyle(shared, |style| style.width = width) {
                return;
            }
            let mut st = shared.borrow_mut();
            st.style.width = width;
            let _ = st.settings.set_double(MARKER_WIDTH, width);
            drop(st);
            refresh(shared);
        }
        ToolbarEvent::Undo => history(shared, Document::undo),
        ToolbarEvent::Redo => history(shared, Document::redo),
    }
}

fn on_launcher(shared: &Shared, event: LauncherEvent) {
    match event {
        LauncherEvent::Mode(mode) => set_mode(shared, mode),
        LauncherEvent::Pointer(on) => {
            let mut st = shared.borrow_mut();
            st.include_pointer = on && st.cursor.is_some();
            let _ = st.settings.set_boolean(INCLUDE_POINTER, on);
            update_desktop(&mut st);
            drop(st);
            refresh(shared);
        }
        LauncherEvent::Delay(delay) => {
            commit_text(shared);
            let mut st = shared.borrow_mut();
            if let Some(launcher) = st.launcher.as_mut() {
                launcher.delay = delay;
            }
            let _ = st.settings.set_int(CAPTURE_DELAY, delay as i32);
            if delay > 0 {
                st.tool = Tool::Select;
            }
            drop(st);
            refresh(shared);
        }
        LauncherEvent::Accept(action) => accept(shared, action),
        LauncherEvent::Close => finish(shared, None),
    }
}

/// Switch the launcher between a region, a whole screen and a window. The
/// region is kept, so switching back restores it.
fn set_mode(shared: &Shared, mode: LaunchMode) {
    commit_text(shared);
    {
        let mut st = shared.borrow_mut();
        let Some(launcher) = st.launcher.as_ref() else {
            return;
        };
        if launcher.mode == mode || st.dragging() {
            drop(st);
            refresh(shared);
            return;
        }
        if mode == LaunchMode::Window && launcher.windows.is_none() {
            // MarkShot can't see windows here: the desktop's tool picks one.
            drop(st);
            finish(shared, Some(Outcome::PickWindow));
            return;
        }
        let saved = launcher.region;
        let leaving_region = launcher.mode == LaunchMode::Region;
        let current = st.selection.rect();
        let pointer = st.pointer;
        if let Some(launcher) = st.launcher.as_mut() {
            if leaving_region {
                launcher.region = current;
            }
            launcher.mode = mode;
            // Without a pointer position yet, Screen mode follows it once
            // known; Window mode follows the pointer until a click.
            launcher.picked = mode == LaunchMode::Screen && pointer.is_some();
        }
        match mode {
            LaunchMode::Screen => {
                let index = pointer.and_then(|(x, y)| st.screen_at(x, y)).unwrap_or(0);
                select_screen(&mut st, index);
            }
            LaunchMode::Window => match pointer {
                Some((x, y)) => {
                    pick_at(&mut st, x, y);
                }
                None => st.selection.set(None),
            },
            LaunchMode::Region => st.selection.set(saved),
        }
        let _ = st.settings.set_string(LAUNCHER_MODE, mode.id());
    }
    refresh(shared);
}

/// Change the selected marker's style, if a marker is selected.
fn restyle(shared: &Shared, change: impl FnOnce(&mut Style)) -> bool {
    let mut st = shared.borrow_mut();
    let Some(index) = st.marker else {
        return false;
    };
    let Some(mut item) = st.doc.items().get(index).cloned() else {
        return false;
    };
    change(&mut item.style);
    st.doc.change(index, item);
    drop(st);
    refresh(shared);
    true
}

/// Delete the selected marker.
fn delete_marker(shared: &Shared) -> bool {
    let mut st = shared.borrow_mut();
    let Some(index) = st.marker.take() else {
        return false;
    };
    st.doc.remove(index);
    drop(st);
    refresh(shared);
    true
}

fn set_tool(shared: &Shared, tool: Tool) {
    commit_text(shared);
    {
        let mut st = shared.borrow_mut();
        st.tool = tool;
        st.marker = None;
    }
    refresh(shared);
}

fn history(shared: &Shared, step: fn(&mut Document) -> bool) {
    commit_text(shared);
    let mut st = shared.borrow_mut();
    if st.moving.is_some() {
        return;
    }
    if step(&mut st.doc) {
        st.marker = None;
        drop(st);
        refresh(shared);
    }
}

/// Start typing a Text marker at `at` on screen `index`.
fn begin_text(shared: &Shared, index: usize, at: Point) {
    let weak = Rc::downgrade(shared);
    let (overlay, area, style) = {
        let st = shared.borrow();
        let Some(screen) = st.screens.get(index) else {
            return;
        };
        (screen.overlay.clone(), screen.area, st.style)
    };

    let entry = gtk::Text::builder()
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .width_chars(1)
        .css_classes(["markshot-text-entry"])
        .build();
    entry.set_attributes(Some(&text_attributes(&style)));
    set_position(
        entry.upcast_ref(),
        &area,
        at.x - TEXT_ENTRY_INSET,
        at.y - TEXT_ENTRY_INSET,
    );
    entry.connect_changed(|entry| {
        entry.set_width_chars(entry.text().chars().count() as i32 + 1);
    });
    entry.connect_activate(move |_| {
        // Not from inside the entry's own signal: committing removes it.
        if let Some(shared) = weak.upgrade() {
            glib::idle_add_local_once(move || commit_text(&shared));
        }
    });
    overlay.add_overlay(&entry);
    entry.grab_focus();
    shared.borrow_mut().text = Some(TextEdit { entry, at, style });
}

/// Font and colour of a Text marker, so the entry looks like the result.
fn text_attributes(style: &Style) -> pango::AttrList {
    let attrs = pango::AttrList::new();
    let mut font = pango::FontDescription::new();
    font.set_family("Sans");
    font.set_weight(pango::Weight::Bold);
    font.set_absolute_size(style.text_size() * f64::from(pango::SCALE));
    attrs.insert(pango::AttrFontDesc::new(&font));
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
    attrs.insert(pango::AttrColor::new_foreground(
        channel(style.color.red()),
        channel(style.color.green()),
        channel(style.color.blue()),
    ));
    attrs
}

/// Turn the text being typed (if any) into a marker.
fn commit_text(shared: &Shared) {
    let Some(edit) = shared.borrow_mut().text.take() else {
        return;
    };
    let text = edit.entry.text().to_string();
    if let Some(overlay) = edit.entry.parent().and_downcast::<gtk::Overlay>() {
        overlay.remove_overlay(&edit.entry);
    }
    let marker = Annotation {
        shape: Shape::Text { at: edit.at, text },
        style: edit.style,
    };
    if marker.is_meaningful() {
        shared.borrow_mut().doc.push(marker);
    }
    refresh(shared);
}

fn handle_key(
    shared: &Shared,
    index: usize,
    keyval: gdk::Key,
    modifiers: gdk::ModifierType,
) -> glib::Propagation {
    if shared.borrow().busy {
        // Reading text can take a moment: let Esc give up.
        if keyval == gdk::Key::Escape {
            finish(shared, None);
        }
        return glib::Propagation::Stop;
    }
    // Keys the text entry didn't use end typing (Esc) or pass through.
    if shared.borrow().text.is_some() {
        if keyval == gdk::Key::Escape {
            commit_text(shared);
            return glib::Propagation::Stop;
        }
        return glib::Propagation::Proceed;
    }

    let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
    let alt = modifiers.contains(gdk::ModifierType::ALT_MASK);
    let step = if ctrl { 10.0 } else { 1.0 };

    // Launcher options: Alt+R / Alt+S / Alt+W pick the mode, Alt+P the pointer.
    // (Plain letters choose marker tools.)
    if alt && !ctrl && shared.borrow().launcher.is_some() {
        let event = match keyval.to_lower() {
            gdk::Key::r => Some(LauncherEvent::Mode(LaunchMode::Region)),
            gdk::Key::s => Some(LauncherEvent::Mode(LaunchMode::Screen)),
            gdk::Key::w => Some(LauncherEvent::Mode(LaunchMode::Window)),
            gdk::Key::p => Some(LauncherEvent::Pointer(!shared.borrow().include_pointer)),
            _ => None,
        };
        if let Some(event) = event {
            on_launcher(shared, event);
            return glib::Propagation::Stop;
        }
    }

    let arrow = match keyval {
        gdk::Key::Left | gdk::Key::KP_Left => Some((-step, 0.0)),
        gdk::Key::Right | gdk::Key::KP_Right => Some((step, 0.0)),
        gdk::Key::Up | gdk::Key::KP_Up => Some((0.0, -step)),
        gdk::Key::Down | gdk::Key::KP_Down => Some((0.0, step)),
        _ => None,
    };
    if let Some((dx, dy)) = arrow
        && shared.borrow().mode() == LaunchMode::Region
    {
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
        gdk::Key::Escape if shared.borrow().marker.is_some() => {
            shared.borrow_mut().marker = None;
            refresh(shared);
        }
        gdk::Key::Delete | gdk::Key::KP_Delete | gdk::Key::BackSpace
            if !shared.borrow().dragging() && delete_marker(shared) => {}
        gdk::Key::Escape => finish(shared, None),
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => {
            let default = shared.borrow().default;
            accept(shared, default);
        }
        gdk::Key::c if ctrl => accept(shared, Action::Copy),
        gdk::Key::t if ctrl && ocr::available() => accept(shared, Action::Text),
        gdk::Key::p if ctrl => accept(shared, Action::Pin),
        gdk::Key::z if ctrl && shift => history(shared, Document::redo),
        gdk::Key::z if ctrl => history(shared, Document::undo),
        gdk::Key::y if ctrl => history(shared, Document::redo),
        gdk::Key::a if ctrl && shared.borrow().mode() == LaunchMode::Region => {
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
        key if !ctrl && !alt => {
            // Tool shortcuts, once there is something to draw on.
            let tool = key.to_unicode().and_then(Tool::from_key);
            match tool {
                Some(tool) if shared.borrow().drawing_possible() => {
                    set_tool(shared, tool);
                }
                _ => return glib::Propagation::Proceed,
            }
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

/// Update the bars, size label and hint, and redraw every screen.
fn refresh(shared: &Shared) {
    let st = shared.borrow();
    let selection = st.selection.rect();
    let dragging = st.dragging();
    let areas = st.areas();

    let bar_screen = selection
        .filter(|_| !dragging)
        .and_then(|r| region::pick_monitor(&areas, r.x + r.width / 2.0, r.bottom() - 1.0, &r));
    let label_screen = selection.and_then(|r| region::pick_monitor(&areas, r.x, r.y, &r));
    let size_text = selection.map(|r| {
        let (w, h) = st.output_size(&r);
        format!("{w} × {h}")
    });

    st.toolbar.sync(
        st.tool,
        &st.shown_style(),
        st.doc.can_undo(),
        st.doc.can_redo(),
    );
    let toolbar: gtk::Widget = st.toolbar.root.clone().upcast();

    // The launcher panel: bottom centre of its screen, out of the way while
    // a selection is dragged.
    let panel = st.launcher.as_ref().map(|launcher| {
        launcher
            .bar
            .sync(launcher.mode, st.include_pointer, launcher.delay);
        let root: gtk::Widget = launcher.bar.root.clone().upcast();
        let index = launcher.screen.get().unwrap_or(0);
        if let Some(screen) = st.screens.get(index)
            && root.parent().as_ref() != Some(screen.overlay.upcast_ref())
        {
            if let Some(old) = root.parent().and_downcast::<gtk::Overlay>() {
                old.remove_overlay(&root);
            }
            screen.overlay.add_overlay(&root);
        }
        root.set_visible(st.selection.drag_kind().is_none());
        (index, root)
    });
    // Where the panel is on `screen`, for keeping the toolbar off it.
    let panel_rect = |i: usize, area: &RectF| -> RectF {
        match &panel {
            Some((index, root)) if *index == i => {
                let (width, height) = natural_size(root);
                RectF::new(
                    area.x + (area.width - width) / 2.0,
                    area.bottom() - f64::from(launcher_bar::PANEL_MARGIN) - height,
                    width,
                    height,
                )
            }
            // Nothing in the way.
            _ => RectF::new(area.x - 1e6, area.y - 1e6, 0.0, 0.0),
        }
    };

    for (i, screen) in st.screens.iter().enumerate() {
        screen.view.queue_draw();
        screen
            .hint
            .set_visible(selection.is_none() && !dragging && st.mode() == LaunchMode::Region);

        match selection {
            Some(r) if bar_screen == Some(i) => {
                // The launcher panel replaces the bar.
                let bar = if panel.is_some() {
                    screen.bar.set_visible(false);
                    panel_rect(i, &screen.area)
                } else {
                    screen.bar.set_visible(true);
                    let (width, height) = natural_size(screen.bar.upcast_ref());
                    let (x, y) = region::place_bar(&r, width, height, &screen.area, BAR_MARGIN);
                    set_position(screen.bar.upcast_ref(), &screen.area, x, y);
                    RectF::new(x, y, width, height)
                };

                // The marker toolbar lives on the same screen as the bar.
                if st.toolbar_screen.get() != Some(i) {
                    if let Some(old) = toolbar.parent().and_downcast::<gtk::Overlay>() {
                        old.remove_overlay(&toolbar);
                    }
                    screen.overlay.add_overlay(&toolbar);
                    st.toolbar_screen.set(Some(i));
                }
                toolbar.set_visible(true);
                let (width, height) = natural_size(&toolbar);
                let (x, y) =
                    region::place_toolbar(&r, width, height, &screen.area, BAR_MARGIN, &bar);
                set_position(&toolbar, &screen.area, x, y);
            }
            _ => screen.bar.set_visible(false),
        }

        match (selection, &size_text) {
            (Some(r), Some(text)) if label_screen == Some(i) && !st.picks() => {
                screen.size_label.set_text(text);
                screen.size_label.set_visible(true);
                let (width, height) = natural_size(screen.size_label.upcast_ref());
                let (x, y) = region::place_label(&r, width, height, &screen.area, LABEL_GAP);
                set_position(screen.size_label.upcast_ref(), &screen.area, x, y);
            }
            _ => screen.size_label.set_visible(false),
        }
    }
    if bar_screen.is_none() {
        toolbar.set_visible(false);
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

/// Crop the selection, burn in the markers, copy it if wanted (while we still
/// have focus), close.
fn accept(shared: &Shared, action: Action) {
    commit_text(shared);
    let job = {
        let mut st = shared.borrow_mut();
        if st.busy || st.sender.is_none() {
            return;
        }
        let Some(r) = st.selection.rect() else { return };
        st.busy = true;
        st.draft = None;

        let rect = r.to_rect();
        if st.mode() == LaunchMode::Region
            && st.settings.boolean(REMEMBER_LAST_REGION)
            && let Err(err) = st.settings.set_value(
                LAST_REGION,
                &(rect.x, rect.y, rect.width, rect.height).to_variant(),
            )
        {
            eprintln!("markshot: could not remember the region: {err}");
        }
        // Text and Pin use what is on screen now; the delay is for captures.
        let delay = match action {
            Action::Capture | Action::Copy => st.delay(),
            Action::Text | Action::Pin => 0,
        };
        if delay > 0 {
            // Grab again after the countdown and burn the markers into that.
            let delayed = Delayed {
                rect,
                scale: st.native_scale(&r),
                action,
                delay,
                markers: st.doc.clone(),
            };
            drop(st);
            finish(shared, Some(Outcome::Delayed(delayed)));
            return;
        }
        let copy = action == Action::Copy
            || (action == Action::Capture && st.settings.boolean(COPY_TO_CLIPBOARD));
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
        let image = burn_in_markers(&shared.borrow(), rect, image);
        // Read the text before closing: a window opened afterwards may not get
        // focus from GNOME, and without focus the text can't be copied.
        let text = if action == Action::Text {
            show_reading(&shared);
            let languages = shared.borrow().settings.string(OCR_LANGUAGES);
            let text = ocr::recognise(image.clone(), &languages).await;
            if shared.borrow().sender.is_none() {
                return; // cancelled meanwhile
            }
            Some(text)
        } else {
            None
        };
        let focused = shared.borrow().screens.iter().any(|s| s.window.is_active());
        let copied = match &text {
            Some(Ok(text)) if focused && !text.is_empty() => {
                clipboard::copy_text(&app, text);
                true
            }
            Some(_) => false,
            None if copy && focused => {
                clipboard::copy(&app, &clipboard::texture(&image));
                true
            }
            None => false,
        };
        finish(
            &shared,
            Some(Outcome::Done(Selected {
                image,
                action,
                copied,
                text,
            })),
        );
    });
}

/// Say that the text is being read, in place of the hint.
fn show_reading(shared: &Shared) {
    for screen in &shared.borrow().screens {
        screen
            .hint
            .set_label(&tr("Reading the text…  ·  Esc to cancel"));
        screen.hint.set_visible(true);
    }
}

/// The Pixelate mosaic of `desktop` (covering `layout`, logical) and where it
/// is drawn.
fn desktop_mosaic(desktop: &RgbaImage, layout: Rect) -> (gdk::Texture, graphene::Rect) {
    let (px_w, px_h) = desktop.dimensions();
    let per_x = f64::from(px_w) / f64::from(layout.width.max(1));
    let per_y = f64::from(px_h) / f64::from(layout.height.max(1));
    let block = (MOSAIC_BLOCK * per_x).round().max(1.0) as u32;
    let small = annotate::mosaic(desktop, block);
    let bounds = graphene::Rect::new(
        layout.x as f32,
        layout.y as f32,
        (f64::from(small.width() * block) / per_x) as f32,
        (f64::from(small.height() * block) / per_y) as f32,
    );
    (clipboard::texture(&small), bounds)
}

/// Burn `markers` into `image`, the crop of `rect` (logical) from `desktop`
/// (covering `layout`), once no overlay is open: after a delay. Uses a
/// renderer of its own; returns `image` unchanged if rendering fails.
pub fn burn_in_later(
    desktop: &RgbaImage,
    layout: Rect,
    rect: Rect,
    image: RgbaImage,
    markers: &Document,
) -> RgbaImage {
    if markers.is_empty() {
        return image;
    }
    let Some(display) = gdk::Display::default() else {
        return image;
    };
    let gl: gsk::Renderer = gsk::GLRenderer::new().upcast();
    let renderer = if gl.realize_for_display(&display).is_ok() {
        gl
    } else {
        let cairo: gsk::Renderer = gsk::CairoRenderer::new().upcast();
        if let Err(err) = cairo.realize_for_display(&display) {
            eprintln!("markshot: no renderer to draw the markers with: {err}");
            return image;
        }
        cairo
    };
    let pixelates = markers
        .items()
        .iter()
        .any(|a| matches!(a.shape, Shape::Pixelate(..)));
    let background = Background {
        mosaic: pixelates.then(|| desktop_mosaic(desktop, layout)),
    };
    // Same font settings as the overlay's drawing area.
    let pango = gtk::DrawingArea::new().pango_context();
    let area = graphene::Rect::new(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    );
    let marked = annotate::flatten(
        &renderer,
        &image,
        area,
        markers.items(),
        &background,
        &pango,
    );
    renderer.unrealize();
    marked.unwrap_or_else(|| {
        eprintln!("markshot: drawing the markers failed; saving without them");
        image
    })
}

/// Render the markers onto the cropped `image` of `rect` (logical), using an
/// overlay window's GPU renderer so the result matches the screen.
fn burn_in_markers(st: &State, rect: Rect, image: RgbaImage) -> RgbaImage {
    if st.doc.is_empty() {
        return image;
    }
    let screen = st
        .screens
        .iter()
        .find(|s| s.window.is_active())
        .or_else(|| st.screens.first());
    let Some((renderer, pango)) =
        screen.and_then(|s| Some((s.window.renderer()?, s.view.pango_context())))
    else {
        eprintln!("markshot: no renderer to draw the markers with");
        return image;
    };
    let area = graphene::Rect::new(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    );
    let background = st.background();
    match annotate::flatten(&renderer, &image, area, st.doc.items(), &background, &pango) {
        Some(marked) => marked,
        None => {
            eprintln!("markshot: drawing the markers failed; saving without them");
            image
        }
    }
}

/// Close every overlay window and deliver the result (once).
fn finish(shared: &Shared, result: Option<Outcome>) {
    let (screens, sender) = {
        let mut st = shared.borrow_mut();
        let Some(sender) = st.sender.take() else {
            return;
        };
        st.text = None;
        ACTIVE.set(Weak::new());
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

    // Everything below is drawn in global logical coordinates.
    snapshot.save();
    snapshot.translate(&graphene::Point::new(-area.x as f32, -area.y as f32));
    snapshot.append_texture(&st.texture, &st.layout_bounds());
    if let Some(r) = st.selection.rect()
        && (!st.doc.is_empty() || st.draft.is_some())
    {
        snapshot.push_clip(&graphene::Rect::new(
            r.x as f32,
            r.y as f32,
            r.width as f32,
            r.height as f32,
        ));
        let background = st.background();
        render::draw(
            snapshot,
            st.doc.items().iter().chain(st.draft.as_ref()),
            &background,
            &view.pango_context(),
        );
        snapshot.pop();
        if let Some(item) = st.marker.and_then(|i| st.doc.items().get(i)) {
            draw_marker_outline(snapshot, item.bounds(&st.text_measure()));
        }
    }
    snapshot.restore();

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
            // A whole screen (or a maximised window) has no outside: draw it
            // inside, so it shows (the border is drawn inward from the rectangle).
            let outline = if st.picks() {
                graphene::Rect::new(x0, y0, x1 - x0, y1 - y0)
            } else {
                graphene::Rect::new(x0 - 2.0, y0 - 2.0, x1 - x0 + 4.0, y1 - y0 + 4.0)
            };
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(outline, 0.0),
                &[2.0; 4],
                &[ACCENT; 4],
            );

            let selecting = st.selection.drag_kind() == Some(DragKind::Create);
            if !selecting && st.draft.is_none() && st.mode() == LaunchMode::Region {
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

/// Dashed outline around the selected marker (drawn in global coordinates).
fn draw_marker_outline(snapshot: &gtk::Snapshot, bounds: Bounds) {
    let pad = 4.0;
    let rect = graphene::Rect::new(
        (bounds.min.x - pad) as f32,
        (bounds.min.y - pad) as f32,
        (bounds.width() + 2.0 * pad) as f32,
        (bounds.height() + 2.0 * pad) as f32,
    );
    let builder = gsk::PathBuilder::new();
    builder.add_rect(&rect);
    let path = builder.to_path();
    // White under accent dashes: visible on any background.
    snapshot.append_stroke(&path, &gsk::Stroke::new(1.5), &WHITE);
    let dashes = gsk::Stroke::new(1.5);
    dashes.set_dash(&[5.0, 4.0]);
    snapshot.append_stroke(&path, &dashes, &ACCENT);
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
