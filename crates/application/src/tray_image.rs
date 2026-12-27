//! The network activity indicator, drawn in code so that every size is sharp.

use slothbar_platform::tray::TrayImage;

/// Sizes in pixels that desktops ask for at common display scales.
const SIZES: [u32; 7] = [16, 20, 22, 24, 32, 36, 48];
/// Samples per pixel edge, for smooth outlines.
const SAMPLES: u32 = 4;
/// Reaches a contrast of 3:1 on both light and dark panels, because most desktops do not say
/// which one they use.
const COLOR: [u8; 3] = [58, 146, 127];
const IDLE_ALPHA: f32 = 0.45;

/// What the indicator shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// There is no reading.
    Unknown,
    /// Measuring is paused.
    Paused,
    /// Which directions carry traffic.
    Rates {
        /// Something is being received.
        down: bool,
        /// Something is being sent.
        up: bool,
    },
}

/// The indicator in every size.
pub fn icons(activity: Activity) -> Vec<TrayImage> {
    SIZES
        .iter()
        .filter_map(|&size| draw(activity, size))
        .collect()
}

fn draw(activity: Activity, size: u32) -> Option<TrayImage> {
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let step = 1.0 / (size * SAMPLES) as f32;
    for y in 0..size {
        for x in 0..size {
            let mut alpha = 0.0;
            for sample in 0..SAMPLES * SAMPLES {
                let at = |pixel: u32, sample: u32| (pixel * SAMPLES + sample) as f32 * step;
                alpha += opacity(
                    activity,
                    at(x, sample % SAMPLES) + step / 2.0,
                    at(y, sample / SAMPLES) + step / 2.0,
                );
            }
            let alpha = alpha / (SAMPLES * SAMPLES) as f32;
            rgba.extend(COLOR);
            rgba.push((alpha * 255.0).round() as u8);
        }
    }
    TrayImage::new(size, size, rgba)
}

/// Opacity at a point of the unit square.
fn opacity(activity: Activity, x: f32, y: f32) -> f32 {
    let lit = |on| if on { 1.0 } else { IDLE_ALPHA };
    match activity {
        Activity::Paused => {
            let bar = (0.2..0.4).contains(&x) || (0.6..0.8).contains(&x);
            f32::from(u8::from(bar && (0.15..0.85).contains(&y)))
        }
        Activity::Unknown if arrow(x, y) || arrow(1.0 - x, 1.0 - y) => IDLE_ALPHA,
        Activity::Rates { down, .. } if arrow(x, y) => lit(down),
        Activity::Rates { up, .. } if arrow(1.0 - x, 1.0 - y) => lit(up),
        _ => 0.0,
    }
}

/// Whether a point is inside the arrow in the left half, which points down. The other arrow is the
/// same one turned around.
fn arrow(x: f32, y: f32) -> bool {
    let from_center = (x - 0.25).abs();
    let shaft = from_center < 0.075 && (0.1..0.6).contains(&y);
    let head = (0.55..0.9).contains(&y) && from_center < (0.9 - y) * 0.62;
    shaft || head
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance([r, g, b]: [u8; 3]) -> f64 {
        let linear = |channel: u8| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    #[test]
    fn the_color_is_visible_on_light_and_dark_panels() {
        let color = luminance(COLOR);
        assert!(1.05 / (color + 0.05) >= 3.0, "on white");
        assert!((color + 0.05) / 0.05 >= 3.0, "on black");
    }

    #[test]
    fn every_state_looks_different() {
        let states = [
            Activity::Unknown,
            Activity::Paused,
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
        ];
        for (index, first) in states.iter().enumerate() {
            assert_eq!(icons(*first).len(), SIZES.len());
            for second in &states[index + 1..] {
                assert_ne!(icons(*first), icons(*second), "{first:?} and {second:?}");
            }
        }
    }
}
