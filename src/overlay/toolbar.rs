//! The marker toolbar: tools, colour and width, undo and redo.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gdk;

use crate::annotate::model::{PALETTE, Style, Tool, WIDTHS};
use crate::i18n::{fill, tr};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolbarEvent {
    Tool(Tool),
    Color(gdk::RGBA),
    Width(f64),
    Undo,
    Redo,
}

pub struct Toolbar {
    pub root: gtk::Box,
    tools: Vec<(Tool, gtk::ToggleButton)>,
    widths: Vec<(f64, gtk::ToggleButton)>,
    undo: gtk::Button,
    redo: gtk::Button,
    swatch: gtk::DrawingArea,
    color: Rc<Cell<gdk::RGBA>>,
    /// Set while `sync` updates the buttons, so their signals are ignored.
    syncing: Rc<Cell<bool>>,
}

impl Toolbar {
    pub fn new(on_event: impl Fn(ToolbarEvent) + 'static) -> Self {
        let on_event: Rc<dyn Fn(ToolbarEvent)> = Rc::new(on_event);
        let syncing = Rc::new(Cell::new(false));
        let emit = {
            let syncing = Rc::clone(&syncing);
            move |event: ToolbarEvent| {
                if !syncing.get() {
                    on_event(event);
                }
            }
        };
        let emit: Rc<dyn Fn(ToolbarEvent)> = Rc::new(emit);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(2)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .css_classes(["markshot-action-bar", "markshot-toolbar"])
            .visible(false)
            .build();

        // Tools (a radio group).
        let mut tools = Vec::new();
        let mut group: Option<gtk::ToggleButton> = None;
        for tool in Tool::ALL {
            let button = gtk::ToggleButton::builder()
                .icon_name(tool.icon_name())
                .tooltip_text(format!("{} ({})", tr(tool.label()), tool.key()))
                .focusable(false)
                .focus_on_click(false)
                .css_classes(["flat"])
                .build();
            button.set_group(group.as_ref());
            group.get_or_insert_with(|| button.clone());
            let emit = Rc::clone(&emit);
            button.connect_toggled(move |b| {
                if b.is_active() {
                    emit(ToolbarEvent::Tool(tool));
                }
            });
            root.append(&button);
            if tool == Tool::Select {
                root.append(&separator());
            }
            tools.push((tool, button));
        }
        root.append(&separator());

        // Colour and width popover.
        let color = Rc::new(Cell::new(Style::default().color));
        let swatch = color_swatch(Rc::clone(&color), 18);
        let style_button = gtk::MenuButton::builder()
            .child(&swatch)
            .tooltip_text(tr("Colour and width"))
            .focusable(false)
            .focus_on_click(false)
            .css_classes(["flat"])
            .build();
        let popover = gtk::Popover::new();
        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        for (i, rgba) in PALETTE.into_iter().enumerate() {
            let button = gtk::Button::builder()
                .child(&color_swatch(Rc::new(Cell::new(rgba)), 22))
                .focusable(false)
                .css_classes(["flat", "markshot-swatch"])
                .build();
            let emit = Rc::clone(&emit);
            let popover = popover.downgrade();
            button.connect_clicked(move |_| {
                emit(ToolbarEvent::Color(rgba));
                if let Some(p) = popover.upgrade() {
                    p.popdown();
                }
            });
            grid.attach(&button, (i % 4) as i32, (i / 4) as i32, 1, 1);
        }
        let mut widths = Vec::new();
        let width_row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(4)
            .homogeneous(true)
            .build();
        let mut width_group: Option<gtk::ToggleButton> = None;
        for width in WIDTHS {
            let button = gtk::ToggleButton::builder()
                .child(&width_sample(width))
                .tooltip_text(fill(&tr("Width {} px"), &[&width.to_string()]))
                .focusable(false)
                .css_classes(["flat"])
                .build();
            button.set_group(width_group.as_ref());
            width_group.get_or_insert_with(|| button.clone());
            let emit = Rc::clone(&emit);
            button.connect_toggled(move |b| {
                if b.is_active() {
                    emit(ToolbarEvent::Width(width));
                }
            });
            width_row.append(&button);
            widths.push((width, button));
        }
        grid.attach(&width_row, 0, 2, 4, 1);
        popover.set_child(Some(&grid));
        style_button.set_popover(Some(&popover));
        root.append(&style_button);
        root.append(&separator());

        let action = |icon: &str, tooltip: &str, event: ToolbarEvent| {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(tooltip)
                .focusable(false)
                .focus_on_click(false)
                .sensitive(false)
                .css_classes(["flat"])
                .build();
            let emit = Rc::clone(&emit);
            button.connect_clicked(move |_| emit(event));
            root.append(&button);
            button
        };
        let undo = action(
            "edit-undo-symbolic",
            tr("Undo (Ctrl+Z)").as_str(),
            ToolbarEvent::Undo,
        );
        let redo = action(
            "edit-redo-symbolic",
            tr("Redo (Ctrl+Shift+Z)").as_str(),
            ToolbarEvent::Redo,
        );

        Self {
            root,
            tools,
            widths,
            undo,
            redo,
            swatch,
            color,
            syncing,
        }
    }

    /// Show the current state without emitting events.
    pub fn sync(&self, tool: Tool, style: &Style, can_undo: bool, can_redo: bool) {
        self.syncing.set(true);
        for (t, button) in &self.tools {
            if *t == tool && !button.is_active() {
                button.set_active(true);
            }
        }
        for (w, button) in &self.widths {
            if (*w - style.width).abs() < f64::EPSILON && !button.is_active() {
                button.set_active(true);
            }
        }
        if self.color.get() != style.color {
            self.color.set(style.color);
            self.swatch.queue_draw();
        }
        self.undo.set_sensitive(can_undo);
        self.redo.set_sensitive(can_redo);
        self.syncing.set(false);
    }
}

fn separator() -> gtk::Separator {
    gtk::Separator::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_start(3)
        .margin_end(3)
        .margin_top(6)
        .margin_bottom(6)
        .build()
}

/// A round colour sample.
fn color_swatch(color: Rc<Cell<gdk::RGBA>>, size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .build();
    area.set_draw_func(move |_, cr, w, h| {
        let c = color.get();
        let r = f64::from(w.min(h)) / 2.0 - 1.0;
        cr.arc(
            f64::from(w) / 2.0,
            f64::from(h) / 2.0,
            r,
            0.0,
            std::f64::consts::TAU,
        );
        cr.set_source_rgba(
            f64::from(c.red()),
            f64::from(c.green()),
            f64::from(c.blue()),
            1.0,
        );
        let _ = cr.fill_preserve();
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.8);
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    });
    area
}

/// A short line drawn at `width`, for the width buttons.
fn width_sample(width: f64) -> gtk::Widget {
    let area = gtk::DrawingArea::builder()
        .content_width(28)
        .content_height(18)
        .build();
    area.set_draw_func(move |area, cr, w, h| {
        let fg = area.color();
        cr.set_source_rgba(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
            1.0,
        );
        cr.set_line_width(width);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.move_to(4.0 + width / 2.0, f64::from(h) / 2.0);
        cr.line_to(f64::from(w) - 4.0 - width / 2.0, f64::from(h) / 2.0);
        let _ = cr.stroke();
    });
    area.upcast()
}
