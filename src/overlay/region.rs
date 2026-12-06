//! Selection model for the region overlay: pure maths, no GTK, unit-tested.
//!
//! All coordinates are global *logical* desktop coordinates (the same space
//! GDK reports monitor geometry in), so a selection can span monitors.

use crate::capture::geometry::Rect;

/// A rectangle in floating-point logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RectF {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The normalised rectangle spanned by two corner points.
    pub fn from_points(ax: f64, ay: f64, bx: f64, by: f64) -> Self {
        Self::new(ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// Area of the overlap with `other` (0 if they don't touch).
    pub fn overlap(&self, other: &RectF) -> f64 {
        let w = self.right().min(other.right()) - self.x.max(other.x);
        let h = self.bottom().min(other.bottom()) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }

    /// Whether `other` lies completely inside this rectangle.
    pub fn encloses(&self, other: &RectF) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    /// Move (and if needed shrink) the rectangle so it fits inside `bounds`.
    pub fn fit_inside(self, bounds: &RectF) -> Self {
        let width = self.width.min(bounds.width);
        let height = self.height.min(bounds.height);
        let x = self.x.clamp(bounds.x, bounds.right() - width);
        let y = self.y.clamp(bounds.y, bounds.bottom() - height);
        Self::new(x, y, width, height)
    }

    /// Integer rectangle (selections are always whole logical pixels).
    pub fn to_rect(self) -> Rect {
        Rect::new(
            self.x.round() as i32,
            self.y.round() as i32,
            self.width.round() as i32,
            self.height.round() as i32,
        )
    }
}

impl From<Rect> for RectF {
    fn from(r: Rect) -> Self {
        Self::new(
            f64::from(r.x),
            f64::from(r.y),
            f64::from(r.width),
            f64::from(r.height),
        )
    }
}

/// One of the eight resize handles around a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    /// Which edges the handle moves: -1 = left/top, 1 = right/bottom, 0 = none.
    const fn edges(self) -> (i8, i8) {
        match self {
            Handle::TopLeft => (-1, -1),
            Handle::Top => (0, -1),
            Handle::TopRight => (1, -1),
            Handle::Right => (1, 0),
            Handle::BottomRight => (1, 1),
            Handle::Bottom => (0, 1),
            Handle::BottomLeft => (-1, 1),
            Handle::Left => (-1, 0),
        }
    }

    pub fn is_corner(self) -> bool {
        let (h, v) = self.edges();
        h != 0 && v != 0
    }

    /// Where the handle sits on `r`.
    pub fn point(self, r: &RectF) -> (f64, f64) {
        let (h, v) = self.edges();
        let pick = |edge: i8, start: f64, len: f64| match edge {
            -1 => start,
            1 => start + len,
            _ => start + len / 2.0,
        };
        (pick(h, r.x, r.width), pick(v, r.y, r.height))
    }

    /// CSS cursor name shown while hovering the handle.
    pub fn cursor(self) -> &'static str {
        match self {
            Handle::TopLeft => "nw-resize",
            Handle::Top => "n-resize",
            Handle::TopRight => "ne-resize",
            Handle::Right => "e-resize",
            Handle::BottomRight => "se-resize",
            Handle::Bottom => "s-resize",
            Handle::BottomLeft => "sw-resize",
            Handle::Left => "w-resize",
        }
    }
}

/// What lies under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Outside,
    Inside,
    Handle(Handle),
}

impl Hit {
    /// CSS cursor name for this spot.
    pub fn cursor(self) -> &'static str {
        match self {
            Hit::Outside => "crosshair",
            Hit::Inside => "move",
            Hit::Handle(handle) => handle.cursor(),
        }
    }
}

/// The kind of drag in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Create,
    Move,
    Resize,
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Create { ax: f64, ay: f64 },
    Move { start: RectF, px: f64, py: f64 },
    Resize { handle: Handle, start: RectF },
}

/// The current selection and the drag that is changing it.
#[derive(Debug, Clone)]
pub struct Selection {
    rect: Option<RectF>,
    drag: Option<Drag>,
    bounds: RectF,
}

impl Selection {
    /// An empty selection that is kept inside `bounds` (the whole desktop).
    pub fn new(bounds: RectF) -> Self {
        Self {
            rect: None,
            drag: None,
            bounds,
        }
    }

    pub fn rect(&self) -> Option<RectF> {
        self.rect
    }

    /// Replace the selection (clamped to the desktop). Empty rectangles clear it.
    pub fn set(&mut self, rect: Option<RectF>) {
        self.drag = None;
        self.rect = rect
            .filter(|r| r.width >= 1.0 && r.height >= 1.0)
            .map(|r| r.fit_inside(&self.bounds));
    }

    pub fn drag_kind(&self) -> Option<DragKind> {
        self.drag.map(|d| match d {
            Drag::Create { .. } => DragKind::Create,
            Drag::Move { .. } => DragKind::Move,
            Drag::Resize { .. } => DragKind::Resize,
        })
    }

    /// What is at (`x`, `y`). Handles within `radius` win over the inside.
    pub fn hit(&self, x: f64, y: f64, radius: f64) -> Hit {
        let Some(r) = self.rect else {
            return Hit::Outside;
        };
        // On a tiny selection the edge handles overlap the corners; prefer corners.
        let small = r.width < radius * 4.0 || r.height < radius * 4.0;
        let nearest = Handle::ALL
            .into_iter()
            .filter(|h| !small || h.is_corner())
            .map(|h| {
                let (hx, hy) = h.point(&r);
                (h, (hx - x).hypot(hy - y))
            })
            .filter(|&(_, dist)| dist <= radius)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((handle, _)) = nearest {
            Hit::Handle(handle)
        } else if r.contains(x, y) {
            Hit::Inside
        } else {
            Hit::Outside
        }
    }

    /// Start a drag at (`x`, `y`): resize on a handle, move inside, otherwise
    /// start a new selection.
    pub fn begin(&mut self, x: f64, y: f64, radius: f64) {
        let (x, y) = self.clamp_point(x, y);
        self.drag = Some(match (self.hit(x, y, radius), self.rect) {
            (Hit::Handle(handle), Some(start)) => Drag::Resize { handle, start },
            (Hit::Inside, Some(start)) => Drag::Move {
                start,
                px: x,
                py: y,
            },
            _ => {
                self.rect = None;
                Drag::Create {
                    ax: x.round(),
                    ay: y.round(),
                }
            }
        });
    }

    /// The pointer moved to (`x`, `y`) during a drag.
    pub fn update(&mut self, x: f64, y: f64) {
        let Some(drag) = self.drag else { return };
        let (x, y) = self.clamp_point(x, y);
        let (x, y) = (x.round(), y.round());
        self.rect = Some(match drag {
            Drag::Create { ax, ay } => RectF::from_points(ax, ay, x, y),
            Drag::Move { start, px, py } => RectF::new(
                (start.x + x - px).round(),
                (start.y + y - py).round(),
                start.width,
                start.height,
            )
            .fit_inside(&self.bounds),
            Drag::Resize { handle, start } => {
                let (h, v) = handle.edges();
                let left = if h == -1 { x } else { start.x };
                let right = if h == 1 { x } else { start.right() };
                let top = if v == -1 { y } else { start.y };
                let bottom = if v == 1 { y } else { start.bottom() };
                // Dragging past the opposite edge flips the selection.
                let mut r = RectF::from_points(left, top, right, bottom);
                r.width = r.width.max(1.0);
                r.height = r.height.max(1.0);
                r
            }
        });
    }

    /// Finish the drag. A click without dragging leaves no selection.
    pub fn end(&mut self) {
        self.drag = None;
        if let Some(r) = self.rect
            && (r.width < 1.0 || r.height < 1.0)
        {
            self.rect = None;
        }
    }

    /// Move the selection by whole pixels, staying on the desktop.
    pub fn nudge(&mut self, dx: f64, dy: f64) {
        if let Some(r) = self.rect {
            self.rect =
                Some(RectF::new(r.x + dx, r.y + dy, r.width, r.height).fit_inside(&self.bounds));
        }
    }

    /// Grow (or shrink, with negative values) from the right and bottom edges.
    pub fn grow(&mut self, dw: f64, dh: f64) {
        if let Some(r) = self.rect {
            let width = (r.width + dw).clamp(1.0, self.bounds.right() - r.x);
            let height = (r.height + dh).clamp(1.0, self.bounds.bottom() - r.y);
            self.rect = Some(RectF::new(r.x, r.y, width, height));
        }
    }

    fn clamp_point(&self, x: f64, y: f64) -> (f64, f64) {
        (
            x.clamp(self.bounds.x, self.bounds.right()),
            y.clamp(self.bounds.y, self.bounds.bottom()),
        )
    }
}

/// Index of the monitor that should show UI anchored at (`x`, `y`) for `sel`:
/// the one containing the point, otherwise the one overlapping `sel` most.
pub fn pick_monitor(monitors: &[RectF], x: f64, y: f64, sel: &RectF) -> Option<usize> {
    monitors.iter().position(|m| m.contains(x, y)).or_else(|| {
        monitors
            .iter()
            .enumerate()
            .map(|(i, m)| (i, m.overlap(sel)))
            .filter(|&(_, area)| area > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    })
}

/// Top-left corner for the action bar (`width` × `height`): centred below the
/// selection, or above it near the bottom edge, or inside it when neither fits.
/// Always kept inside `area` (the monitor showing the bar).
pub fn place_bar(sel: &RectF, width: f64, height: f64, area: &RectF, margin: f64) -> (f64, f64) {
    let x = clamp_span(
        sel.x + (sel.width - width) / 2.0,
        width,
        area.x,
        area.right(),
        margin,
    );
    let below = sel.bottom() + margin;
    let above = sel.y - margin - height;
    let y = if below + height <= area.bottom() - margin {
        below
    } else if above >= area.y + margin {
        above
    } else {
        sel.bottom() - margin - height
    };
    (x, clamp_span(y, height, area.y, area.bottom(), margin))
}

/// Top-left corner for the size label: just above the selection's top-left
/// corner, or inside it at the top edge of the screen.
pub fn place_label(sel: &RectF, width: f64, height: f64, area: &RectF, gap: f64) -> (f64, f64) {
    let above = sel.y - gap - height;
    let y = if above >= area.y + gap {
        above
    } else {
        sel.y + gap
    };
    (
        clamp_span(sel.x, width, area.x, area.right(), gap),
        clamp_span(y, height, area.y, area.bottom(), gap),
    )
}

/// Top-left corner for the marker toolbar (`width` × `height`): above the
/// selection, else below or inside its top edge, never covering the action
/// bar at `bar` (x, y, width, height). As a last resort it stacks above the bar.
pub fn place_toolbar(
    sel: &RectF,
    width: f64,
    height: f64,
    area: &RectF,
    margin: f64,
    bar: &RectF,
) -> (f64, f64) {
    let x = clamp_span(
        sel.x + (sel.width - width) / 2.0,
        width,
        area.x,
        area.right(),
        margin,
    );
    let fits = |y: f64| y >= area.y + margin && y + height <= area.bottom() - margin;
    let clear = |y: f64| {
        let grown = RectF::new(
            bar.x - margin / 2.0,
            bar.y - margin / 2.0,
            bar.width + margin,
            bar.height + margin,
        );
        grown.overlap(&RectF::new(x, y, width, height)) == 0.0
    };
    let candidates = [
        sel.y - margin - height,
        sel.bottom() + margin,
        sel.y + margin,
    ];
    let y = candidates
        .into_iter()
        .find(|&y| fits(y) && clear(y))
        .unwrap_or(bar.y - margin - height);
    (x, clamp_span(y, height, area.y, area.bottom(), margin))
}

/// Clamp a span starting at `pos` with `len` into [`lo` + `margin`, `hi` - `margin`].
fn clamp_span(pos: f64, len: f64, lo: f64, hi: f64, margin: f64) -> f64 {
    let max = hi - margin - len;
    let min = lo + margin;
    if max < min {
        lo.max(hi - len)
    } else {
        pos.clamp(min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: RectF = RectF::new(0.0, 0.0, 3456.0, 1387.0);

    fn selection_at(r: RectF) -> Selection {
        let mut s = Selection::new(DESKTOP);
        s.set(Some(r));
        s
    }

    #[test]
    fn drag_creates_normalised_selection() {
        let mut s = Selection::new(DESKTOP);
        s.begin(300.0, 200.0, 12.0);
        assert_eq!(s.drag_kind(), Some(DragKind::Create));
        s.update(100.4, 50.6);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(100.0, 51.0, 200.0, 149.0)));
        assert_eq!(s.drag_kind(), None);
    }

    #[test]
    fn click_without_drag_clears_selection() {
        let mut s = selection_at(RectF::new(10.0, 10.0, 50.0, 50.0));
        s.begin(500.0, 500.0, 12.0);
        s.end();
        assert_eq!(s.rect(), None);
    }

    #[test]
    fn creation_is_clamped_to_the_desktop() {
        let mut s = Selection::new(DESKTOP);
        s.begin(3400.0, 1300.0, 12.0);
        s.update(5000.0, 2000.0);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(3400.0, 1300.0, 56.0, 87.0)));
    }

    #[test]
    fn hit_testing_prefers_handles() {
        let s = selection_at(RectF::new(100.0, 100.0, 200.0, 100.0));
        assert_eq!(s.hit(103.0, 98.0, 12.0), Hit::Handle(Handle::TopLeft));
        assert_eq!(s.hit(200.0, 205.0, 12.0), Hit::Handle(Handle::Bottom));
        assert_eq!(s.hit(150.0, 150.0, 12.0), Hit::Inside);
        assert_eq!(s.hit(50.0, 50.0, 12.0), Hit::Outside);
        assert_eq!(Hit::Inside.cursor(), "move");
        assert_eq!(Handle::BottomRight.cursor(), "se-resize");
    }

    #[test]
    fn tiny_selection_only_exposes_corner_handles() {
        let s = selection_at(RectF::new(100.0, 100.0, 10.0, 10.0));
        // (105, 100) is the Top handle, but on a tiny selection the corner wins.
        assert!(matches!(s.hit(105.0, 100.0, 12.0), Hit::Handle(h) if h.is_corner()));
    }

    #[test]
    fn move_keeps_size_and_stays_on_desktop() {
        let mut s = selection_at(RectF::new(100.0, 100.0, 200.0, 100.0));
        s.begin(150.0, 150.0, 12.0);
        assert_eq!(s.drag_kind(), Some(DragKind::Move));
        s.update(4000.0, -500.0);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(3256.0, 0.0, 200.0, 100.0)));
    }

    #[test]
    fn resize_moves_only_the_dragged_edges() {
        let mut s = selection_at(RectF::new(100.0, 100.0, 200.0, 100.0));
        s.begin(300.0, 200.0, 12.0);
        assert_eq!(s.drag_kind(), Some(DragKind::Resize));
        s.update(350.0, 260.0);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(100.0, 100.0, 250.0, 160.0)));

        // The Left handle changes only x and width.
        s.begin(100.0, 180.0, 12.0);
        s.update(80.0, 999.0);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(80.0, 100.0, 270.0, 160.0)));
    }

    #[test]
    fn resize_past_the_opposite_edge_flips() {
        let mut s = selection_at(RectF::new(100.0, 100.0, 200.0, 100.0));
        s.begin(300.0, 200.0, 12.0); // bottom-right
        s.update(50.0, 40.0);
        s.end();
        assert_eq!(s.rect(), Some(RectF::new(50.0, 40.0, 50.0, 60.0)));
    }

    #[test]
    fn keyboard_nudge_and_grow() {
        let mut s = selection_at(RectF::new(0.0, 0.0, 100.0, 100.0));
        s.nudge(-10.0, 5.0);
        assert_eq!(s.rect(), Some(RectF::new(0.0, 5.0, 100.0, 100.0)));
        s.grow(10.0, -200.0);
        assert_eq!(s.rect(), Some(RectF::new(0.0, 5.0, 110.0, 1.0)));
        s.grow(99999.0, 0.0);
        assert_eq!(s.rect().unwrap().right(), DESKTOP.right());
    }

    #[test]
    fn set_clamps_and_rejects_empty() {
        let mut s = Selection::new(DESKTOP);
        s.set(Some(RectF::new(3400.0, -10.0, 100.0, 50.0)));
        assert_eq!(s.rect(), Some(RectF::new(3356.0, 0.0, 100.0, 50.0)));
        s.set(Some(RectF::new(10.0, 10.0, 0.0, 50.0)));
        assert_eq!(s.rect(), None);
    }

    #[test]
    fn bar_goes_below_then_above_then_inside() {
        let monitor = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        let (w, h) = (300.0, 40.0);

        let sel = RectF::new(100.0, 100.0, 400.0, 300.0);
        assert_eq!(place_bar(&sel, w, h, &monitor, 8.0), (150.0, 408.0));

        let near_bottom = RectF::new(100.0, 700.0, 400.0, 360.0);
        assert_eq!(place_bar(&near_bottom, w, h, &monitor, 8.0), (150.0, 652.0));

        let full = monitor;
        assert_eq!(place_bar(&full, w, h, &monitor, 8.0), (810.0, 1032.0));

        // Hugging the left edge: the bar is pushed back on screen.
        let left = RectF::new(0.0, 100.0, 50.0, 50.0);
        assert_eq!(place_bar(&left, w, h, &monitor, 8.0).0, 8.0);
    }

    #[test]
    fn bar_stays_on_its_monitor_in_a_mixed_layout() {
        // HDMI to the right of the laptop panel, as on the dev machine.
        let hdmi = RectF::new(1536.0, 0.0, 1920.0, 1080.0);
        let sel = RectF::new(3300.0, 900.0, 156.0, 100.0);
        let (x, y) = place_bar(&sel, 300.0, 40.0, &hdmi, 8.0);
        assert!(hdmi.encloses(&RectF::new(x, y, 300.0, 40.0)));
    }

    #[test]
    fn label_sits_above_or_inside() {
        let monitor = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        let sel = RectF::new(100.0, 100.0, 50.0, 50.0);
        assert_eq!(place_label(&sel, 80.0, 20.0, &monitor, 6.0), (100.0, 74.0));
        let top = RectF::new(100.0, 0.0, 50.0, 50.0);
        assert_eq!(place_label(&top, 80.0, 20.0, &monitor, 6.0), (100.0, 6.0));
    }

    #[test]
    fn picks_monitor_by_point_then_overlap() {
        let laptop = RectF::new(0.0, 523.0, 1536.0, 864.0);
        let hdmi = RectF::new(1536.0, 0.0, 1920.0, 1080.0);
        let monitors = [laptop, hdmi];
        let sel = RectF::new(1400.0, 100.0, 600.0, 300.0);
        assert_eq!(pick_monitor(&monitors, 1700.0, 400.0, &sel), Some(1));
        // The point is in the gap above the laptop: fall back to overlap.
        assert_eq!(pick_monitor(&monitors, 100.0, 100.0, &sel), Some(1));
        assert_eq!(
            pick_monitor(&monitors, -5.0, -5.0, &RectF::new(-50.0, -50.0, 10.0, 10.0)),
            None
        );
    }

    #[test]
    fn rect_conversion_rounds() {
        let r = RectF::new(1.4, 2.6, 10.5, 3.2).to_rect();
        assert_eq!(r, Rect::new(1, 3, 11, 3));
        assert_eq!(
            RectF::from(Rect::new(1, 2, 3, 4)),
            RectF::new(1.0, 2.0, 3.0, 4.0)
        );
    }

    #[test]
    fn toolbar_goes_opposite_the_action_bar() {
        let monitor = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        let (bw, bh, tw, th) = (300.0, 40.0, 500.0, 40.0);

        // Room everywhere: bar below, toolbar above.
        let sel = RectF::new(500.0, 300.0, 600.0, 400.0);
        let (bx, by) = place_bar(&sel, bw, bh, &monitor, 8.0);
        let bar = RectF::new(bx, by, bw, bh);
        assert_eq!(by, 708.0);
        assert_eq!(
            place_toolbar(&sel, tw, th, &monitor, 8.0, &bar),
            (550.0, 252.0)
        );

        // Selection touching the top: toolbar inside the top edge.
        let top = RectF::new(500.0, 0.0, 600.0, 400.0);
        let (bx, by) = place_bar(&top, bw, bh, &monitor, 8.0);
        let bar = RectF::new(bx, by, bw, bh);
        assert_eq!(place_toolbar(&top, tw, th, &monitor, 8.0, &bar).1, 8.0);

        // Full-screen selection: bar inside at the bottom, toolbar inside at the top.
        let (bx, by) = place_bar(&monitor, bw, bh, &monitor, 8.0);
        let bar = RectF::new(bx, by, bw, bh);
        let (tx, ty) = place_toolbar(&monitor, tw, th, &monitor, 8.0, &bar);
        assert_eq!(ty, 8.0);
        assert!(bar.overlap(&RectF::new(tx, ty, tw, th)) == 0.0);
    }

    #[test]
    fn toolbar_never_covers_the_bar_near_the_bottom() {
        let monitor = RectF::new(0.0, 0.0, 1920.0, 1080.0);
        // Thin selection at the bottom: the bar takes the spot above it, so
        // the toolbar goes elsewhere (inside the selection here).
        let sel = RectF::new(500.0, 1000.0, 600.0, 60.0);
        let (bx, by) = place_bar(&sel, 300.0, 40.0, &monitor, 8.0);
        let bar = RectF::new(bx, by, 300.0, 40.0);
        let (tx, ty) = place_toolbar(&sel, 500.0, 40.0, &monitor, 8.0, &bar);
        assert_eq!(by, 952.0);
        assert_eq!(ty, 1008.0);
        assert!(bar.overlap(&RectF::new(tx, ty, 500.0, 40.0)) == 0.0);
    }
}
