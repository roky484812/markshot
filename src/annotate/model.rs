//! Annotation data: tools, shapes and the undo/redo history.
//!
//! Pure data, no drawing. Text size is measured by the caller (it needs
//! Pango), through a `measure(text, style) -> (width, height)` function.
//! Coordinates are in whatever space the caller works in. The overlay uses
//! global logical desktop coordinates and the renderer applies a transform.

use gtk::gdk;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Point) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn offset(self, dx: f64, dy: f64) -> Point {
        Point::new(self.x + dx, self.y + dy)
    }
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length2 = dx * dx + dy * dy;
    if length2 == 0.0 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / length2).clamp(0.0, 1.0);
    p.distance(Point::new(a.x + t * dx, a.y + t * dy))
}

/// An axis-aligned box, `min` top-left and `max` bottom-right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: Point,
    pub max: Point,
}

impl Bounds {
    fn of(a: Point, b: Point) -> Self {
        Self {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    fn grow(self, by: f64) -> Self {
        Self {
            min: self.min.offset(-by, -by),
            max: self.max.offset(by, by),
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        (self.min.x..=self.max.x).contains(&p.x) && (self.min.y..=self.max.y).contains(&p.y)
    }

    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }
}

/// The active tool. `Select` moves and resizes the selection, and selects and
/// moves markers; the rest draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Pen,
    Highlighter,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
    Number,
    Blur,
    Pixelate,
}

impl Tool {
    pub const ALL: [Tool; 11] = [
        Tool::Select,
        Tool::Pen,
        Tool::Highlighter,
        Tool::Line,
        Tool::Arrow,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Text,
        Tool::Number,
        Tool::Blur,
        Tool::Pixelate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Pen => "Pen",
            Tool::Highlighter => "Highlighter",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Text => "Text",
            Tool::Number => "Numbered Marker",
            Tool::Blur => "Blur",
            Tool::Pixelate => "Pixelate",
        }
    }

    /// Single-key shortcut, as shown in tooltips.
    pub fn key(self) -> char {
        match self {
            Tool::Select => 'S',
            Tool::Pen => 'P',
            Tool::Highlighter => 'H',
            Tool::Line => 'L',
            Tool::Arrow => 'A',
            Tool::Rectangle => 'R',
            Tool::Ellipse => 'E',
            Tool::Text => 'T',
            Tool::Number => 'N',
            Tool::Blur => 'B',
            Tool::Pixelate => 'X',
        }
    }

    pub fn from_key(key: char) -> Option<Tool> {
        let key = key.to_ascii_uppercase();
        Tool::ALL.into_iter().find(|t| t.key() == key)
    }

    /// Icon name (shipped in the app's resources).
    pub fn icon_name(self) -> &'static str {
        match self {
            Tool::Select => "markshot-select-symbolic",
            Tool::Pen => "markshot-pen-symbolic",
            Tool::Highlighter => "markshot-highlighter-symbolic",
            Tool::Line => "markshot-line-symbolic",
            Tool::Arrow => "markshot-arrow-symbolic",
            Tool::Rectangle => "markshot-rectangle-symbolic",
            Tool::Ellipse => "markshot-ellipse-symbolic",
            Tool::Text => "markshot-text-symbolic",
            Tool::Number => "markshot-number-symbolic",
            Tool::Blur => "markshot-blur-symbolic",
            Tool::Pixelate => "markshot-pixelate-symbolic",
        }
    }

    /// Whether the tool draws on the image.
    pub fn draws(self) -> bool {
        self != Tool::Select
    }
}

/// Colour and stroke width of an annotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub color: gdk::RGBA,
    pub width: f64,
}

/// Stroke widths offered in the toolbar (logical px).
pub const WIDTHS: [f64; 3] = [2.0, 4.0, 8.0];

/// The colour palette offered in the toolbar.
pub const PALETTE: [gdk::RGBA; 8] = [
    gdk::RGBA::new(0.89, 0.11, 0.14, 1.0), // red
    gdk::RGBA::new(1.0, 0.47, 0.0, 1.0),   // orange
    gdk::RGBA::new(0.96, 0.83, 0.18, 1.0), // yellow
    gdk::RGBA::new(0.18, 0.76, 0.49, 1.0), // green
    gdk::RGBA::new(0.21, 0.52, 0.89, 1.0), // blue
    gdk::RGBA::new(0.57, 0.25, 0.67, 1.0), // purple
    gdk::RGBA::new(0.0, 0.0, 0.0, 1.0),    // black
    gdk::RGBA::new(1.0, 1.0, 1.0, 1.0),    // white
];

impl Default for Style {
    fn default() -> Self {
        Self {
            color: PALETTE[0],
            width: WIDTHS[1],
        }
    }
}

impl Style {
    /// Font size for text at this width.
    pub fn text_size(&self) -> f64 {
        12.0 + self.width * 2.5
    }

    /// Radius of a numbered marker at this width.
    pub fn marker_radius(&self) -> f64 {
        9.0 + self.width * 1.5
    }

    /// Stroke width of the highlighter (much wider than the pen).
    pub fn highlighter_width(&self) -> f64 {
        (self.width * 4.0).max(12.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Pen(Vec<Point>),
    Highlighter(Vec<Point>),
    Line(Point, Point),
    Arrow(Point, Point),
    Rectangle(Point, Point),
    Ellipse(Point, Point),
    Blur(Point, Point),
    Pixelate(Point, Point),
    Text { at: Point, text: String },
    Number { at: Point, value: u32 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub shape: Shape,
    pub style: Style,
}

/// Freehand points closer than this to the previous one are skipped.
const MIN_STEP: f64 = 1.5;
/// Two-point shapes smaller than this are treated as accidental clicks.
const MIN_SIZE: f64 = 3.0;

impl Annotation {
    /// Start a shape at `at` with `tool` (drag tools and numbered markers;
    /// text is created by the caller once it has been typed).
    pub fn begin(tool: Tool, at: Point, style: Style, next_number: u32) -> Option<Self> {
        let shape = match tool {
            Tool::Pen => Shape::Pen(vec![at]),
            Tool::Highlighter => Shape::Highlighter(vec![at]),
            Tool::Line => Shape::Line(at, at),
            Tool::Arrow => Shape::Arrow(at, at),
            Tool::Rectangle => Shape::Rectangle(at, at),
            Tool::Ellipse => Shape::Ellipse(at, at),
            Tool::Blur => Shape::Blur(at, at),
            Tool::Pixelate => Shape::Pixelate(at, at),
            Tool::Number => Shape::Number {
                at,
                value: next_number,
            },
            Tool::Select | Tool::Text => return None,
        };
        Some(Self { shape, style })
    }

    /// The pointer moved to `to` while drawing.
    pub fn extend(&mut self, to: Point) {
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => {
                if points
                    .last()
                    .is_none_or(|last| last.distance(to) >= MIN_STEP)
                {
                    points.push(to);
                }
            }
            Shape::Line(_, end)
            | Shape::Arrow(_, end)
            | Shape::Rectangle(_, end)
            | Shape::Ellipse(_, end)
            | Shape::Blur(_, end)
            | Shape::Pixelate(_, end) => *end = to,
            Shape::Number { at, .. } => *at = to,
            Shape::Text { .. } => {}
        }
    }

    /// Whether the finished shape is worth keeping (not an accidental click).
    pub fn is_meaningful(&self) -> bool {
        match &self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => !points.is_empty(),
            Shape::Line(a, b) | Shape::Arrow(a, b) => a.distance(*b) >= MIN_SIZE,
            Shape::Rectangle(a, b)
            | Shape::Ellipse(a, b)
            | Shape::Blur(a, b)
            | Shape::Pixelate(a, b) => {
                (a.x - b.x).abs() >= MIN_SIZE && (a.y - b.y).abs() >= MIN_SIZE
            }
            Shape::Text { text, .. } => !text.trim().is_empty(),
            Shape::Number { .. } => true,
        }
    }

    /// Move the whole marker by (`dx`, `dy`).
    pub fn translate(&mut self, dx: f64, dy: f64) {
        let shift = |p: &mut Point| *p = p.offset(dx, dy);
        match &mut self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => points.iter_mut().for_each(shift),
            Shape::Line(a, b)
            | Shape::Arrow(a, b)
            | Shape::Rectangle(a, b)
            | Shape::Ellipse(a, b)
            | Shape::Blur(a, b)
            | Shape::Pixelate(a, b) => {
                shift(a);
                shift(b);
            }
            Shape::Text { at, .. } | Shape::Number { at, .. } => shift(at),
        }
    }

    /// The box the marker covers, including its stroke. `measure` gives the
    /// size of a text marker's text.
    pub fn bounds(&self, measure: &dyn Fn(&str, &Style) -> (f64, f64)) -> Bounds {
        let half = self.style.width / 2.0;
        match &self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => {
                let half = match self.shape {
                    Shape::Highlighter(_) => self.style.highlighter_width() / 2.0,
                    _ => half,
                };
                let first = points.first().copied().unwrap_or(Point::new(0.0, 0.0));
                points
                    .iter()
                    .fold(Bounds::of(first, first), |b, p| Bounds {
                        min: Point::new(b.min.x.min(p.x), b.min.y.min(p.y)),
                        max: Point::new(b.max.x.max(p.x), b.max.y.max(p.y)),
                    })
                    .grow(half)
            }
            Shape::Line(a, b)
            | Shape::Arrow(a, b)
            | Shape::Rectangle(a, b)
            | Shape::Ellipse(a, b) => Bounds::of(*a, *b).grow(half),
            Shape::Blur(a, b) | Shape::Pixelate(a, b) => Bounds::of(*a, *b),
            Shape::Text { at, text } => {
                let (w, h) = measure(text, &self.style);
                Bounds::of(*at, at.offset(w, h))
            }
            Shape::Number { at, .. } => {
                let r = self.style.marker_radius();
                Bounds::of(at.offset(-r, -r), at.offset(r, r))
            }
        }
    }

    /// Whether `p` is on the marker, allowing `slack` around thin lines.
    /// Outlines (rectangle, ellipse) are hit on their edge only, so the area
    /// inside them can still be dragged; filled areas anywhere.
    pub fn hit(&self, p: Point, slack: f64, measure: &dyn Fn(&str, &Style) -> (f64, f64)) -> bool {
        let reach = self.style.width / 2.0 + slack;
        match &self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => {
                let reach = match self.shape {
                    Shape::Highlighter(_) => self.style.highlighter_width() / 2.0 + slack,
                    _ => reach,
                };
                match points.as_slice() {
                    [] => false,
                    [only] => p.distance(*only) <= reach,
                    _ => points
                        .windows(2)
                        .any(|w| segment_distance(p, w[0], w[1]) <= reach),
                }
            }
            Shape::Line(a, b) | Shape::Arrow(a, b) => segment_distance(p, *a, *b) <= reach,
            Shape::Rectangle(a, b) => {
                let r = Bounds::of(*a, *b);
                let corners = [
                    r.min,
                    Point::new(r.max.x, r.min.y),
                    r.max,
                    Point::new(r.min.x, r.max.y),
                ];
                (0..4).any(|i| segment_distance(p, corners[i], corners[(i + 1) % 4]) <= reach)
            }
            Shape::Ellipse(a, b) => {
                let r = Bounds::of(*a, *b);
                let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                if rx <= 0.0 || ry <= 0.0 {
                    return segment_distance(p, *a, *b) <= reach;
                }
                let (cx, cy) = (r.min.x + rx, r.min.y + ry);
                // Radial distance, scaled back to pixels: exact on circles,
                // close enough on ellipses.
                let t = ((p.x - cx) / rx).hypot((p.y - cy) / ry);
                (t - 1.0).abs() * rx.min(ry) <= reach
            }
            Shape::Blur(..) | Shape::Pixelate(..) | Shape::Text { .. } => {
                self.bounds(measure).grow(slack).contains(p)
            }
            Shape::Number { at, .. } => p.distance(*at) <= self.style.marker_radius() + slack,
        }
    }
}

/// One undoable change to the markers.
#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Add(usize, Annotation),
    Remove(usize, Annotation),
    Change {
        index: usize,
        before: Annotation,
        after: Annotation,
    },
}

/// The markers with an undo/redo history of edits (add, remove, change).
#[derive(Debug, Clone, Default)]
pub struct Document {
    items: Vec<Annotation>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl Document {
    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn record(&mut self, edit: Edit) {
        self.undo.push(edit);
        self.redo.clear();
    }

    /// Add a marker on top.
    pub fn push(&mut self, annotation: Annotation) {
        self.items.push(annotation.clone());
        self.record(Edit::Add(self.items.len() - 1, annotation));
    }

    /// Delete marker `index`.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        let item = self.items.remove(index);
        self.record(Edit::Remove(index, item));
        true
    }

    /// Replace marker `index` with `after` (no history if nothing changed).
    pub fn change(&mut self, index: usize, after: Annotation) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        if *item == after {
            return false;
        }
        let before = std::mem::replace(item, after.clone());
        self.record(Edit::Change {
            index,
            before,
            after,
        });
        true
    }

    /// Show `item` as marker `index` without recording it (while dragging);
    /// finish with [`Document::change`] from the original, or restore it.
    pub fn preview(&mut self, index: usize, item: Annotation) {
        if let Some(slot) = self.items.get_mut(index) {
            *slot = item;
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        match &edit {
            Edit::Add(index, _) => {
                self.items.remove(*index);
            }
            Edit::Remove(index, item) => self.items.insert(*index, item.clone()),
            Edit::Change { index, before, .. } => self.items[*index] = before.clone(),
        }
        self.redo.push(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        match &edit {
            Edit::Add(index, item) => self.items.insert(*index, item.clone()),
            Edit::Remove(index, _) => {
                self.items.remove(*index);
            }
            Edit::Change { index, after, .. } => self.items[*index] = after.clone(),
        }
        self.undo.push(edit);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The topmost marker at `p`, if any.
    pub fn hit(
        &self,
        p: Point,
        slack: f64,
        measure: &dyn Fn(&str, &Style) -> (f64, f64),
    ) -> Option<usize> {
        self.items.iter().rposition(|a| a.hit(p, slack, measure))
    }

    /// The value for the next numbered marker (1, 2, 3…).
    pub fn next_number(&self) -> u32 {
        self.items
            .iter()
            .filter_map(|a| match a.shape {
                Shape::Number { value, .. } => Some(value),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn tool_keys_round_trip() {
        for tool in Tool::ALL {
            assert_eq!(Tool::from_key(tool.key()), Some(tool));
            assert_eq!(Tool::from_key(tool.key().to_ascii_lowercase()), Some(tool));
        }
        assert_eq!(Tool::from_key('z'), None);
        assert!(!Tool::Select.draws());
        assert!(Tool::Pen.draws());
    }

    #[test]
    fn freehand_skips_tiny_steps() {
        let mut a = Annotation::begin(Tool::Pen, p(0.0, 0.0), Style::default(), 1).unwrap();
        a.extend(p(0.5, 0.5));
        a.extend(p(3.0, 0.0));
        a.extend(p(3.2, 0.1));
        a.extend(p(6.0, 0.0));
        assert_eq!(
            a.shape,
            Shape::Pen(vec![p(0.0, 0.0), p(3.0, 0.0), p(6.0, 0.0)])
        );
        assert!(a.is_meaningful());
    }

    #[test]
    fn two_point_shapes_follow_the_pointer() {
        let mut a = Annotation::begin(Tool::Arrow, p(10.0, 10.0), Style::default(), 1).unwrap();
        assert!(!a.is_meaningful(), "a click is not an arrow");
        a.extend(p(50.0, 40.0));
        assert_eq!(a.shape, Shape::Arrow(p(10.0, 10.0), p(50.0, 40.0)));
        assert!(a.is_meaningful());

        let mut r = Annotation::begin(Tool::Rectangle, p(0.0, 0.0), Style::default(), 1).unwrap();
        r.extend(p(100.0, 1.0)); // a flat line is not a rectangle
        assert!(!r.is_meaningful());
    }

    #[test]
    fn select_and_text_do_not_start_shapes() {
        assert!(Annotation::begin(Tool::Select, p(0.0, 0.0), Style::default(), 1).is_none());
        assert!(Annotation::begin(Tool::Text, p(0.0, 0.0), Style::default(), 1).is_none());
        let empty = Annotation {
            shape: Shape::Text {
                at: p(0.0, 0.0),
                text: "  ".into(),
            },
            style: Style::default(),
        };
        assert!(!empty.is_meaningful());
    }

    #[test]
    fn undo_redo_history() {
        let mut doc = Document::default();
        assert!(!doc.undo());
        let line = |x| Annotation {
            shape: Shape::Line(p(0.0, 0.0), p(x, 0.0)),
            style: Style::default(),
        };
        doc.push(line(1.0));
        doc.push(line(2.0));
        assert!(doc.undo());
        assert_eq!(doc.items().len(), 1);
        assert!(doc.can_redo());
        assert!(doc.redo());
        assert_eq!(doc.items().len(), 2);

        // A new annotation after undo drops the redo history.
        doc.undo();
        doc.push(line(3.0));
        assert!(!doc.can_redo());
        assert_eq!(doc.items()[1], line(3.0));
    }

    /// Text is 10 px per character and 20 px high.
    fn measure(text: &str, _: &Style) -> (f64, f64) {
        (text.chars().count() as f64 * 10.0, 20.0)
    }

    fn shape(shape: Shape) -> Annotation {
        Annotation {
            shape,
            style: Style::default(),
        }
    }

    #[test]
    fn markers_are_hit_on_their_ink() {
        let line = shape(Shape::Arrow(p(0.0, 0.0), p(100.0, 0.0)));
        assert!(line.hit(p(50.0, 3.0), 2.0, &measure));
        assert!(!line.hit(p(50.0, 10.0), 2.0, &measure));
        assert!(!line.hit(p(110.0, 0.0), 2.0, &measure));

        // Outlines: the edge, not the middle.
        let rect = shape(Shape::Rectangle(p(0.0, 0.0), p(100.0, 50.0)));
        assert!(rect.hit(p(100.0, 25.0), 2.0, &measure));
        assert!(!rect.hit(p(50.0, 25.0), 2.0, &measure));
        let circle = shape(Shape::Ellipse(p(0.0, 0.0), p(100.0, 100.0)));
        assert!(circle.hit(p(50.0, 1.0), 2.0, &measure));
        assert!(!circle.hit(p(50.0, 50.0), 2.0, &measure));
        assert!(
            !circle.hit(p(2.0, 2.0), 2.0, &measure),
            "outside the corner"
        );

        // Areas: anywhere inside.
        let blur = shape(Shape::Pixelate(p(10.0, 10.0), p(60.0, 60.0)));
        assert!(blur.hit(p(30.0, 30.0), 0.0, &measure));
        assert!(!blur.hit(p(70.0, 30.0), 2.0, &measure));

        let text = shape(Shape::Text {
            at: p(0.0, 0.0),
            text: "hello".into(),
        });
        assert!(text.hit(p(45.0, 15.0), 0.0, &measure));
        assert!(!text.hit(p(55.0, 15.0), 0.0, &measure));

        let pen = shape(Shape::Pen(vec![p(0.0, 0.0), p(10.0, 10.0), p(20.0, 0.0)]));
        assert!(pen.hit(p(15.0, 5.0), 1.0, &measure));
        assert!(!pen.hit(p(10.0, 0.0), 1.0, &measure));

        let number = shape(Shape::Number {
            at: p(0.0, 0.0),
            value: 1,
        });
        assert!(number.hit(p(10.0, 10.0), 0.0, &measure));
    }

    #[test]
    fn translate_and_bounds() {
        let mut pen = shape(Shape::Pen(vec![p(0.0, 0.0), p(10.0, 20.0)]));
        pen.translate(5.0, -5.0);
        assert_eq!(pen.shape, Shape::Pen(vec![p(5.0, -5.0), p(15.0, 15.0)]));
        let b = pen.bounds(&measure);
        assert_eq!((b.min, b.max), (p(3.0, -7.0), p(17.0, 17.0)));

        let mut text = shape(Shape::Text {
            at: p(1.0, 1.0),
            text: "ab".into(),
        });
        text.translate(1.0, 1.0);
        let b = text.bounds(&measure);
        assert_eq!((b.min, b.max), (p(2.0, 2.0), p(22.0, 22.0)));
    }

    #[test]
    fn topmost_marker_wins() {
        let mut doc = Document::default();
        doc.push(shape(Shape::Blur(p(0.0, 0.0), p(50.0, 50.0))));
        doc.push(shape(Shape::Blur(p(25.0, 25.0), p(75.0, 75.0))));
        assert_eq!(doc.hit(p(30.0, 30.0), 0.0, &measure), Some(1));
        assert_eq!(doc.hit(p(10.0, 10.0), 0.0, &measure), Some(0));
        assert_eq!(doc.hit(p(90.0, 90.0), 0.0, &measure), None);
    }

    #[test]
    fn remove_and_change_are_undoable() {
        let line = |x| shape(Shape::Line(p(0.0, 0.0), p(x, 0.0)));
        let mut doc = Document::default();
        doc.push(line(1.0));
        doc.push(line(2.0));
        doc.push(line(3.0));

        assert!(doc.remove(1));
        assert_eq!(doc.items(), &[line(1.0), line(3.0)]);
        assert!(doc.change(0, line(9.0)));
        assert!(!doc.change(0, line(9.0)), "no-op changes aren't recorded");
        assert!(!doc.change(5, line(9.0)));
        assert_eq!(doc.items(), &[line(9.0), line(3.0)]);

        assert!(doc.undo());
        assert_eq!(doc.items(), &[line(1.0), line(3.0)]);
        assert!(doc.undo());
        assert_eq!(doc.items(), &[line(1.0), line(2.0), line(3.0)]);
        assert!(doc.redo());
        assert!(doc.redo());
        assert_eq!(doc.items(), &[line(9.0), line(3.0)]);
        assert!(!doc.redo());
    }

    #[test]
    fn dragging_previews_then_records_once() {
        let line = |x| shape(Shape::Line(p(0.0, 0.0), p(x, 0.0)));
        let mut doc = Document::default();
        doc.push(line(1.0));
        let before = doc.items()[0].clone();
        doc.preview(0, line(5.0));
        doc.preview(0, line(8.0));
        let after = doc.items()[0].clone();
        doc.preview(0, before);
        assert!(doc.change(0, after));
        assert!(doc.undo());
        assert_eq!(doc.items(), &[line(1.0)]);
        assert!(doc.undo());
        assert!(doc.is_empty());
        assert!(!doc.can_undo());
    }

    #[test]
    fn numbered_markers_count_up() {
        let mut doc = Document::default();
        assert_eq!(doc.next_number(), 1);
        for _ in 0..3 {
            let n = doc.next_number();
            doc.push(Annotation::begin(Tool::Number, p(0.0, 0.0), Style::default(), n).unwrap());
        }
        assert_eq!(doc.next_number(), 4);
        doc.undo();
        assert_eq!(doc.next_number(), 3);
    }

    #[test]
    fn style_sizes_grow_with_width() {
        let thin = Style {
            width: WIDTHS[0],
            ..Style::default()
        };
        let thick = Style {
            width: WIDTHS[2],
            ..Style::default()
        };
        assert!(thick.text_size() > thin.text_size());
        assert!(thick.marker_radius() > thin.marker_radius());
    }
}
