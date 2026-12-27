//! Measures finished pictures: people must be able to read a metric and see its state in every
//! theme.

use super::*;

const MODES: [Mode; 3] = [Mode::Light, Mode::Dark, Mode::HighContrast];

/// Contrast as WCAG 2 defines it.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let luminance = |[red, green, blue]: [u8; 3]| {
        let linear = egui::Rgba::from(egui::Color32::from_rgb(red, green, blue));
        0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
    };
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// The colors within an area of an opaque picture, with the most frequent one first.
fn colors(drawing: &Drawing, [left, top, width, height]: [i32; 4]) -> Vec<[u8; 3]> {
    let mut counts = std::collections::HashMap::<[u8; 3], usize>::new();
    for y in top..top + height {
        for x in left..left + width {
            let at = ((y * drawing.width + x) * 4) as usize;
            let [red, green, blue, alpha] = drawing.pixels[at..at + 4] else {
                unreachable!("four bytes")
            };
            assert_eq!(alpha, 255);
            *counts.entry([red, green, blue]).or_default() += 1;
        }
    }
    let mut colors: Vec<_> = counts.into_iter().collect();
    colors.sort_by_key(|(color, count)| (std::cmp::Reverse(*count), *color));
    colors.into_iter().map(|(color, _)| color).collect()
}

fn states() -> [(&'static str, Interaction); 4] {
    let cpu = Some(Metric::Cpu);
    let rest = Interaction::default();
    [
        ("at rest", rest),
        (
            "hovered",
            Interaction {
                hovered: cpu,
                ..rest
            },
        ),
        (
            "focused",
            Interaction {
                focused: cpu,
                ..rest
            },
        ),
        ("open", Interaction { open: cpu, ..rest }),
    ]
}

fn panel(mode: Mode, scale: f32) -> StripStyle {
    let mut layout = Layout::default();
    layout.floating.arrangement = Arrangement::Horizontal;
    layout.floating.opacity = 100;
    StripStyle::floating(&layout, *mode.palette(), scale)
}

#[test]
fn labels_and_values_have_enough_contrast_in_every_state_and_theme() {
    // Two pixels per point leave a pixel of pure text color in every stroke.
    let mut renderer = StripRenderer::new();
    for mode in MODES {
        for available in [true, false] {
            let mut shown = default_cells("24%", "32.4");
            shown[0].available = available;
            for (state, interaction) in states() {
                let drawing = renderer.draw(&shown, Detail::Values, &panel(mode, 2.0), interaction);
                let (_, [x, y, width, height]) = drawing.targets[0];
                // Leave out the bar and the focus ring at the edge.
                let inset = 8;
                let half = height / 2 - inset;
                for (part, top) in [("label", y + inset), ("value", y + height / 2)] {
                    let area = [x + inset, top, width - 2 * inset, half];
                    let colors = colors(&drawing, area);
                    let best = colors
                        .iter()
                        .map(|color| contrast(*color, colors[0]))
                        .fold(1.0, f32::max);
                    assert!(
                        best >= 4.5,
                        "{mode:?}, {state}, available {available}: the {part} has {best:.2}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_state_looks_different_in_every_theme() {
    let mut renderer = StripRenderer::new();
    let shown = default_cells("24%", "32.4");
    let mut same = Vec::new();
    for mode in MODES {
        let drawings = states().map(|(state, interaction)| {
            let drawing = renderer.draw(&shown, Detail::Values, &panel(mode, 2.0), interaction);
            (state, drawing.pixels)
        });
        for (index, (state, pixels)) in drawings.iter().enumerate() {
            for (other, others) in &drawings[..index] {
                if pixels == others {
                    same.push(format!("{mode:?}: {state} looks like {other}"));
                }
            }
        }
    }
    assert!(same.is_empty(), "{same:#?}");
}

#[test]
fn numbers_in_a_row_share_a_baseline_at_every_scale() {
    // The lowest row with ink of each value, seen on digits without a descender.
    let mut renderer = StripRenderer::new();
    let shown = [
        cell_with(MetricItem::new(Metric::Cpu, Placement::FarLeft), "24", None),
        cell_with(
            MetricItem::new(Metric::Memory, Placement::FarLeft),
            "81",
            None,
        ),
        cell_with(
            MetricItem::new(Metric::Battery, Placement::FarLeft),
            "100",
            None,
        ),
    ];
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        let style = panel(Mode::Dark, scale);
        let drawing = renderer.draw(&shown, Detail::Values, &style, Interaction::default());
        let lowest = |[x, y, width, height]: [i32; 4]| {
            (y..y + height)
                .rev()
                .find(|row| colors(&drawing, [x, *row, width, 1]).len() > 1)
        };
        let lines: Vec<_> = drawing
            .targets
            .iter()
            .map(|(_, area)| lowest(*area).expect("the value is painted"))
            .collect();
        let spread = lines.iter().max().zip(lines.iter().min());
        // Round digits reach slightly below the line.
        assert!(
            spread.is_some_and(|(low, high)| low - high <= 1),
            "{scale}: {lines:?}"
        );
    }
}
