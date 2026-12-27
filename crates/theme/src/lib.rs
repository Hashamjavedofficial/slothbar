//! SlothBar's look, for egui.
//!
//! Call [`install_fonts`] once and [`apply`] whenever the theme, density or motion setting changes.
//! Paint readings with [`plot`], [`hang_line`], [`cursor`] and [`icon`] so every surface matches.

mod icons;
mod logo_shapes;
pub mod tokens;

use std::sync::Arc;

use egui::epaint::{Mesh, PathStroke};
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Painter, Pos2, Rect, Shadow,
    Shape, Stroke, TextStyle, Vec2, pos2, vec2,
};

pub use icons::Icon;
pub use tokens::Palette;
use tokens::{radius, row_height, space, stroke, text};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Light,
    Dark,
    /// Used when the system asks for high contrast and its own colors cannot be read.
    HighContrast,
}

impl Mode {
    pub const fn palette(self) -> &'static Palette {
        match self {
            Mode::Light => &tokens::LIGHT,
            Mode::Dark => &tokens::DARK,
            Mode::HighContrast => &tokens::HIGH_CONTRAST,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Density {
    #[default]
    Compact,
    Comfortable,
}

impl Density {
    pub const fn row_height(self) -> f32 {
        match self {
            Density::Compact => row_height::COMPACT,
            Density::Comfortable => row_height::COMFORTABLE,
        }
    }
}

/// A measured quantity. The color belongs to the metric and never changes with rank or value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Gpu,
    Ram,
    Download,
    Upload,
    Disk,
}

impl Metric {
    pub const ALL: [Metric; 6] =
        [Metric::Cpu, Metric::Gpu, Metric::Ram, Metric::Download, Metric::Upload, Metric::Disk];

    pub const fn color(self, p: &Palette) -> Color32 {
        match self {
            Metric::Cpu => p.cpu,
            Metric::Gpu => p.gpu,
            Metric::Ram => p.ram,
            Metric::Download => p.down,
            Metric::Upload => p.up,
            Metric::Disk => p.disk,
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            Metric::Cpu => Icon::Cpu,
            Metric::Gpu => Icon::Gpu,
            Metric::Ram => Icon::Ram,
            Metric::Download => Icon::Down,
            Metric::Upload => Icon::Up,
            Metric::Disk => Icon::Disk,
        }
    }
}

const MEDIUM: &str = "slothbar-medium";
const DATA: &str = "slothbar-data";
const DATA_STRONG: &str = "slothbar-data-strong";

/// Interface text: titles, labels, sentences.
pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Titles, buttons and the selected tab.
pub fn ui_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

/// Numbers and table cells. Every digit has the same width, so changing values do not shift.
pub fn data_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DATA.into()))
}

/// Live readings and the sorted column.
pub fn data_strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DATA_STRONG.into()))
}

/// The bundled font files, for surfaces that draw text without egui.
pub mod font_files {
    pub static SANS: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf");
    pub static SANS_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSans-Medium.ttf");
    pub static CONDENSED: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansCondensed-Regular.ttf");
    pub static CONDENSED_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansCondensed-SemiBold.ttf");
}

pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let faces = [
        ("slothbar-ui", font_files::SANS),
        (MEDIUM, font_files::SANS_MEDIUM),
        (DATA, font_files::CONDENSED),
        (DATA_STRONG, font_files::CONDENSED_SEMIBOLD),
    ];
    for (name, bytes) in faces {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let family = if name == "slothbar-ui" { FontFamily::Proportional } else { FontFamily::Name(name.into()) };
        // Keep egui's own faces, if built in, as fallbacks for scripts Plex does not cover.
        fonts.families.entry(family).or_default().insert(0, name.into());
    }
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, DATA.into());
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &Context, mode: Mode, density: Density, reduced_motion: bool) {
    let p = mode.palette();
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, ui_medium(text::TITLE)),
            (TextStyle::Body, ui_font(text::BODY)),
            (TextStyle::Button, ui_medium(text::BODY)),
            (TextStyle::Small, ui_font(text::CAPTION)),
            (TextStyle::Monospace, data_font(text::TABLE)),
        ]
        .into();
        s.animation_time = if reduced_motion { 0.0 } else { tokens::motion_ms::HOVER as f32 / 1000.0 };

        s.spacing.item_spacing = vec2(space::MD, space::XS);
        s.spacing.button_padding = vec2(space::LG, space::XS);
        s.spacing.interact_size.y = density.row_height().max(tokens::HIT_TARGET_MIN);
        // A tooltip cannot leave its window, so it has to fit into the narrowest overlay.
        s.spacing.tooltip_width = tokens::overlay::MIN_WIDTH - 40.0;
        s.spacing.window_margin = Margin::same(space::LG as i8);

        let v = &mut s.visuals;
        v.dark_mode = mode != Mode::Light;
        v.override_text_color = None;
        v.weak_text_color = Some(p.text_secondary);
        v.panel_fill = p.window;
        v.window_fill = p.panel;
        v.extreme_bg_color = p.sunken;
        v.text_edit_bg_color = Some(p.panel);
        v.faint_bg_color = p.hover;
        v.hyperlink_color = p.accent;
        v.warn_fg_color = p.warning;
        v.error_fg_color = p.critical;
        v.window_stroke = Stroke::new(stroke::HAIRLINE, p.border_strong);
        v.window_corner_radius = CornerRadius::same(radius::SURFACE as u8);
        v.menu_corner_radius = CornerRadius::same(radius::CONTROL as u8);
        v.window_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(68) };
        v.popup_shadow = v.window_shadow;
        v.selection.bg_fill = p.selected;
        v.selection.stroke = Stroke::new(stroke::HAIRLINE, p.text);

        let w = &mut v.widgets;
        for (state, fill, border, width) in [
            (&mut w.noninteractive, p.panel, p.border, stroke::HAIRLINE),
            (&mut w.inactive, p.panel, p.border_strong, stroke::HAIRLINE),
            (&mut w.hovered, p.hover, p.border_strong, stroke::HAIRLINE),
            (&mut w.active, p.selected, p.accent, stroke::HAIRLINE),
            (&mut w.open, p.selected, p.border_strong, stroke::HAIRLINE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(width, border);
            state.fg_stroke = Stroke::new(stroke::HAIRLINE, p.text);
            state.corner_radius = CornerRadius::same(radius::CONTROL as u8);
            state.expansion = 0.0;
        }
    });
}

/// Keyboard focus: a 2 px ring outside the control, never color alone.
pub fn focus_ring(painter: &Painter, rect: Rect, p: &Palette) {
    painter.rect_stroke(
        rect.expand(1.0),
        CornerRadius::same(radius::CONTROL as u8 + 1),
        Stroke::new(stroke::FOCUS, p.focus),
        egui::StrokeKind::Outside,
    );
}

/// The 3 px bar every surface hangs from. Place readings and cursors directly below it.
pub fn hang_line(painter: &Painter, left_top: Pos2, width: f32, color: Color32) {
    painter.rect_filled(Rect::from_min_size(left_top, vec2(width, stroke::BAR)), 0.0, color);
}

/// Shared time cursor: a three-part grip over the hang line and one hairline through every lane.
pub fn cursor(painter: &Painter, x: f32, bar_top: f32, bottom: f32, p: &Palette) {
    painter.vline(x.round() + 0.5, bar_top..=bottom, Stroke::new(stroke::HAIRLINE, p.text));
    for dx in [-6.0, 0.0, 6.0] {
        let grip = Rect::from_min_size(pos2(x + dx - 2.0, bar_top - 5.0), vec2(4.0, 13.0));
        painter.rect_filled(grip, 2.0, p.text);
    }
}

/// Paint an icon into a square of `size` points at `left_top`.
pub fn icon(painter: &Painter, icon: Icon, left_top: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let line = Stroke::new(stroke::LINE * k, color);
    for points in icon.strokes() {
        let points: Vec<Pos2> = points.iter().map(|q| left_top + Vec2::new(q[0], q[1]) * k).collect();
        painter.add(Shape::line(points, PathStroke::from(line)));
    }
}

/// The SlothBar mark, centered in `rect`. Pass `awake: false` for paused and empty screens.
///
/// Use it at 48 points or more. Below that its lines blur together.
pub fn logo(painter: &Painter, rect: Rect, p: &Palette, awake: bool) {
    use logo_shapes as shape;

    let side = rect.width().min(rect.height());
    if side <= 0.0 {
        return;
    }
    let k = side / 1024.0;
    let origin = rect.center() - Vec2::splat(side / 2.0);
    let at = |q: &[f32; 2]| origin + vec2(q[0], q[1]) * k;
    let all = |points: &[[f32; 2]]| points.iter().map(at).collect::<Vec<Pos2>>();
    let fill = |points: shape::Points, color: Color32| {
        painter.add(Shape::convex_polygon(all(points), color, Stroke::NONE));
    };
    // egui lines end square, so a dot at each end rounds them off.
    let line = |points: shape::Points, width: f32, color: Color32| {
        painter.add(Shape::line(all(points), Stroke::new(width * k, color)));
        for end in points.first().into_iter().chain(points.last()) {
            painter.circle_filled(at(end), width * k / 2.0, color);
        }
    };

    let dark_background = p.window.intensity() < 0.5;
    let ink = shape::FOREST;
    fill(shape::HEAD, if dark_background { shape::MOSS } else { shape::FOREST });
    fill(shape::FACE, shape::IVORY);
    for (points, triangles) in shape::STRIPES {
        let mut mesh = Mesh::default();
        for q in points {
            mesh.colored_vertex(at(q), ink);
        }
        mesh.indices.extend_from_slice(triangles);
        painter.add(Shape::mesh(mesh));
        // Meshes have hard edges. A thin line in the same color smooths them.
        painter.add(Shape::closed_line(all(points), Stroke::new(1.0, ink)));
    }
    if awake {
        for (eye, color) in [shape::TEAL, shape::AMBER].into_iter().enumerate() {
            line(shape::GAUGES[eye], shape::EYE_W, ink);
            line(shape::FILLS[eye], shape::EYE_W, color);
            line(shape::NEEDLES[eye], shape::NEEDLE, ink);
            painter.circle_filled(at(&shape::HUBS[eye]), shape::HUB * k, ink);
        }
    } else {
        for lid in shape::LIDS {
            line(lid, shape::LID_W, ink);
        }
    }
    fill(shape::NOSE, ink);
    line(shape::SMILE, shape::SMILE_W, ink);
}

/// Line over a light wash, from zero to `max`. `None` is a missing sample and leaves a visible gap.
pub fn plot(painter: &Painter, rect: Rect, samples: &[Option<f32>], max: f32, color: Color32) {
    if samples.len() < 2 || max <= 0.0 {
        return;
    }
    let step = rect.width() / (samples.len() - 1) as f32;
    let at = |i: usize, v: f32| {
        pos2(rect.left() + i as f32 * step, rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height())
    };
    let wash = color.gamma_multiply(0.12);
    let mut run: Vec<Pos2> = Vec::with_capacity(samples.len());
    for i in 0..=samples.len() {
        if let Some(Some(v)) = samples.get(i) {
            run.push(at(i, *v));
            continue;
        }
        if run.len() > 1 {
            let mut mesh = Mesh::default();
            for (n, q) in run.iter().enumerate() {
                mesh.colored_vertex(*q, wash);
                mesh.colored_vertex(pos2(q.x, rect.bottom()), wash);
                if n > 0 {
                    let b = n as u32 * 2;
                    mesh.add_triangle(b - 2, b - 1, b);
                    mesh.add_triangle(b - 1, b + 1, b);
                }
            }
            painter.add(Shape::mesh(mesh));
            painter.add(Shape::line(std::mem::take(&mut run), Stroke::new(stroke::LINE, color)));
        } else if let Some(q) = run.pop() {
            painter.circle_filled(q, stroke::LINE, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_and_marks_meet_contrast() {
        for mode in [Mode::Light, Mode::Dark, Mode::HighContrast] {
            let p = mode.palette();
            for bg in [p.window, p.panel] {
                let text = [p.text, p.text_secondary, p.text_tertiary, p.accent, p.ok, p.warning, p.critical, p.info];
                for (i, fg) in text.into_iter().enumerate() {
                    assert!(contrast(fg, bg) >= 4.5, "{mode:?} text role {i}: {}", contrast(fg, bg));
                }
                for m in Metric::ALL {
                    let c = contrast(m.color(p), bg);
                    assert!(c >= 3.0, "{mode:?} {m:?}: {c}");
                }
                assert!(contrast(p.border_strong, bg) >= 3.0, "{mode:?} control outline");
                assert!(contrast(p.focus, bg) >= 3.0, "{mode:?} focus ring");
            }
            for bg in [p.selected, p.hover] {
                assert!(contrast(p.text, bg) >= 4.5, "{mode:?} text on state");
                assert!(contrast(p.text_secondary, bg) >= 4.5, "{mode:?} secondary on state");
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "{mode:?} button label");
        }
    }

    #[test]
    fn icons_stay_on_their_grid() {
        for icon in Icon::ALL {
            assert!(!icon.strokes().is_empty());
            for q in icon.strokes().iter().flat_map(|s| s.iter()) {
                assert!(q.iter().all(|v| (0.75..=15.25).contains(v)), "{icon:?} {q:?}");
            }
        }
    }

    fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    fn area(points: &[[f32; 2]]) -> f32 {
        (1..points.len() - 1).map(|i| cross(points[0], points[i], points[i + 1])).sum::<f32>() / 2.0
    }

    #[test]
    fn logo_outlines_can_be_filled() {
        for points in [logo_shapes::HEAD, logo_shapes::FACE, logo_shapes::NOSE] {
            let n = points.len();
            let turn = area(points).signum();
            for i in 0..n {
                let bend = cross(points[i], points[(i + 1) % n], points[(i + 2) % n]);
                assert!(bend * turn > -1.0, "outline bends inward at {i}: {bend}");
            }
        }
        for (points, triangles) in logo_shapes::STRIPES {
            let covered: f32 = triangles
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| cross(points[t[0] as usize], points[t[1] as usize], points[t[2] as usize]).abs() / 2.0)
                .sum();
            let whole = area(points).abs();
            assert!((covered - whole).abs() < whole * 0.001, "{covered} of {whole}");
        }
    }

    #[test]
    fn logo_paints_inside_its_rect_at_any_size() {
        let ctx = Context::default();
        for mode in [Mode::Light, Mode::Dark, Mode::HighContrast] {
            for (awake, size) in [(true, 0.0), (true, 48.0), (false, 48.0), (false, 400.0)] {
                let rect = Rect::from_min_size(pos2(20.0, 10.0), vec2(size * 1.5, size));
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let painter = ui.painter().with_clip_rect(Rect::EVERYTHING);
                    logo(&painter, rect, mode.palette(), awake);
                });
                out.textures_delta.clear();
                assert_eq!(size == 0.0, out.shapes.is_empty());
                for s in &out.shapes {
                    let bounds = s.shape.visual_bounding_rect();
                    assert!(rect.expand(1.0).contains_rect(bounds), "{mode:?} {size}: {bounds:?}");
                }
            }
        }
    }

    #[test]
    fn data_digits_share_one_width() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            apply(ui.ctx(), Mode::Dark, Density::Compact, true);
            for font in [data_font(12.0), data_strong(14.0), ui_font(13.0)] {
                let w = |c: char| ui.ctx().fonts_mut(|f| f.glyph_width(&font, c));
                for d in '1'..='9' {
                    assert!((w(d) - w('0')).abs() < 0.01, "{font:?} {d}");
                }
                assert!(w('↓') > 0.0 && w('↑') > 0.0);
            }
        });
        out.textures_delta.clear();
    }
}
