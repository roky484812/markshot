//! Annotation data: tools, shapes and the undo/redo history.
//!
//! Pure data, no drawing; shared by the region overlay and (later) the editor.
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
}

/// The active tool. `Select` moves and resizes the selection; the rest draw.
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
}

impl Tool {
    pub const ALL: [Tool; 10] = [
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
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select Area",
            Tool::Pen => "Pen",
            Tool::Highlighter => "Highlighter",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Text => "Text",
            Tool::Number => "Numbered Marker",
            Tool::Blur => "Blur",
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
            | Shape::Blur(_, end) => *end = to,
            Shape::Number { at, .. } => *at = to,
            Shape::Text { .. } => {}
        }
    }

    /// Whether the finished shape is worth keeping (not an accidental click).
    pub fn is_meaningful(&self) -> bool {
        match &self.shape {
            Shape::Pen(points) | Shape::Highlighter(points) => !points.is_empty(),
            Shape::Line(a, b) | Shape::Arrow(a, b) => a.distance(*b) >= MIN_SIZE,
            Shape::Rectangle(a, b) | Shape::Ellipse(a, b) | Shape::Blur(a, b) => {
                (a.x - b.x).abs() >= MIN_SIZE && (a.y - b.y).abs() >= MIN_SIZE
            }
            Shape::Text { text, .. } => !text.trim().is_empty(),
            Shape::Number { .. } => true,
        }
    }
}

/// The annotations with an undo/redo history.
#[derive(Debug, Clone, Default)]
pub struct Document {
    items: Vec<Annotation>,
    undone: Vec<Annotation>,
}

impl Document {
    pub fn items(&self) -> &[Annotation] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Add an annotation; this clears the redo history.
    pub fn push(&mut self, annotation: Annotation) {
        self.items.push(annotation);
        self.undone.clear();
    }

    pub fn undo(&mut self) -> bool {
        match self.items.pop() {
            Some(item) => {
                self.undone.push(item);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.undone.pop() {
            Some(item) => {
                self.items.push(item);
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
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
