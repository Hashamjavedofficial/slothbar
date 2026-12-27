use egui::epaint::ColorImage;
use egui::{TextureOptions, pos2, vec2};

use super::*;

const WHITE: TextureId = TextureId::Managed(0);

fn textures() -> Textures {
    let mut textures = Textures::default();
    let image = ColorImage::filled([4, 4], Color32::WHITE);
    textures.change(WHITE, ImageDelta::full(image, TextureOptions::LINEAR));
    textures
}

/// Draws `mesh` on a clear canvas of 16 by 16 pixels.
fn drawn(mesh: Mesh, textures: &Textures, clip: Rect) -> Vec<u32> {
    let mut pixels = vec![0; 256];
    let primitives = [ClippedPrimitive {
        clip_rect: clip,
        primitive: Primitive::Mesh(mesh),
    }];
    let mut canvas = Canvas {
        pixels: &mut pixels,
        width: 16,
        height: 16,
    };
    canvas.draw(&primitives, textures, 1.0);
    pixels
}

fn everywhere() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(16.0, 16.0))
}

fn corner(x: f32, y: f32, color: Color32) -> Vertex {
    Vertex {
        pos: pos2(x, y),
        uv: Pos2::ZERO,
        color,
    }
}

fn mesh(corners: Vec<Vertex>, indices: Vec<u32>) -> Mesh {
    Mesh {
        vertices: corners,
        indices,
        texture_id: WHITE,
    }
}

#[test]
fn a_rectangle_covers_the_pixels_whose_centers_it_contains() {
    let mut rect = Mesh::default();
    rect.add_colored_rect(
        Rect::from_min_max(pos2(2.0, 3.0), pos2(5.4, 6.6)),
        Color32::RED,
    );
    let pixels = drawn(rect, &textures(), everywhere());
    for (index, pixel) in pixels.into_iter().enumerate() {
        let (x, y) = (index % 16, index / 16);
        let inside = (2..5).contains(&x) && (3..7).contains(&y);
        assert_eq!(pixel, if inside { 0xffff_0000 } else { 0 }, "{x}, {y}");
    }
}

#[test]
fn nothing_is_drawn_outside_the_clip_rectangle_or_the_canvas() {
    let mut rect = Mesh::default();
    rect.add_colored_rect(
        Rect::from_min_max(pos2(-90.0, -90.0), pos2(90.0, 90.0)),
        Color32::GREEN,
    );
    let clip = Rect::from_min_max(pos2(4.0, 4.0), pos2(40.0, 6.0));
    let pixels = drawn(rect, &textures(), clip);
    assert_eq!(pixels.iter().filter(|pixel| **pixel != 0).count(), 12 * 2);
}

/// Every pixel inside a shape gets exactly one of its triangles, however they meet.
#[test]
fn triangles_that_share_edges_leave_no_gap_and_do_not_overlap() {
    let half = Color32::from_rgba_premultiplied(100, 0, 0, 128);
    let rim = [
        (1.0, 1.0),
        (8.3, 0.2),
        (15.2, 2.7),
        (15.9, 9.1),
        (12.5, 15.4),
        (4.1, 15.8),
        (0.3, 8.8),
    ];
    let mut corners = vec![corner(7.7, 7.1, half)];
    corners.extend(rim.map(|(x, y)| corner(x, y, half)));
    let fan = (1..=7)
        .flat_map(|index| [0, index, index % 7 + 1])
        .collect();
    let pixels = drawn(mesh(corners, fan), &textures(), everywhere());
    assert!(pixels.iter().all(|pixel| [0, packed(half)].contains(pixel)));
    for y in 3..14 {
        for x in 3..13 {
            assert_eq!(pixels[y * 16 + x], packed(half), "{x}, {y}");
        }
    }
}

#[test]
fn colors_change_evenly_between_corners() {
    let (black, white) = (Color32::BLACK, Color32::WHITE);
    let corners = vec![
        corner(0.0, 0.0, black),
        corner(16.0, 0.0, white),
        corner(0.0, 16.0, black),
        corner(16.0, 16.0, white),
    ];
    let pixels = drawn(
        mesh(corners, vec![0, 1, 2, 2, 1, 3]),
        &textures(),
        everywhere(),
    );
    for row in pixels.chunks(16) {
        for (x, pixel) in row.iter().enumerate() {
            let [alpha, red, ..] = pixel.to_be_bytes();
            let expected = (x as f32 + 0.5) / 16.0 * 255.0;
            assert_eq!(alpha, 255);
            assert!((f32::from(red) - expected).abs() <= 1.0, "{x}: {red}");
        }
    }
}

#[test]
fn images_keep_their_pixels_and_take_the_color_of_the_text() {
    let mut textures = textures();
    let shades = (0..16).map(|value| Color32::from_white_alpha(value * 16));
    let letter = ColorImage::new([4, 4], shades.collect());
    textures.change(
        WHITE,
        ImageDelta::full(
            ColorImage::filled([8, 8], Color32::TRANSPARENT),
            TextureOptions::LINEAR,
        ),
    );
    textures.change(
        WHITE,
        ImageDelta::partial([3, 2], letter, TextureOptions::LINEAR),
    );
    let mut text = Mesh::with_texture(WHITE);
    text.add_rect_with_uv(
        Rect::from_min_size(pos2(5.0, 6.0), vec2(4.0, 4.0)),
        Rect::from_min_size(pos2(3.0 / 8.0, 2.0 / 8.0), vec2(0.5, 0.5)),
        Color32::from_rgb(255, 0, 0),
    );
    let pixels = drawn(text, &textures, everywhere());
    for value in 0..16_usize {
        let (x, y) = (5 + value % 4, 6 + value / 4);
        let shade = value as u32 * 16;
        assert_eq!(pixels[y * 16 + x], shade << 24 | shade << 16, "{value}");
    }
    assert_eq!(pixels.iter().filter(|pixel| **pixel != 0).count(), 15);
}

#[test]
fn an_enlarged_image_is_smooth() {
    let mut textures = textures();
    let image = ColorImage::new([2, 1], vec![Color32::BLACK, Color32::WHITE]);
    textures.change(WHITE, ImageDelta::full(image, TextureOptions::LINEAR));
    let mut picture = Mesh::with_texture(WHITE);
    picture.add_rect_with_uv(
        everywhere(),
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    let pixels = drawn(picture, &textures, everywhere());
    let row: Vec<u8> = pixels[..16]
        .iter()
        .map(|pixel| pixel.to_be_bytes()[1])
        .collect();
    assert!(row.is_sorted(), "{row:?}");
    assert_eq!((row[0], row[15]), (0, 255));
    assert!((110..=114).contains(&row[7]), "{row:?}");
}

#[test]
fn a_freed_image_is_gone() {
    let mut textures = textures();
    let mut delta = TexturesDelta::default();
    delta.free.insert(WHITE);
    textures.free(&mut delta);
    assert!(textures.images.is_empty());
}
