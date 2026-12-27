//! Measures and draws the strip.

use egui::Color32;
use slothbar_core::layout::{Arrangement, FontFace, FontWeight, GraphStyle, Layout, Metric, Rgb};
use slothbar_theme::tokens::{HIT_TARGET_MIN, radius, space, stroke, text};
use slothbar_theme::{Icon, Palette, font_files};
use vello_cpu::kurbo::Rect;

use super::canvas::{Canvas, Face};
use super::model::{Cell, GraphPoint};

const GRAPH_HEIGHT: f32 = 24.0;
const ARROW: f32 = 12.0;
const ICON: f32 = 16.0;
/// Below this thickness, in points, a taskbar has room for one line of text only.
const TWO_LINES: f32 = 40.0;
/// How far below the middle of a line its baseline is, as a share of the text size.
const BASELINE: f32 = 0.35;

/// How much of each metric to draw. The strip gives up detail in this order when space runs out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Detail {
    /// Everything the layout asks for.
    Graphs,
    /// No graphs.
    Values,
    /// No icons and little space. Labels beside their value shrink to one letter.
    Tight,
}

impl Detail {
    /// From the most detail to the least.
    pub const ALL: [Self; 3] = [Self::Graphs, Self::Values, Self::Tight];
}

/// The side of the strip that faces the screen, where overlays open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BarSide {
    /// For a taskbar at the bottom.
    #[default]
    Top,
    /// For a taskbar at the top.
    Bottom,
    /// For a taskbar at the right.
    Left,
    /// For a taskbar at the left.
    Right,
}

/// How to draw on one particular taskbar, or in the floating widget.
#[derive(Clone, Debug, PartialEq)]
pub struct StripStyle {
    /// Physical pixels per point.
    pub scale: f32,
    /// Thickness of the taskbar in physical pixels: its height, or its width at a screen side.
    pub thickness: i32,
    /// Whether metrics are stacked from top to bottom.
    pub vertical: bool,
    /// Whether every metric stays on one line.
    pub compact: bool,
    /// Space between two metrics in points.
    pub spacing: f32,
    /// Where the bar of an open metric goes.
    pub bar: BarSide,
    /// Colors that match the taskbar.
    pub palette: Palette,
    /// Background opacity from 0 to 1.
    pub opacity: f32,
    /// Whether to draw the floating widget: a solid panel that hangs from a bar.
    pub panel: bool,
}

impl StripStyle {
    /// The style of `layout` on a taskbar. The taskbar's direction decides how metrics stack.
    #[must_use]
    pub fn new(
        layout: &Layout,
        palette: Palette,
        scale: f32,
        thickness: i32,
        bar: BarSide,
    ) -> Self {
        Self {
            scale,
            thickness,
            vertical: matches!(bar, BarSide::Left | BarSide::Right),
            compact: layout.arrangement == Arrangement::Compact,
            spacing: f32::from(layout.spacing),
            bar,
            palette,
            opacity: f32::from(layout.background_opacity) / 100.0,
            panel: false,
        }
    }

    /// The style of `layout` in the floating widget, which has no taskbar to match.
    #[must_use]
    pub fn floating(layout: &Layout, palette: Palette, scale: f32) -> Self {
        let arrangement = layout.floating.arrangement;
        let vertical = arrangement == Arrangement::Vertical;
        let points = match arrangement {
            Arrangement::Horizontal => 48.0,
            Arrangement::Vertical => 84.0,
            Arrangement::Compact => 32.0,
        };
        Self {
            vertical,
            compact: arrangement == Arrangement::Compact,
            opacity: f32::from(layout.floating.opacity) / 100.0,
            panel: true,
            ..Self::new(
                layout,
                palette,
                scale,
                (points * scale).round() as i32,
                BarSide::Top,
            )
        }
    }

    /// What the frame of the floating widget takes at the left, top, right and bottom.
    fn frame(&self) -> [f32; 4] {
        if !self.panel {
            return [0.0; 4];
        }
        let side = (space::XS * self.scale).round();
        [side, (stroke::BAR * self.scale).round() + side, side, side]
    }
}

/// What the user is doing with the strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The metric under the pointer.
    pub hovered: Option<Metric>,
    /// The metric with keyboard focus.
    pub focused: Option<Metric>,
    /// The metric whose overlay is open.
    pub open: Option<Metric>,
}

/// A finished picture of one group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    /// Width in physical pixels.
    pub width: i32,
    /// Height in physical pixels.
    pub height: i32,
    /// Premultiplied RGBA, row by row. Every pixel has some opacity, so that the whole area
    /// receives clicks on systems that let transparent pixels through.
    pub pixels: Vec<u8>,
    /// The clickable area of each metric: x, y, width and height within the picture.
    pub targets: Vec<(Metric, [i32; 4])>,
}

/// One metric's position within a group, in physical pixels.
struct Slot {
    cell: usize,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// A typeface and a size in points.
#[derive(Clone, Copy)]
struct Font {
    file: FontFile,
    size: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontFile {
    Condensed,
    CondensedStrong,
    Sans,
    SansStrong,
}

const LABEL: Font = Font {
    file: FontFile::Condensed,
    size: text::CAPTION,
};
const UNIT: Font = Font {
    file: FontFile::Condensed,
    size: text::TABLE,
};

fn value_font(cell: &Cell) -> Font {
    Font {
        file: match (cell.item.font, cell.item.font_weight) {
            (FontFace::Condensed, FontWeight::Regular) => FontFile::Condensed,
            (FontFace::Condensed, FontWeight::Strong) => FontFile::CondensedStrong,
            (FontFace::Sans, FontWeight::Regular) => FontFile::Sans,
            (FontFace::Sans, FontWeight::Strong) => FontFile::SansStrong,
        },
        size: f32::from(cell.item.font_size),
    }
}

/// Measures and draws groups of cells. Keeps fonts and buffers between frames.
pub struct StripRenderer {
    faces: Vec<(FontFile, Face)>,
    canvas: Canvas,
}

impl Default for StripRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl StripRenderer {
    /// Creates a renderer. Fonts are read when first used.
    #[must_use]
    pub fn new() -> Self {
        Self {
            faces: Vec::new(),
            canvas: Canvas::new(),
        }
    }

    /// The length of a group along the taskbar in physical pixels.
    pub fn length(&mut self, cells: &[Cell], detail: Detail, style: &StripStyle) -> i32 {
        self.arrange(cells, detail, style).1
    }

    /// Draws a group.
    pub fn draw(
        &mut self,
        cells: &[Cell],
        detail: Detail,
        style: &StripStyle,
        interaction: Interaction,
    ) -> Drawing {
        let (mut slots, length) = self.arrange(cells, detail, style);
        let [left, top, right, bottom] = style.frame();
        for slot in &mut slots {
            slot.x += left;
            slot.y += top;
        }
        let (width, height) = if style.vertical {
            (style.thickness, length)
        } else {
            (length, style.thickness)
        };
        let (width, height) = (
            width + (left + right) as i32,
            height + (top + bottom) as i32,
        );
        let clamp = |size: i32| u16::try_from(size.max(1)).unwrap_or(u16::MAX);
        let (width, height) = (clamp(width), clamp(height));

        self.canvas.begin(width, height);
        let whole = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let opacity = (style.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        // One step above transparent is invisible and still receives clicks.
        let backdrop = with_alpha(style.palette.window, opacity.max(1));
        if style.panel {
            self.panel(whole, style, opacity);
        } else {
            self.canvas.rect(whole, 0.0, backdrop);
        }
        for slot in &slots {
            self.slot(slot, &cells[slot.cell], detail, style, interaction);
        }

        let mut pixels = vec![0; usize::from(width) * usize::from(height) * 4];
        self.canvas.finish(&mut pixels);
        Drawing {
            width: i32::from(width),
            height: i32::from(height),
            pixels,
            targets: slots
                .iter()
                .map(|slot| (cells[slot.cell].item.metric, slot.area()))
                .collect(),
        }
    }

    /// Every surface of SlothBar hangs from one bar.
    fn panel(&mut self, whole: Rect, style: &StripStyle, opacity: u8) {
        let line = (stroke::HAIRLINE * style.scale).round().max(1.0);
        let palette = &style.palette;
        self.canvas
            .rect(whole, 0.0, with_alpha(palette.panel, opacity));
        let inside = whole.inset(-f64::from(line) / 2.0);
        self.canvas
            .outline(inside, 0.0, line, palette.border_strong);
        let height = f64::from((stroke::BAR * style.scale).round());
        let bar = Rect::new(0.0, 0.0, whole.x1, height);
        self.canvas.rect(bar, 0.0, palette.accent);
    }

    fn face(&mut self, font: Font, style: &StripStyle) -> &mut Face {
        let index = self.face_index(font, style);
        &mut self.faces[index].1
    }

    fn face_index(&mut self, font: Font, style: &StripStyle) -> usize {
        // Whole pixels keep hinted stems sharp at every scale.
        let pixels = (font.size * style.scale).round().max(1.0);
        let known = self
            .faces
            .iter()
            .position(|(file, face)| *file == font.file && face.size() == pixels);
        known.unwrap_or_else(|| {
            let bytes = match font.file {
                FontFile::Condensed => font_files::CONDENSED,
                FontFile::CondensedStrong => font_files::CONDENSED_SEMIBOLD,
                FontFile::Sans => font_files::SANS,
                FontFile::SansStrong => font_files::SANS_MEDIUM,
            };
            // A strip uses a handful of sizes. Forget old ones after moving between displays.
            if self.faces.len() >= 16 {
                self.faces.clear();
            }
            self.faces.push((font.file, Face::new(bytes, pixels)));
            self.faces.len() - 1
        })
    }

    fn width(&mut self, font: Font, words: &str, style: &StripStyle) -> f32 {
        self.face(font, style).width(words)
    }

    /// Positions every cell and returns the group's length.
    fn arrange(&mut self, cells: &[Cell], detail: Detail, style: &StripStyle) -> (Vec<Slot>, i32) {
        let thickness = style.thickness as f32;
        let mut slots = Vec::with_capacity(cells.len());
        let mut at = 0.0;
        let mut rest = 0..cells.len();
        while let Some(index) = rest.next() {
            let cell = &cells[index];
            if style.vertical {
                let height = self.vertical_height(cell, detail, style);
                slots.push(Slot {
                    cell: index,
                    x: 0.0,
                    y: at,
                    width: thickness,
                    height,
                });
                at += height;
            } else if stacks(&cells[index..], style) {
                rest.next();
                let width = (self.horizontal_width(cell, detail, style))
                    .max(self.horizontal_width(&cells[index + 1], detail, style));
                for row in 0..2 {
                    slots.push(Slot {
                        cell: index + row,
                        x: at,
                        y: row as f32 * (thickness / 2.0),
                        width,
                        height: thickness / 2.0,
                    });
                }
                at += width;
            } else {
                let width = self.horizontal_width(cell, detail, style);
                slots.push(Slot {
                    cell: index,
                    x: at,
                    y: 0.0,
                    width,
                    height: thickness,
                });
                at += width;
            }
        }
        (slots, at.ceil() as i32)
    }

    fn value_width(&mut self, cell: &Cell, style: &StripStyle) -> f32 {
        let face = self.face(value_font(cell), style);
        face.width(&cell.value).max(face.width(&cell.widest.0))
    }

    /// Number, space and unit, or zero if the user hid them.
    fn reading_width(&mut self, cell: &Cell, style: &StripStyle) -> f32 {
        if !shows_value(cell) {
            return 0.0;
        }
        let shown = (cell.unit.as_deref()).map_or(0.0, |unit| self.width(UNIT, unit, style));
        let widest = (cell.widest.1).map_or(0.0, |unit| self.width(UNIT, unit, style));
        let unit = shown.max(widest);
        let gap = if unit > 0.0 { space::XS } else { 0.0 };
        self.value_width(cell, style) + gap * style.scale + unit
    }

    fn horizontal_width(&mut self, cell: &Cell, detail: Detail, style: &StripStyle) -> f32 {
        let scale = style.scale;
        let reading = self.reading_width(cell, style);
        let label = label(cell, detail, style).map_or(0.0, |label| self.width(LABEL, label, style));
        let words = if label > 0.0 && one_line(cell, style) {
            label + space::XS * scale + reading
        } else {
            label.max(reading)
        };
        let mut width = padding(detail, style) * 2.0 * scale + words;
        if let Some((_, size)) = icon(cell, detail) {
            width += (size + space::XS) * scale;
        }
        if shows_graph(cell, detail, style) {
            width += (f32::from(cell.item.graph_width) + space::MD) * scale;
        }
        width.max(HIT_TARGET_MIN * scale)
    }

    fn vertical_height(&mut self, cell: &Cell, detail: Detail, style: &StripStyle) -> f32 {
        let mut height = padding(detail, style) * 2.0;
        if let Some((_, size)) = icon(cell, detail).filter(|_| !is_rate(cell.item.metric)) {
            height += size + 2.0;
        }
        if heading(cell, detail, style) {
            height += LABEL.size + 3.0;
        }
        if shows_value(cell) {
            height += value_font(cell).size + 2.0;
            if cell.unit.is_some() && !is_rate(cell.item.metric) {
                height += LABEL.size + 3.0;
            }
        }
        if shows_graph(cell, detail, style) {
            height += GRAPH_HEIGHT;
        }
        // Smaller targets are hard to click.
        height.max(HIT_TARGET_MIN) * style.scale
    }

    fn slot(
        &mut self,
        slot: &Slot,
        cell: &Cell,
        detail: Detail,
        style: &StripStyle,
        interaction: Interaction,
    ) {
        let palette = &style.palette;
        let scale = style.scale;
        let [x, y, width, height] = slot.area().map(f64::from);
        let area = Rect::new(x, y, x + width, y + height);
        let is = |metric: Option<Metric>| metric == Some(cell.item.metric);
        if is(interaction.open) {
            self.canvas.rect(area, 0.0, palette.selected);
            self.canvas
                .rect(bar(area, style), 0.0, color(cell, palette));
        } else if is(interaction.hovered) {
            self.canvas
                .rect(area, radius::CONTROL * scale, palette.hover);
        }
        if is(interaction.focused) {
            let width = stroke::FOCUS * scale;
            let inside = area.inset(-f64::from(width) / 2.0);
            self.canvas
                .outline(inside, radius::CONTROL * scale, width, palette.focus);
        }
        if style.vertical {
            self.vertical(slot, cell, detail, style);
        } else {
            self.horizontal(slot, cell, detail, style);
        }
    }

    fn horizontal(&mut self, slot: &Slot, cell: &Cell, detail: Detail, style: &StripStyle) {
        let scale = style.scale;
        let secondary = style.palette.text_secondary;
        let value = value_font(cell);
        let middle = slot.y + slot.height / 2.0;
        let centered = middle + value.size * scale * BASELINE;
        let mut x = slot.x + padding(detail, style) * scale;
        if let Some((icon, size)) = icon(cell, detail) {
            self.icon(icon, size, x, middle, color(cell, &style.palette), style);
            x += (size + space::XS) * scale;
        }

        let label = label(cell, detail, style);
        if one_line(cell, style) || label.is_none() || !shows_value(cell) {
            if let Some(label) = label {
                let end = self.write(LABEL, label, x, centered, secondary, style);
                x = end + space::XS * scale;
            }
            if is_rate(cell.item.metric) {
                // Two stacked rates line up at the end of their numbers.
                let width = self.width(value, &cell.value, style);
                x += self.value_width(cell, style) - width;
            }
            self.reading(cell, x, centered, style);
        } else if let Some(label) = label {
            // Two lines, balanced around the middle: label above, value below.
            let block = (LABEL.size + 3.0 + value.size) * scale;
            let top = middle - block / 2.0;
            let label_baseline = top + LABEL.size * scale * 0.9;
            self.write(LABEL, label, x, label_baseline, secondary, style);
            self.reading(cell, x, top + block - 1.0 * scale, style);
        }

        if shows_graph(cell, detail, style) {
            let width = f32::from(cell.item.graph_width) * scale;
            let height = GRAPH_HEIGHT * scale;
            let left = slot.x + slot.width - padding(detail, style) * scale - width;
            self.graph(cell, (left, middle - height / 2.0, width, height), style);
        }
    }

    fn vertical(&mut self, slot: &Slot, cell: &Cell, detail: Detail, style: &StripStyle) {
        let scale = style.scale;
        let secondary = style.palette.text_secondary;
        let accent = color(cell, &style.palette);
        let center = slot.x + slot.width / 2.0;
        let mut y = slot.y + padding(detail, style) * scale;
        let picture = icon(cell, detail);
        if is_rate(cell.item.metric) {
            // The unit moves up beside the arrow, because a side taskbar is narrow.
            let unit = cell.unit.as_deref().unwrap_or_default();
            let width = (ARROW + space::HAIR) * scale + self.width(LABEL, unit, style);
            let left = center - width / 2.0;
            y += LABEL.size * scale;
            if let Some((icon, size)) = picture {
                self.icon(icon, size, left, y - 4.0 * scale, accent, style);
            }
            let x = left + (ARROW + space::HAIR) * scale;
            self.write(LABEL, unit, x, y, secondary, style);
            y += 3.0 * scale;
        } else {
            if let Some((icon, size)) = picture {
                let half = size * scale / 2.0;
                self.icon(icon, size, center - half, y + half, accent, style);
                y += (size + 2.0) * scale;
            }
            if let Some(label) = label(cell, detail, style) {
                y += LABEL.size * scale;
                self.centered(LABEL, label, center, y, secondary, style);
                y += 3.0 * scale;
            }
        }
        if shows_value(cell) {
            let font = value_font(cell);
            y += font.size * scale;
            self.centered(
                font,
                &cell.value,
                center,
                y,
                value_color(cell, style),
                style,
            );
            y += 2.0 * scale;
            if let Some(unit) = cell.unit.as_deref().filter(|_| !is_rate(cell.item.metric)) {
                y += LABEL.size * scale;
                self.centered(LABEL, unit, center, y, secondary, style);
                y += 3.0 * scale;
            }
        }
        if shows_graph(cell, detail, style) {
            let width = (f32::from(cell.item.graph_width) * scale)
                .min(slot.width - space::XS * 2.0 * scale)
                .max(1.0);
            let height = (GRAPH_HEIGHT - 4.0) * scale;
            self.graph(
                cell,
                (center - width / 2.0, y + 2.0 * scale, width, height),
                style,
            );
        }
    }

    /// Number and unit, starting at `x`.
    fn reading(&mut self, cell: &Cell, x: f32, baseline: f32, style: &StripStyle) {
        if !shows_value(cell) {
            return;
        }
        let ink = value_color(cell, style);
        let end = self.write(value_font(cell), &cell.value, x, baseline, ink, style);
        if let Some(unit) = &cell.unit {
            let x = end + space::XS * style.scale;
            self.write(UNIT, unit, x, baseline, style.palette.text_secondary, style);
        }
    }

    fn centered(
        &mut self,
        font: Font,
        words: &str,
        center: f32,
        baseline: f32,
        color: Color32,
        style: &StripStyle,
    ) {
        let x = center - self.width(font, words, style) / 2.0;
        self.write(font, words, x, baseline, color, style);
    }

    /// Draws text and returns its right end.
    fn write(
        &mut self,
        font: Font,
        words: &str,
        x: f32,
        baseline: f32,
        color: Color32,
        style: &StripStyle,
    ) -> f32 {
        let index = self.face_index(font, style);
        let face = &mut self.faces[index].1;
        self.canvas.text(face, words, x, baseline, color)
    }

    fn icon(
        &mut self,
        icon: Icon,
        size: f32,
        left: f32,
        middle: f32,
        color: Color32,
        style: &StripStyle,
    ) {
        let grid = size * style.scale / 16.0;
        let top = middle - size * style.scale / 2.0;
        for points in icon.strokes() {
            let points: Vec<_> = points
                .iter()
                .map(|point| (left + point[0] * grid, top + point[1] * grid))
                .collect();
            self.canvas.line(&points, stroke::LINE * style.scale, color);
        }
    }

    fn graph(&mut self, cell: &Cell, area: (f32, f32, f32, f32), style: &StripStyle) {
        let points = cell.graph.as_deref().unwrap_or_default();
        let (x, y, width, height) = area;
        let hairline = (stroke::HAIRLINE * style.scale).round().max(1.0);
        let bottom = (y + height).round();
        let line_width = stroke::LINE * style.scale;
        // Keep the whole line width inside the graph.
        let floor = bottom - hairline - line_width / 2.0;
        let room = height - hairline - line_width;
        let color = color(cell, &style.palette);
        for run in points.chunk_by(|_, next| !next.breaks) {
            let line: Vec<_> = run
                .iter()
                .map(|point| (x + point.x * width, floor - point.y * room))
                .collect();
            match cell.item.graph_style {
                GraphStyle::Bars => self.bars(run, area, bottom - hairline, color, style),
                GraphStyle::Line => self.line(line, line_width, color),
                GraphStyle::Area => {
                    if let (Some(first), Some(last)) = (line.first(), line.last()) {
                        let mut wash = line.clone();
                        wash.extend([(last.0, bottom), (first.0, bottom)]);
                        self.canvas.polygon(&wash, with_alpha(color, 38));
                    }
                    self.line(line, line_width, color);
                }
            }
        }
        let base = Rect::new(
            f64::from(x.round()),
            f64::from(bottom - hairline),
            f64::from((x + width).round()),
            f64::from(bottom),
        );
        self.canvas.rect(base, 0.0, style.palette.border_strong);
    }

    fn line(&mut self, mut points: Vec<(f32, f32)>, width: f32, color: Color32) {
        // A single sample still leaves a dot.
        if let [(x, y)] = points[..] {
            points.push((x + 0.1, y));
        }
        self.canvas.line(&points, width, color);
    }

    /// One bar per step of three points, showing the highest value in it.
    fn bars(
        &mut self,
        run: &[GraphPoint],
        (x, _, width, height): (f32, f32, f32, f32),
        floor: f32,
        color: Color32,
        style: &StripStyle,
    ) {
        let step = 3.0 * style.scale;
        let slots = (width / step).floor().max(1.0);
        let slot = |point: &GraphPoint| (point.x * slots).min(slots - 1.0).floor();
        for bar in run.chunk_by(|a, b| slot(a) == slot(b)) {
            let top = bar.iter().map(|point| point.y).fold(0.0, f32::max);
            let left = x + slot(&bar[0]) * step;
            let rect = Rect::new(
                f64::from(left),
                f64::from(floor - (top * height).max(style.scale)),
                f64::from(left + step - style.scale),
                f64::from(floor),
            );
            self.canvas.rect(rect, 0.0, color);
        }
    }
}

impl Slot {
    /// The clickable area in whole pixels.
    fn area(&self) -> [i32; 4] {
        let (left, top) = (self.x.round(), self.y.round());
        let (right, bottom) = (
            (self.x + self.width).round(),
            (self.y + self.height).round(),
        );
        [left, top, right - left, bottom - top].map(|value| value as i32)
    }
}

/// Whether the next two cells are the two transfer rates and can share a column.
fn stacks(cells: &[Cell], style: &StripStyle) -> bool {
    match cells {
        [first, second, ..] => {
            is_rate(first.item.metric)
                && is_rate(second.item.metric)
                && !style.compact
                && !first.item.graph
                && !second.item.graph
                && is_thick(style)
        }
        _ => false,
    }
}

fn is_thick(style: &StripStyle) -> bool {
    style.thickness as f32 >= TWO_LINES * style.scale
}

const fn is_rate(metric: Metric) -> bool {
    matches!(metric, Metric::Download | Metric::Upload)
}

/// Whether to show the number. A cell with nothing else to show always has it.
const fn shows_value(cell: &Cell) -> bool {
    let item = &cell.item;
    item.value || !(item.label || item.icon || item.graph)
}

/// Whether the graph fits and is wanted. A cell that shows only a graph keeps it.
fn shows_graph(cell: &Cell, detail: Detail, style: &StripStyle) -> bool {
    cell.graph.is_some()
        && (detail == Detail::Graphs || !shows_value(cell))
        && (style.vertical || is_thick(style))
}

fn one_line(cell: &Cell, style: &StripStyle) -> bool {
    !style.vertical && (style.compact || !is_thick(style) || is_rate(cell.item.metric))
}

/// Whether a vertical cell has a line above its value.
fn heading(cell: &Cell, detail: Detail, style: &StripStyle) -> bool {
    is_rate(cell.item.metric) || label(cell, detail, style).is_some()
}

/// The label to draw. Transfer rates have an arrow instead.
fn label(cell: &Cell, detail: Detail, style: &StripStyle) -> Option<&'static str> {
    let label = cell.label().filter(|_| !is_rate(cell.item.metric))?;
    if detail == Detail::Tight && one_line(cell, style) {
        label.get(..1)
    } else {
        Some(label)
    }
}

/// The icon and its size in points. The arrow of a transfer rate cannot be turned off, because
/// nothing else tells the two apart.
fn icon(cell: &Cell, detail: Detail) -> Option<(Icon, f32)> {
    let icon = match cell.item.metric {
        Metric::Download => return Some((Icon::Down, ARROW)),
        Metric::Upload => return Some((Icon::Up, ARROW)),
        Metric::Cpu => Icon::Cpu,
        Metric::Gpu => Icon::Gpu,
        Metric::Memory => Icon::Ram,
        Metric::Disk => Icon::Disk,
        Metric::Temperature => Icon::Temperature,
        Metric::Battery => Icon::Battery,
        Metric::Latency => Icon::SpeedTest,
        Metric::Quota => Icon::Wifi,
        Metric::Clock => Icon::History,
    };
    if cell.item.icon && detail != Detail::Tight {
        Some((icon, ICON))
    } else {
        None
    }
}

/// Space at each end of a cell, in points.
fn padding(detail: Detail, style: &StripStyle) -> f32 {
    let spacing = if detail == Detail::Tight {
        0.0
    } else {
        style.spacing
    };
    if style.vertical {
        space::HAIR + spacing / 4.0
    } else {
        space::XS + spacing / 2.0
    }
}

fn color(cell: &Cell, palette: &Palette) -> Color32 {
    if let Some(Rgb([red, green, blue])) = cell.item.color {
        return Color32::from_rgb(red, green, blue);
    }
    match cell.item.metric {
        Metric::Cpu | Metric::Temperature => palette.cpu,
        Metric::Gpu => palette.gpu,
        Metric::Memory => palette.ram,
        Metric::Download => palette.down,
        Metric::Upload => palette.up,
        Metric::Disk => palette.disk,
        Metric::Battery | Metric::Latency | Metric::Quota | Metric::Clock => palette.accent,
    }
}

const fn value_color(cell: &Cell, style: &StripStyle) -> Color32 {
    if cell.available {
        style.palette.text
    } else {
        style.palette.text_secondary
    }
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

fn bar(area: Rect, style: &StripStyle) -> Rect {
    let size = f64::from((stroke::BAR * style.scale).round());
    let mut bar = area;
    match style.bar {
        BarSide::Top => bar.y1 = area.y0 + size,
        BarSide::Bottom => bar.y0 = area.y1 - size,
        BarSide::Left => bar.x1 = area.x0 + size,
        BarSide::Right => bar.x0 = area.x1 - size,
    }
    bar
}
