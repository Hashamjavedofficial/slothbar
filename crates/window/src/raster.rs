//! Draws egui's triangles into a buffer of pixels.
//!
//! Colors are premultiplied and blended as egui expects: in gamma space, like its other painters.

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{Color32, Pos2, Rect, TextureFilter, TextureId, TexturesDelta};

/// The pixels of a window, from left to right and top to bottom, as `0xAARRGGBB`.
pub(crate) struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

/// What egui uploaded: its font atlas, and icons of applications.
#[derive(Default)]
pub(crate) struct Textures {
    images: HashMap<TextureId, Texture>,
}

struct Texture {
    width: usize,
    height: usize,
    texels: Vec<Color32>,
    smooth: bool,
}

/// Pixels from the first to before the last, on both axes.
#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Textures {
    /// Takes new and changed images. Call it before drawing what uses them.
    pub fn update(&mut self, delta: &mut TexturesDelta) {
        for (id, changes) in delta.set.drain() {
            for change in changes {
                self.change(id, change);
            }
        }
    }

    /// Drops images that are no longer used. Call it after drawing.
    pub fn free(&mut self, delta: &mut TexturesDelta) {
        for id in delta.free.drain() {
            self.images.remove(&id);
        }
    }

    fn change(&mut self, id: TextureId, change: ImageDelta) {
        let ImageData::Color(image) = change.image;
        let [width, height] = image.resolution();
        let Some([left, top]) = change.pos else {
            let texture = Texture {
                width,
                height,
                texels: image.pixels().to_vec(),
                smooth: change.options.magnification == TextureFilter::Linear,
            };
            self.images.insert(id, texture);
            return;
        };
        let Some(texture) = self.images.get_mut(&id) else {
            return;
        };
        if width == 0 || left + width > texture.width || top + height > texture.height {
            return;
        }
        for (row, from) in image.pixels().chunks_exact(width).enumerate() {
            let start = (top + row) * texture.width + left;
            texture.texels[start..start + width].copy_from_slice(from);
        }
    }
}

impl Texture {
    fn texel(&self, x: isize, y: isize) -> Color32 {
        let x = x.clamp(0, self.width.cast_signed() - 1) as usize;
        let y = y.clamp(0, self.height.cast_signed() - 1) as usize;
        self.texels[y * self.width + x]
    }

    /// The color at a position in texels.
    fn sample(&self, x: f32, y: f32) -> Color32 {
        if !self.smooth {
            return self.texel(x.floor() as isize, y.floor() as isize);
        }
        // The value of a texel is exact at its center.
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right_share, bottom_share) = (x - left, y - top);
        let (left, top) = (left as isize, top as isize);
        // Text lies exactly on the pixels, apart from rounding.
        const EXACT: f32 = 1.0 / 128.0;
        let exact = |share: f32| !(EXACT..=1.0 - EXACT).contains(&share);
        if exact(right_share) && exact(bottom_share) {
            return self.texel(
                left + (right_share > 0.5) as isize,
                top + (bottom_share > 0.5) as isize,
            );
        }
        let corner = |x, y| self.texel(x, y).to_array().map(f32::from);
        let (a, b) = (corner(left, top), corner(left + 1, top));
        let (c, d) = (corner(left, top + 1), corner(left + 1, top + 1));
        let mixed = std::array::from_fn(|channel| {
            let upper = a[channel] + (b[channel] - a[channel]) * right_share;
            let lower = c[channel] + (d[channel] - c[channel]) * right_share;
            (upper + (lower - upper) * bottom_share + 0.5) as u8
        });
        let [red, green, blue, alpha]: [u8; 4] = mixed;
        Color32::from_rgba_premultiplied(red, green, blue, alpha)
    }
}

impl Canvas<'_> {
    /// Draws over the canvas. Positions are in points.
    pub fn draw(&mut self, primitives: &[ClippedPrimitive], textures: &Textures, scale: f32) {
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let clip = self.area(*clip_rect * scale);
            if let Primitive::Mesh(mesh) = primitive
                && clip.left < clip.right
                && clip.top < clip.bottom
                && let Some(texture) = textures.images.get(&mesh.texture_id)
            {
                self.mesh(mesh, texture, clip, scale);
            }
        }
    }

    fn area(&self, rect: Rect) -> Area {
        let limit = |value: f32, most: usize| (value.round().max(0.0) as usize).min(most);
        Area {
            left: limit(rect.left(), self.width),
            top: limit(rect.top(), self.height),
            right: limit(rect.right(), self.width),
            bottom: limit(rect.bottom(), self.height),
        }
    }

    fn mesh(&mut self, mesh: &Mesh, texture: &Texture, clip: Area, scale: f32) {
        let vertex = |index: u32| {
            mesh.vertices.get(index as usize).map(|vertex| Vertex {
                pos: (vertex.pos.to_vec2() * scale).to_pos2(),
                uv: Pos2::new(
                    vertex.uv.x * texture.width as f32,
                    vertex.uv.y * texture.height as f32,
                ),
                color: vertex.color,
            })
        };
        let mut indices = mesh.indices.as_slice();
        while let [a, b, c, rest @ ..] = indices {
            // Letters and most images are rectangles of two triangles.
            if let [d, e, f, after @ ..] = rest
                && let (Some(a), Some(b), Some(c)) = (vertex(*a), vertex(*b), vertex(*c))
                && let (Some(d), Some(e), Some(f)) = (vertex(*d), vertex(*e), vertex(*f))
                && let Some((corner, opposite)) = rectangle(&[a, b, c], &[d, e, f])
            {
                self.rectangle(&corner, &opposite, texture, clip);
                indices = after;
                continue;
            }
            if let (Some(a), Some(b), Some(c)) = (vertex(*a), vertex(*b), vertex(*c)) {
                self.triangle(&[a, b, c], texture, clip);
            }
            indices = rest;
        }
    }

    /// Draws a rectangle of one color, of which `from` is the upper left corner.
    fn rectangle(&mut self, from: &Vertex, to: &Vertex, texture: &Texture, clip: Area) {
        let left = first_pixel(from.pos.x, clip.left, clip.right);
        let right = first_pixel(to.pos.x, clip.left, clip.right);
        let top = first_pixel(from.pos.y, clip.top, clip.bottom);
        let bottom = first_pixel(to.pos.y, clip.top, clip.bottom);
        if left >= right || top >= bottom {
            return;
        }
        let same = from.uv == to.uv;
        let flat = same.then(|| multiply(from.color, texture.sample(from.uv.x, from.uv.y)));
        let step = (to.uv - from.uv) / (to.pos - from.pos);
        for y in top..bottom {
            let row = &mut self.pixels[y * self.width + left..y * self.width + right];
            if let Some(color) = flat {
                fill(row, color);
                continue;
            }
            let v = from.uv.y + (y as f32 + 0.5 - from.pos.y) * step.y;
            for (x, pixel) in (left..right).zip(row) {
                let u = from.uv.x + (x as f32 + 0.5 - from.pos.x) * step.x;
                blend(pixel, multiply(from.color, texture.sample(u, v)));
            }
        }
    }

    fn triangle(&mut self, corners: &[Vertex; 3], texture: &Texture, clip: Area) {
        let [a, b, c] = corners;
        let ab = b.pos - a.pos;
        let ac = c.pos - a.pos;
        let doubled_area = ab.x * ac.y - ab.y * ac.x;
        if doubled_area == 0.0 || !doubled_area.is_finite() {
            return;
        }
        let same_uv = a.uv == b.uv && a.uv == c.uv;
        let same_color = a.color == b.color && a.color == c.color;
        let texel = same_uv.then(|| texture.sample(a.uv.x, a.uv.y));
        let flat = texel
            .filter(|_| same_color)
            .map(|texel| multiply(a.color, texel));
        if flat == Some(Color32::TRANSPARENT) {
            return;
        }
        // How a value changes for one pixel to the right and one down.
        let slope = |from: f32, b: f32, c: f32| {
            let (b, c) = (b - from, c - from);
            (
                (b * ac.y - c * ab.y) / doubled_area,
                (c * ab.x - b * ac.x) / doubled_area,
            )
        };
        let colors = [a, b, c].map(|corner| corner.color.to_array().map(f32::from));
        let color_slopes: [(f32, f32); 4] = std::array::from_fn(|channel| {
            slope(colors[0][channel], colors[1][channel], colors[2][channel])
        });
        let u_slope = slope(a.uv.x, b.uv.x, c.uv.x);
        let v_slope = slope(a.uv.y, b.uv.y, c.uv.y);

        let top = a.pos.y.min(b.pos.y).min(c.pos.y);
        let bottom = a.pos.y.max(b.pos.y).max(c.pos.y);
        let rows =
            first_pixel(top, clip.top, clip.bottom)..first_pixel(bottom, clip.top, clip.bottom);
        for y in rows {
            let middle = y as f32 + 0.5;
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if let Some(x) = crossing(from.pos, to.pos, middle) {
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            if left >= right {
                continue;
            }
            let left = first_pixel(left, clip.left, clip.right);
            let right = first_pixel(right, clip.left, clip.right);
            if left >= right {
                continue;
            }
            let row = &mut self.pixels[y * self.width + left..y * self.width + right];
            if let Some(color) = flat {
                fill(row, color);
                continue;
            }
            let down = middle - a.pos.y;
            for (x, pixel) in (left..right).zip(row) {
                let across = x as f32 + 0.5 - a.pos.x;
                let at =
                    |from: f32, (right, below): (f32, f32)| from + across * right + down * below;
                let [red, green, blue, alpha] = std::array::from_fn(|channel| {
                    // Converting a float limits it to what fits.
                    (at(colors[0][channel], color_slopes[channel]) + 0.5) as u8
                });
                let color = Color32::from_rgba_premultiplied(red, green, blue, alpha);
                let texel = texel
                    .unwrap_or_else(|| texture.sample(at(a.uv.x, u_slope), at(a.uv.y, v_slope)));
                blend(pixel, multiply(color, texel));
            }
        }
    }
}

/// The upper left and lower right corner, if two triangles make an upright rectangle of one color.
fn rectangle(first: &[Vertex; 3], second: &[Vertex; 3]) -> Option<(Vertex, Vertex)> {
    let all = || first.iter().chain(second);
    let start = first[0];
    if all().any(|corner| corner.color != start.color) {
        return None;
    }
    let (mut from, mut to) = (start, start);
    for corner in all() {
        if corner.pos.x <= from.pos.x && corner.pos.y <= from.pos.y {
            from = *corner;
        }
        if corner.pos.x >= to.pos.x && corner.pos.y >= to.pos.y {
            to = *corner;
        }
    }
    // Each triangle needs three different corners, and together they need all four.
    let place = |corner: &Vertex| {
        let right = match corner.pos.x {
            x if x == from.pos.x => false,
            x if x == to.pos.x => true,
            _ => return None,
        };
        let below = match corner.pos.y {
            y if y == from.pos.y => false,
            y if y == to.pos.y => true,
            _ => return None,
        };
        let u = if right { to.uv.x } else { from.uv.x };
        let v = if below { to.uv.y } else { from.uv.y };
        (corner.uv == Pos2::new(u, v)).then_some(1_u8 << (u8::from(right) + 2 * u8::from(below)))
    };
    let used = |corners: &[Vertex; 3]| {
        let [a, b, c] = corners.each_ref().map(place);
        Some(a? | b? | c?)
    };
    let (first, second) = (used(first)?, used(second)?);
    let halves = first.count_ones() == 3 && second.count_ones() == 3 && first != second;
    // Two halves that overlap would share the diagonal that both contain: they lack corners that
    // are not opposite each other.
    let missing = (first ^ 0b1111) | (second ^ 0b1111);
    let opposite = missing == 0b1001 || missing == 0b0110;
    (halves && opposite && from.pos.x < to.pos.x && from.pos.y < to.pos.y).then_some((from, to))
}

/// The first pixel whose center is at `edge` or after it.
fn first_pixel(edge: f32, least: usize, most: usize) -> usize {
    ((edge - 0.5).ceil().max(0.0) as usize).clamp(least, most)
}

/// Where an edge crosses the height `y`. Neighboring triangles get the same answer for the edge
/// that they share, so that no pixel is drawn twice or left out.
fn crossing(from: Pos2, to: Pos2, y: f32) -> Option<f32> {
    let (upper, lower) = if (from.y, from.x) <= (to.y, to.x) {
        (from, to)
    } else {
        (to, from)
    };
    (upper.y <= y && y < lower.y)
        .then(|| upper.x + (y - upper.y) / (lower.y - upper.y) * (lower.x - upper.x))
}

/// `a * b / 255`, rounded.
const fn scaled(a: u8, b: u8) -> u8 {
    let product = a as u32 * b as u32 + 128;
    ((product + (product >> 8)) >> 8) as u8
}

fn multiply(a: Color32, b: Color32) -> Color32 {
    if b == Color32::WHITE {
        return a;
    }
    let (a, b) = (a.to_array(), b.to_array());
    let [red, green, blue, alpha] = std::array::from_fn(|channel| scaled(a[channel], b[channel]));
    Color32::from_rgba_premultiplied(red, green, blue, alpha)
}

pub(crate) const fn packed(color: Color32) -> u32 {
    let [red, green, blue, alpha] = color.to_array();
    u32::from_be_bytes([alpha, red, green, blue])
}

fn fill(row: &mut [u32], color: Color32) {
    if color.a() == 255 {
        row.fill(packed(color));
    } else {
        for pixel in row {
            blend(pixel, color);
        }
    }
}

/// Puts a premultiplied color over a pixel.
fn blend(pixel: &mut u32, color: Color32) {
    if color == Color32::TRANSPARENT {
        return;
    }
    let left = 255 - color.a();
    if left == 0 {
        *pixel = packed(color);
        return;
    }
    let below = pixel.to_be_bytes();
    let [red, green, blue, alpha] = color.to_array();
    let above = [alpha, red, green, blue];
    *pixel = u32::from_be_bytes(std::array::from_fn(|channel| {
        above[channel].saturating_add(scaled(below[channel], left))
    }));
}

#[cfg(test)]
mod tests;
