//! A small software canvas: rectangles, lines and hinted text, with no window and no GPU.

use egui::Color32;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use vello_cpu::color::AlphaColor;
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Rect, RoundedRect, Shape, Stroke};
use vello_cpu::{RasterizerSettings, RenderContext, RenderMode, Resources};

/// A font at one pixel size.
pub(super) struct Face {
    bytes: &'static [u8],
    size: f32,
    hinter: Option<HintingInstance>,
    glyphs: Vec<(char, Glyph)>,
}

#[derive(Clone)]
struct Glyph {
    advance: f32,
    outline: BezPath,
}

impl Face {
    pub(super) fn new(bytes: &'static [u8], size: f32) -> Self {
        let hinter = FontRef::new(bytes).ok().and_then(|font| {
            HintingInstance::new(
                &font.outline_glyphs(),
                Size::new(size),
                LocationRef::default(),
                HintingOptions {
                    engine: Engine::AutoFallback,
                    // Sharp horizontal stems without changing widths, so that layout does not
                    // depend on hinting.
                    target: Target::Smooth {
                        mode: SmoothMode::Normal,
                        symmetric_rendering: true,
                        preserve_linear_metrics: true,
                    },
                },
            )
            .ok()
        });
        Self {
            bytes,
            size,
            hinter,
            glyphs: Vec::new(),
        }
    }

    pub(super) const fn size(&self) -> f32 {
        self.size
    }

    /// The width of `text` in pixels.
    pub(super) fn width(&mut self, text: &str) -> f32 {
        text.chars().map(|c| self.glyph(c).advance).sum()
    }

    fn glyph(&mut self, c: char) -> &Glyph {
        let index = self.glyphs.iter().position(|(key, _)| *key == c);
        let index = index.unwrap_or_else(|| {
            let glyph = self.load(c).unwrap_or(Glyph {
                advance: 0.0,
                outline: BezPath::new(),
            });
            self.glyphs.push((c, glyph));
            self.glyphs.len() - 1
        });
        &self.glyphs[index].1
    }

    fn load(&self, c: char) -> Option<Glyph> {
        let font = FontRef::new(self.bytes).ok()?;
        let size = Size::new(self.size);
        let location = LocationRef::default();
        let id = font.charmap().map(c).unwrap_or(GlyphId::NOTDEF);
        let advance = font.glyph_metrics(size, location).advance_width(id)?;
        let mut pen = Pen(BezPath::new());
        if let Some(outline) = font.outline_glyphs().get(id) {
            let settings = self.hinter.as_ref().map_or_else(
                || DrawSettings::unhinted(size, location),
                |hinter| DrawSettings::hinted(hinter, false),
            );
            outline.draw(settings, &mut pen).ok()?;
        }
        Some(Glyph {
            advance,
            outline: pen.0,
        })
    }
}

/// Font outlines have y upwards; the canvas has y downwards.
struct Pen(BezPath);

fn point(x: f32, y: f32) -> (f64, f64) {
    (f64::from(x), f64::from(-y))
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(point(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(point(x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(point(cx, cy), point(x, y));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to(point(ax, ay), point(bx, by), point(x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

fn paint(color: Color32) -> AlphaColor<vello_cpu::color::Srgb> {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    AlphaColor::from_rgba8(r, g, b, a)
}

/// Draws into a pixel buffer. All coordinates are physical pixels.
pub(super) struct Canvas {
    context: RenderContext,
    resources: Resources,
}

impl Canvas {
    pub(super) fn new() -> Self {
        Self {
            context: RenderContext::new(1, 1),
            resources: Resources::new(),
        }
    }

    /// Clears the canvas and sets its size.
    pub(super) fn begin(&mut self, width: u16, height: u16) {
        self.context.reset_and_resize(width, height);
    }

    pub(super) fn rect(&mut self, rect: Rect, radius: f32, color: Color32) {
        self.context.set_paint(paint(color));
        if radius > 0.0 {
            let rounded = RoundedRect::from_rect(rect, f64::from(radius));
            self.context.fill_path(&rounded.to_path(0.1));
        } else {
            self.context.fill_rect(&rect);
        }
    }

    pub(super) fn outline(&mut self, rect: Rect, radius: f32, width: f32, color: Color32) {
        self.context.set_paint(paint(color));
        self.context.set_stroke(Stroke::new(f64::from(width)));
        let rounded = RoundedRect::from_rect(rect, f64::from(radius));
        self.context.stroke_path(&rounded.to_path(0.1));
    }

    pub(super) fn line(&mut self, points: &[(f32, f32)], width: f32, color: Color32) {
        self.context.set_paint(paint(color));
        self.context.set_stroke(
            Stroke::new(f64::from(width))
                .with_caps(Cap::Round)
                .with_join(Join::Round),
        );
        self.context.stroke_path(&polyline(points));
    }

    pub(super) fn polygon(&mut self, points: &[(f32, f32)], color: Color32) {
        self.context.set_paint(paint(color));
        let mut path = polyline(points);
        path.close_path();
        self.context.fill_path(&path);
    }

    /// Draws `text` with its left end at `x` and its baseline at `y`. Returns the right end.
    pub(super) fn text(
        &mut self,
        face: &mut Face,
        text: &str,
        x: f32,
        y: f32,
        color: Color32,
    ) -> f32 {
        self.context.set_paint(paint(color));
        let mut x = x;
        for c in text.chars() {
            let glyph = face.glyph(c);
            if !glyph.outline.is_empty() {
                self.context
                    .set_transform(Affine::translate((f64::from(x), f64::from(y.round()))));
                self.context.fill_path(&glyph.outline);
            }
            x += glyph.advance;
        }
        self.context.reset_transform();
        x
    }

    /// Writes premultiplied RGBA into `pixels`, which must hold `width * height * 4` bytes.
    pub(super) fn finish(&mut self, pixels: &mut [u8]) {
        self.context.flush();
        let (width, height) = (self.context.width(), self.context.height());
        if let Some(target) = vello_cpu::PixmapMut::new(width, height, pixels) {
            self.context.render_with(
                target,
                &mut self.resources,
                RasterizerSettings {
                    render_mode: RenderMode::OptimizeSpeed,
                    ..RasterizerSettings::default()
                },
            );
        }
    }
}

fn polyline(points: &[(f32, f32)]) -> BezPath {
    let mut path = BezPath::new();
    for (index, (x, y)) in points.iter().enumerate() {
        let point = (f64::from(*x), f64::from(*y));
        if index == 0 {
            path.move_to(point);
        } else {
            path.line_to(point);
        }
    }
    path
}
