//! Drawing shared by the overlays and the inspector.

use std::sync::Arc;
use std::time::Duration;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, CornerRadius, FontId, Galley, Pos2, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use slothbar_core::units::UnitFormat;
use slothbar_theme::tokens::{HIT_TARGET_MIN, icon as icon_size, radius, space, stroke, text};
use slothbar_theme::{Icon, Palette, data_font, focus_ring, icon, ui_font, ui_medium};

/// A surface that is filled from top to bottom.
pub(crate) struct Canvas<'a> {
    pub ui: &'a mut Ui,
    pub p: &'static Palette,
    /// The whole surface.
    pub rect: Rect,
    /// Where the next part starts.
    pub y: f32,
}

impl Canvas<'_> {
    pub fn left(&self) -> f32 {
        self.rect.left() + space::LG
    }

    pub fn right(&self) -> f32 {
        self.rect.right() - space::LG
    }

    pub fn text(
        &self,
        at: Pos2,
        align: Align2,
        text: impl Into<String>,
        font: FontId,
        color: Color32,
    ) -> Rect {
        self.ui.painter().text(at, align, text.into(), font, color)
    }

    /// Text that ends in an ellipsis if it is wider than `width`.
    pub fn clipped(
        &self,
        left_center: Pos2,
        width: f32,
        text: &str,
        font: FontId,
        color: Color32,
    ) -> Rect {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
        let galley = self.ui.painter().layout_job(job);
        let at = pos2(left_center.x, left_center.y - galley.size().y / 2.0);
        let rect = Rect::from_min_size(at, galley.size());
        self.ui.painter().galley(at, galley, color);
        rect
    }

    pub fn width_of(&self, text: &str, font: FontId) -> f32 {
        self.ui
            .painter()
            .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
            .size()
            .x
    }

    /// Makes painted text readable by assistive technology and gives it a tooltip.
    pub fn describe(
        &self,
        rect: Rect,
        id: impl std::hash::Hash + std::fmt::Debug,
        description: &str,
    ) -> Response {
        let response = self
            .ui
            .interact(rect, self.ui.scope_id().with(id), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, description));
        response
    }

    pub fn rule(&self, y: f32, color: Color32) {
        self.ui.painter().hline(
            self.rect.x_range(),
            y.round() + 0.5,
            Stroke::new(stroke::HAIRLINE, color),
        );
    }

    /// A square button that shows only an icon. `on` marks a switch that is turned on.
    pub fn icon_button(&self, rect: Rect, image: Icon, name: &str, on: Option<bool>) -> Response {
        let response = self.button_base(rect, name, on);
        let color = if on == Some(true) || response.hovered() {
            self.p.text
        } else {
            self.p.text_secondary
        };
        let size = icon_size::REGULAR;
        icon(
            self.ui.painter(),
            image,
            rect.center() - vec2(size, size) / 2.0,
            size,
            color,
        );
        response.on_hover_text(name)
    }

    /// Paints the hover, focus and selected states, and names the button.
    pub fn button_base(&self, rect: Rect, name: &str, on: Option<bool>) -> Response {
        self.button_with_id(("button", name), rect, name, on)
    }

    /// The same for a button whose name can change while the pointer is on it.
    pub fn button_with_id(
        &self,
        id: impl std::hash::Hash + std::fmt::Debug,
        rect: Rect,
        name: &str,
        on: Option<bool>,
    ) -> Response {
        let id = self.ui.scope_id().with(id);
        // Without sensing drags, a drag from a button in the title row would move the window.
        let response = self.ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| match on {
            Some(on) => WidgetInfo::selected(Role::Button, true, on, name),
            None => WidgetInfo::labeled(Role::Button, true, name),
        });
        let painter = self.ui.painter();
        if on == Some(true) {
            painter.rect_filled(rect, radius::CONTROL, self.p.selected);
        } else if response.hovered() {
            painter.rect_filled(rect, radius::CONTROL, self.p.hover);
        }
        if response.has_focus() {
            focus_ring(painter, rect, self.p);
        }
        response
    }

    /// An outlined button as wide as its text, with its left center at `at`.
    pub fn text_button(&self, at: Pos2, label: &str) -> Response {
        let galley = self.galley(label, ui_medium(text::BODY), self.p.text);
        let size = vec2(galley.size().x + 2.0 * space::LG, HIT_TARGET_MIN + 2.0);
        let rect = Rect::from_min_size(pos2(at.x, at.y - size.y / 2.0), size);
        let response = self.button_base(rect, label, None);
        let painter = self.ui.painter();
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius::CONTROL as u8),
            Stroke::new(stroke::HAIRLINE, self.p.border_strong),
            StrokeKind::Inside,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, self.p.text);
        response
    }

    /// A text link whose right center is at `at`.
    pub fn link(&self, at: Pos2, label: &str) -> Response {
        let galley = self.galley(label, data_font(text::CAPTION), self.p.accent);
        let rect = Rect::from_min_size(
            pos2(at.x - galley.size().x, at.y - HIT_TARGET_MIN / 2.0),
            vec2(galley.size().x, HIT_TARGET_MIN),
        );
        let response = self
            .button_base(rect.expand2(vec2(space::XS, 0.0)), label, None)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        self.ui
            .painter()
            .galley(rect.center() - galley.size() / 2.0, galley, self.p.accent);
        response
    }

    pub fn galley(&self, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
        self.ui
            .painter()
            .layout_no_wrap(text.to_owned(), font, color)
    }

    /// A message with the one main action of a surface, and a short explanation below both.
    pub fn offer(
        &mut self,
        level: Level,
        title: &str,
        action: &str,
        explanation: &str,
    ) -> Response {
        let galley = self.galley(action, ui_medium(text::BODY), self.p.on_accent);
        let size = vec2(galley.size().x + 2.0 * space::MD, HIT_TARGET_MIN + 2.0);
        let rect = Rect::from_min_size(pos2(self.right() - size.x, self.y), size);
        let response = self
            .button_base(rect, action, None)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let painter = self.ui.painter();
        painter.rect_filled(rect, radius::CONTROL, self.p.accent);
        painter.galley(
            rect.center() - galley.size() / 2.0,
            galley,
            self.p.on_accent,
        );
        if response.has_focus() {
            focus_ring(painter, rect, self.p);
        }

        let center = rect.center().y;
        icon(
            painter,
            level.icon(),
            pos2(self.left(), center - 7.0),
            14.0,
            level.color(self.p),
        );
        let left = self.left() + 20.0;
        self.clipped(
            pos2(left, center),
            rect.left() - space::SM - left,
            title,
            ui_medium(text::BODY),
            self.p.text,
        );
        let top = rect.bottom() + space::XS;
        let galley = self.ui.painter().layout(
            explanation.to_owned(),
            data_font(text::TABLE),
            self.p.text_secondary,
            self.right() - self.left(),
        );
        let bottom = top + galley.size().y;
        self.ui
            .painter()
            .galley(pos2(self.left(), top), galley, self.p.text_secondary);
        let area = Rect::from_min_max(pos2(self.left(), self.y), pos2(rect.left(), bottom));
        self.describe(area, ("offer", title), &format!("{title}. {explanation}"));
        self.y = bottom + space::SM;
        response
    }

    /// A one-line message with an icon, such as a warning about old data.
    pub fn notice_line(&mut self, notice: &Notice) {
        let center = self.y + 10.0;
        icon(
            self.ui.painter(),
            notice.level.icon(),
            pos2(self.left(), center - 7.0),
            14.0,
            notice.level.color(self.p),
        );
        let left = self.left() + 20.0;
        let row = Rect::from_min_max(pos2(self.left(), self.y), pos2(self.right(), self.y + 20.0));
        self.clipped(
            pos2(left, center),
            self.right() - left,
            &notice.title,
            data_font(text::TABLE),
            self.p.text,
        );
        let full = notice.full_text();
        self.describe(row, ("notice", &notice.title), &full)
            .on_hover_text(full);
        self.y += 24.0;
    }

    /// A message with an explanation, for a surface or table that has nothing else to show.
    pub fn notice_block(&mut self, notice: &Notice) {
        let top = self.y;
        icon(
            self.ui.painter(),
            notice.level.icon(),
            pos2(self.left(), top + 1.0),
            icon_size::REGULAR,
            notice.level.color(self.p),
        );
        let left = self.left() + 25.0;
        let width = (self.right() - left).max(40.0);
        for (text, font, color) in [
            (Some(&notice.title), ui_medium(text::BODY), self.p.text),
            (
                notice.detail.as_ref(),
                ui_font(text::BODY),
                self.p.text_secondary,
            ),
            (
                notice.recovery.as_ref(),
                ui_font(text::BODY),
                self.p.text_secondary,
            ),
        ] {
            let Some(text) = text else { continue };
            let galley = self.ui.painter().layout(text.clone(), font, color, width);
            let height = galley.size().y;
            self.ui.painter().galley(pos2(left, self.y), galley, color);
            self.y += height + space::HAIR;
        }
        let area = Rect::from_min_max(pos2(self.left(), top), pos2(self.right(), self.y));
        self.describe(area, ("notice", &notice.title), &notice.full_text());
        self.y += space::MD;
    }
}

/// How serious a [`Notice`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Unsupported,
    Locked,
    History,
    Warning,
    Error,
}

impl Level {
    const fn icon(self) -> Icon {
        match self {
            Self::Info => Icon::Info,
            Self::Unsupported => Icon::Unsupported,
            Self::Locked => Icon::Locked,
            Self::History => Icon::History,
            Self::Warning | Self::Error => Icon::Warning,
        }
    }

    const fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Info | Self::History => p.info,
            Self::Unsupported => p.text_secondary,
            Self::Locked | Self::Warning => p.warning,
            Self::Error => p.critical,
        }
    }
}

/// Something the user should know about a reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub level: Level,
    pub title: String,
    pub detail: Option<String>,
    pub recovery: Option<String>,
}

impl Notice {
    pub fn new(level: Level, title: impl Into<String>) -> Self {
        Self {
            level,
            title: title.into(),
            detail: None,
            recovery: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    fn full_text(&self) -> String {
        [
            Some(&self.title),
            self.detail.as_ref(),
            self.recovery.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|sentence| sentence.trim_end_matches('.'))
        .collect::<Vec<_>>()
        .join(". ")
    }
}

/// A colored square with the first letter, for an application whose icon is not known.
pub(crate) fn letter_tile(ui: &Ui, rect: Rect, name: &str, p: &Palette) {
    const TILES: [Color32; 6] = [
        Color32::from_rgb(58, 110, 165),
        Color32::from_rgb(156, 98, 30),
        Color32::from_rgb(108, 113, 46),
        Color32::from_rgb(92, 107, 102),
        Color32::from_rgb(47, 122, 86),
        Color32::from_rgb(121, 88, 140),
    ];
    let hash = name.bytes().fold(7_usize, |hash, byte| {
        hash.wrapping_mul(31) + usize::from(byte)
    });
    let letter = name
        .chars()
        .find(|letter| letter.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |letter| letter.to_uppercase().collect());
    let (fill, color) = if letter == "?" {
        (p.text_tertiary, p.panel)
    } else {
        (TILES[hash % TILES.len()], Color32::WHITE)
    };
    ui.painter().rect_filled(rect, radius::CONTROL, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        slothbar_theme::data_strong(rect.height() * 0.65),
        color,
    );
}

/// The surface's own background and outline.
pub(crate) fn background(ui: &Ui, rect: Rect, p: &Palette) {
    outline(ui.painter(), rect, p, p.panel);
}

/// Repeats the outline at the left and right, where lines across the surface cover it. The corners
/// stay as they are, because painting them twice would make them less smooth.
pub(crate) fn sides(ui: &Ui, rect: Rect, p: &Palette) {
    let between_corners = rect.shrink2(vec2(0.0, radius::SURFACE));
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(between_corners));
    outline(&painter, rect, p, Color32::TRANSPARENT);
}

fn outline(painter: &egui::Painter, rect: Rect, p: &Palette, fill: Color32) {
    painter.rect(
        rect.shrink(0.5),
        CornerRadius::same(radius::SURFACE as u8),
        fill,
        Stroke::new(stroke::HAIRLINE, p.border_strong),
        StrokeKind::Inside,
    );
}

/// An amount of memory. Below 1 GiB a decimal says nothing more, and whole numbers need none.
pub(crate) fn memory_text(units: UnitFormat, bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    let whole = bytes < GIB || bytes.is_multiple_of(GIB);
    UnitFormat {
        precision: if whole { 0 } else { units.precision },
        ..units
    }
    .memory(bytes)
}

/// A length of time in at most two units, such as `3 h 41 min`.
pub(crate) fn duration_text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, minutes) if seconds.is_multiple_of(60) || minutes >= 10 => format!("{minutes} min"),
        (0, 0, minutes) => format!("{minutes} min {} s", seconds % 60),
        (0, hours, minutes) => format!("{hours} h {minutes} min"),
        (days, hours, _) => format!("{days} d {hours} h"),
    }
}

/// The age of a measurement, such as `0.4 s ago`.
pub(crate) fn age_text(age: Duration) -> String {
    if age < Duration::from_secs(10) {
        format!("{:.1} s ago", age.as_secs_f32())
    } else {
        format!("{} ago", duration_text(age))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_use_at_most_two_units() {
        for (seconds, text) in [
            (0, "0 s"),
            (59, "59 s"),
            (95, "1 min 35 s"),
            (300, "5 min"),
            (754, "12 min"),
            (13_260, "3 h 41 min"),
            (200_000, "2 d 7 h"),
        ] {
            assert_eq!(duration_text(Duration::from_secs(seconds)), text);
        }
        assert_eq!(age_text(Duration::from_millis(420)), "0.4 s ago");
    }
}
