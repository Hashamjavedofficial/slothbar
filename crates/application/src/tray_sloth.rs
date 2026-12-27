//! The sloth in the notification area. Its left eye lights up for downloads and its right eye for
//! uploads.
//!
//! The shapes and colors repeat `tray` in `scripts/brand/mark.py`. They are drawn here because the
//! small sizes follow the pixel grid, and the picture depends on the taskbar's colors.

use slothbar_platform::surface::ShellTheme;
use slothbar_platform::tray::TrayImage;

use crate::tray_image::Activity;

/// Sizes in pixels for display scales from 100% to 300%.
const SIZES: [u32; 6] = [16, 20, 24, 32, 40, 48];
/// Samples per pixel edge, for smooth outlines.
const SAMPLES: u32 = 4;

type Color = [u8; 3];
type Point = (f32, f32);

struct Colors {
    fur: Color,
    mask: Color,
    ink: Color,
    down: Color,
    up: Color,
    /// The fur and the ink while paused.
    off: [Color; 2],
}

const FOREST: Color = [23, 53, 43];
const DOWN: Color = [31, 99, 214];
const UP: Color = [216, 80, 47];
const ON_LIGHT: Colors = Colors {
    fur: FOREST,
    mask: [248, 245, 236],
    ink: FOREST,
    down: DOWN,
    up: UP,
    off: [[126, 129, 121]; 2],
};
const ON_DARK: Colors = Colors {
    fur: [111, 168, 146],
    mask: [244, 239, 226],
    ink: FOREST,
    down: DOWN,
    up: UP,
    off: [[122, 133, 129]; 2],
};

const fn high_contrast(fur: Color) -> Colors {
    let (black, white) = ([0; 3], [255; 3]);
    Colors {
        fur,
        mask: white,
        ink: black,
        down: black,
        up: black,
        off: [fur, black],
    }
}

/// Measurements for one pixel grid.
struct Grid {
    side: f32,
    /// Center, then half the width and height.
    face: [f32; 4],
    /// Distance from the center, height, radius, line width and radius of the pupil.
    eye: [f32; 5],
    /// Height, then half the width and height.
    nose: [f32; 3],
}

const GRIDS: [Grid; 4] = [
    Grid {
        side: 16.0,
        face: [8.0, 8.5, 7.0, 6.0],
        eye: [3.3, 8.0, 2.0, 1.5, 0.75],
        nose: [11.4, 1.1, 0.8],
    },
    Grid {
        side: 20.0,
        face: [10.0, 10.5, 8.7, 7.5],
        eye: [4.0, 10.0, 2.5, 1.7, 0.95],
        nose: [14.1, 1.3, 0.95],
    },
    Grid {
        side: 24.0,
        face: [12.0, 12.6, 10.4, 9.0],
        eye: [4.7, 12.0, 3.0, 1.9, 1.1],
        nose: [16.9, 1.6, 1.1],
    },
    Grid {
        side: 32.0,
        face: [16.0, 16.8, 13.8, 12.0],
        eye: [6.1, 16.0, 4.0, 2.3, 1.4],
        nose: [22.4, 2.0, 1.4],
    },
];

/// The icon in every size, for a taskbar with these colors.
pub fn icons(activity: Activity, taskbar: ShellTheme) -> Vec<TrayImage> {
    let colors = match taskbar {
        ShellTheme::Light => ON_LIGHT,
        ShellTheme::Dark => ON_DARK,
        ShellTheme::HighContrast { background, .. } => {
            let sum: u32 = background.into_iter().map(u32::from).sum();
            high_contrast(if sum > 382 { [0; 3] } else { [255; 3] })
        }
    };
    SIZES
        .iter()
        .filter_map(|&size| draw(activity, &colors, size))
        .collect()
}

fn draw(activity: Activity, colors: &Colors, size: u32) -> Option<TrayImage> {
    // 40 and 48 pixels double the grids for 20 and 24.
    let grid = GRIDS
        .iter()
        .rev()
        .find(|grid| size.is_multiple_of(grid.side as u32))?;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let step = grid.side / (size * SAMPLES) as f32;
    let total = SAMPLES * SAMPLES;
    for y in 0..size {
        for x in 0..size {
            let (mut sum, mut covered) = ([0; 3], 0);
            for sample in 0..total {
                let at = |pixel: u32, sample: u32| (pixel * SAMPLES + sample) as f32 * step;
                let point = (
                    at(x, sample % SAMPLES) + step / 2.0,
                    at(y, sample / SAMPLES) + step / 2.0,
                );
                if let Some(color) = color_at(grid, colors, activity, point) {
                    covered += 1;
                    for (sum, channel) in sum.iter_mut().zip(color) {
                        *sum += u32::from(channel);
                    }
                }
            }
            rgba.extend(sum.map(|sum| (sum / covered.max(1)) as u8));
            rgba.push((covered * 255 / total) as u8);
        }
    }
    TrayImage::new(size, size, rgba)
}

/// The topmost shape at a point, or nothing outside the head.
fn color_at(grid: &Grid, colors: &Colors, activity: Activity, point: Point) -> Option<Color> {
    let paused = activity == Activity::Paused;
    let middle = grid.side / 2.0;
    if !in_ellipse(point, (middle, middle), (middle, middle * 0.96)) {
        return None;
    }
    let (fur, ink) = if paused {
        (colors.off[0], colors.off[1])
    } else {
        (colors.fur, colors.ink)
    };
    let [center_x, center_y, half_width, half_height] = grid.face;
    // The face is a little smaller, to leave a visible ring of fur.
    let point = (
        center_x + (point.0 - center_x) / 0.9,
        center_y + (point.1 - center_y) / 0.9,
    );
    let [distance, eye_y, radius, line, pupil] = grid.eye;
    let (down, up) = match activity {
        Activity::Rates { down, up } => (down, up),
        Activity::Unknown | Activity::Paused => (false, false),
    };
    let [nose_y, nose_width, nose_height] = grid.nose;
    if in_ellipse(point, (center_x, nose_y), (nose_width, nose_height)) {
        return Some(ink);
    }
    for (side, busy, color) in [(-1.0, down, colors.down), (1.0, up, colors.up)] {
        let eye = (center_x + side * distance, eye_y);
        if busy && in_dome(point, eye, radius + line / 2.0, radius * 0.7) {
            return Some(color);
        }
        let stripe = (
            (eye.0 + side * radius * 0.9, eye_y + radius * 0.55),
            (center_x + side * (half_width - 0.4), eye_y + radius * 1.15),
        );
        let drawn = to_segment(point, stripe.0, stripe.1) <= line * 1.15 / 2.0
            || if paused {
                to_lid(point, eye, radius) <= line / 2.0
            } else {
                to_arc(point, eye, radius, 16.0 * side) <= line / 2.0
                    || in_ellipse(point, (eye.0, eye_y + radius * 0.12), (pupil, pupil))
            };
        if drawn {
            return Some(ink);
        }
    }
    let on_face = in_ellipse(point, (center_x, center_y), (half_width, half_height));
    Some(if on_face { colors.mask } else { fur })
}

fn in_ellipse(point: Point, center: Point, radii: Point) -> bool {
    let (x, y) = (
        (point.0 - center.0) / radii.0,
        (point.1 - center.1) / radii.1,
    );
    x * x + y * y <= 1.0
}

/// A half circle above `center` that continues straight down by `below`.
fn in_dome(point: Point, center: Point, radius: f32, below: f32) -> bool {
    let (x, y) = (point.0 - center.0, point.1 - center.1);
    if y <= 0.0 {
        x.hypot(y) <= radius
    } else {
        x.abs() <= radius && y <= below
    }
}

fn to_segment(point: Point, from: Point, to: Point) -> f32 {
    let (along_x, along_y) = (to.0 - from.0, to.1 - from.1);
    let length = along_x * along_x + along_y * along_y;
    let share = ((point.0 - from.0) * along_x + (point.1 - from.1) * along_y) / length;
    let share = share.clamp(0.0, 1.0);
    (point.0 - from.0 - share * along_x).hypot(point.1 - from.1 - share * along_y)
}

/// Distance to the open eye: an arc of 210 degrees over the top, turned by `tilt` degrees.
fn to_arc(point: Point, center: Point, radius: f32, tilt: f32) -> f32 {
    let start = 165.0 + tilt;
    let (x, y) = (point.0 - center.0, point.1 - center.1);
    let angle = (y.atan2(x).to_degrees() - start).rem_euclid(360.0);
    if angle <= 210.0 {
        return (x.hypot(y) - radius).abs();
    }
    let end = |degrees: f32| {
        let (sine, cosine) = degrees.to_radians().sin_cos();
        (x - radius * cosine).hypot(y - radius * sine)
    };
    end(start).min(end(start + 210.0))
}

/// Distance to the closed eye, a shallow curve.
fn to_lid(point: Point, eye: Point, radius: f32) -> f32 {
    let at = |step: u8| {
        let share = f32::from(step) / 6.0;
        (
            eye.0 + radius * (2.0 * share - 1.0),
            eye.1 + radius * 1.8 * share * (1.0 - share),
        )
    };
    (0..6)
        .map(|step| to_segment(point, at(step), at(step + 1)))
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATES: [Activity; 5] = [
        Activity::Rates {
            down: false,
            up: false,
        },
        Activity::Rates {
            down: true,
            up: false,
        },
        Activity::Rates {
            down: false,
            up: true,
        },
        Activity::Rates {
            down: true,
            up: true,
        },
        Activity::Paused,
    ];

    #[test]
    fn every_state_looks_different_on_every_taskbar() {
        let high_contrast = |background| ShellTheme::HighContrast {
            background,
            text: [255, 255, 0],
            selection: [0, 0, 255],
            selection_text: [255; 3],
        };
        for theme in [
            ShellTheme::Light,
            ShellTheme::Dark,
            high_contrast([0; 3]),
            high_contrast([255; 3]),
        ] {
            for (index, first) in STATES.iter().enumerate() {
                let drawn = icons(*first, theme);
                assert_eq!(drawn.len(), SIZES.len());
                for second in &STATES[index + 1..] {
                    assert_ne!(drawn, icons(*second, theme), "{first:?} and {second:?}");
                }
            }
        }
    }

    #[test]
    fn the_left_eye_shows_downloads() {
        let blue = |image: &TrayImage| -> Vec<usize> {
            let width = image.width() as usize;
            let pixels = image.rgba().as_chunks::<4>().0.iter().enumerate();
            pixels
                .filter(|(_, [red, _, blue, _])| *blue > 180 && *red < 60)
                .map(|(index, _)| index % width)
                .collect()
        };
        for image in icons(STATES[1], ShellTheme::Dark) {
            let columns = blue(&image);
            assert!(!columns.is_empty(), "{} px", image.width());
            let middle = image.width() as usize / 2;
            assert!(columns.iter().all(|column| *column < middle));
        }
    }

    /// `cargo test -p slothbar tray_pictures -- --ignored`, then open the file it names.
    #[test]
    #[ignore = "writes pictures for review"]
    fn tray_pictures() {
        let mut rows = Vec::new();
        for (theme, back) in [(ShellTheme::Light, 238), (ShellTheme::Dark, 32)] {
            for size in 0..SIZES.len() {
                let images = STATES.map(|state| icons(state, theme).swap_remove(size));
                for y in 0..48 {
                    for image in &images {
                        for x in 0..48 {
                            let inside = x < image.width() && y < image.height();
                            let at = ((y * image.width() + x) * 4) as usize;
                            let [red, green, blue, alpha] = if inside {
                                std::array::from_fn(|part| u32::from(image.rgba()[at + part]))
                            } else {
                                [0; 4]
                            };
                            rows.extend([red, green, blue].map(|channel| {
                                ((channel * alpha + back * (255 - alpha)) / 255) as u8
                            }));
                        }
                    }
                }
            }
        }
        let path = std::env::temp_dir().join("slothbar-tray.ppm");
        let mut file =
            format!("P6 {} {} 255\n", 48 * STATES.len(), 48 * SIZES.len() * 2).into_bytes();
        file.extend(rows);
        std::fs::write(&path, file).expect("writes the picture");
        println!("{}", path.display());
    }
}
