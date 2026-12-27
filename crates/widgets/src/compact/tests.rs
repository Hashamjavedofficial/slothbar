use std::time::Duration;

use slothbar_core::history::History;
use slothbar_core::layout::{Arrangement, GraphStyle, Layout, Metric, MetricItem, Placement, Rgb};
use slothbar_core::sample::MemorySample;
use slothbar_core::settings::Settings;
use slothbar_core::{Clock, ManualClock, Snapshot, Timestamp, Topic, Update};
use slothbar_theme::Mode;

use super::*;

mod states;

struct Series(History<f64>);

impl HistorySource for Series {
    fn with_series(&self, _: Metric, read: &mut dyn FnMut(Option<&History<f64>>)) {
        read(Some(&self.0));
    }
}

fn style(scale: f32, points: f32, bar: BarSide) -> StripStyle {
    StripStyle::new(
        &Layout::default(),
        *Mode::Dark.palette(),
        scale,
        (points * scale) as i32,
        bar,
    )
}

fn cell_with(item: MetricItem, value: &str, unit: Option<&str>) -> Cell {
    let empty = cells(
        &Layout {
            items: vec![item],
            ..Layout::default()
        },
        &Snapshot::default(),
        &(),
        ManualClock::new(0).now(),
        &Settings::default(),
    );
    Cell {
        value: value.to_owned(),
        unit: unit.map(str::to_owned),
        available: true,
        ..empty.into_iter().next().expect("one visible item")
    }
}

fn default_cells(cpu: &str, down: &str) -> Vec<Cell> {
    let item = |metric| MetricItem::new(metric, Placement::FarLeft);
    vec![
        cell_with(item(Metric::Cpu), cpu, None),
        cell_with(item(Metric::Memory), "38%", None),
        cell_with(item(Metric::Download), down, Some("Mbps")),
        cell_with(item(Metric::Upload), "8.2", Some("Mbps")),
    ]
}

#[test]
fn neighbors_do_not_move_when_values_change() {
    let mut renderer = StripRenderer::new();
    for bar in [BarSide::Top, BarSide::Right] {
        let style = style(1.25, 48.0, bar);
        for detail in Detail::ALL {
            let small = renderer.draw(
                &default_cells("1%", "0.1"),
                detail,
                &style,
                Interaction::default(),
            );
            let large = renderer.draw(
                &default_cells("100%", "888.8"),
                detail,
                &style,
                Interaction::default(),
            );
            assert_eq!(small.targets, large.targets);
        }
    }
}

#[test]
fn less_detail_never_takes_more_room() {
    let mut renderer = StripRenderer::new();
    let mut cells = default_cells("24%", "32.4");
    cells[0].graph = Some(Vec::new());
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        for (points, bar) in [
            (48.0, BarSide::Top),
            (32.0, BarSide::Bottom),
            (60.0, BarSide::Left),
        ] {
            let style = style(scale, points, bar);
            let lengths = Detail::ALL.map(|detail| renderer.length(&cells, detail, &style));
            assert!(
                lengths.is_sorted_by(|a, b| a >= b),
                "{lengths:?} at {scale} {bar:?}"
            );
        }
    }
}

#[test]
fn every_metric_has_its_own_target_that_is_large_enough_and_inside() {
    let mut renderer = StripRenderer::new();
    for (points, bar) in [
        (48.0, BarSide::Top),
        (32.0, BarSide::Top),
        (60.0, BarSide::Left),
    ] {
        for scale in [1.0, 1.5, 2.0] {
            let style = style(scale, points, bar);
            let drawing = renderer.draw(
                &default_cells("24%", "32.4"),
                Detail::Tight,
                &style,
                Interaction::default(),
            );
            assert_eq!(
                drawing.pixels.len(),
                (drawing.width * drawing.height * 4) as usize
            );
            let metrics: Vec<_> = drawing.targets.iter().map(|(metric, _)| *metric).collect();
            assert_eq!(
                metrics,
                [
                    Metric::Cpu,
                    Metric::Memory,
                    Metric::Download,
                    Metric::Upload
                ]
            );
            for (index, (metric, [x, y, width, height])) in drawing.targets.iter().enumerate() {
                let least = (24.0 * scale) as i32;
                assert!(*width >= least && *height >= least, "{metric:?} is small");
                assert!(*x >= 0 && *y >= 0);
                assert!(x + width <= drawing.width && y + height <= drawing.height);
                for (other, [ox, oy, owidth, oheight]) in &drawing.targets[..index] {
                    let apart = *x >= ox + owidth
                        || *ox >= x + width
                        || *y >= oy + oheight
                        || *oy >= y + height;
                    assert!(apart, "{metric:?} overlaps {other:?}");
                }
            }
        }
    }
}

#[test]
fn text_stays_inside_its_picture() {
    // A cut-off glyph would leave ink on the outermost column or row.
    let mut renderer = StripRenderer::new();
    for (points, bar) in [
        (48.0, BarSide::Top),
        (32.0, BarSide::Top),
        (60.0, BarSide::Left),
    ] {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let drawing = renderer.draw(
                &default_cells("100%", "888.8"),
                Detail::Values,
                &style(scale, points, bar),
                Interaction::default(),
            );
            let alpha = |x: i32, y: i32| drawing.pixels[((y * drawing.width + x) * 4 + 3) as usize];
            for x in 0..drawing.width {
                assert!(
                    alpha(x, 0) <= 1 && alpha(x, drawing.height - 1) <= 1,
                    "{bar:?} {scale}"
                );
            }
            for y in 0..drawing.height {
                assert!(
                    alpha(0, y) <= 1 && alpha(drawing.width - 1, y) <= 1,
                    "{bar:?} {scale}"
                );
            }
        }
    }
}

#[test]
fn an_empty_background_still_receives_clicks() {
    let mut renderer = StripRenderer::new();
    let drawing = renderer.draw(
        &default_cells("24%", "32.4"),
        Detail::Values,
        &style(1.0, 48.0, BarSide::Top),
        Interaction::default(),
    );
    assert!(
        drawing
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] > 0)
    );
}

#[test]
fn a_missing_value_says_so_and_never_shows_zero() {
    let shown = cells(
        &Layout::default(),
        &Snapshot::default(),
        &(),
        ManualClock::new(0).now(),
        &Settings::default(),
    );
    assert!(
        shown
            .iter()
            .all(|cell| !cell.available && !cell.value.contains('0'))
    );
    assert_eq!(shown[0].name, "Processor use: No reading");
}

#[test]
fn names_carry_the_value_and_decimals_follow_the_item() {
    let clock = ManualClock::new(0);
    let mut snapshot = Snapshot::default();
    let sample = MemorySample {
        total: 1000,
        used: 384,
        ..MemorySample::default()
    };
    snapshot.apply(&Update {
        topic: Topic::Memory,
        at: clock.now(),
        took: Duration::ZERO,
        result: Ok(sample.into()),
    });
    let layout = Layout {
        items: vec![MetricItem {
            decimals: Some(1),
            ..MetricItem::new(Metric::Memory, Placement::FarLeft)
        }],
        ..Layout::default()
    };
    let shown = cells(&layout, &snapshot, &(), clock.now(), &Settings::default());
    assert_eq!(shown[0].value, "38.4%");
    assert_eq!(shown[0].name, "Memory use 38.4%");
}

#[test]
fn groups_keep_layout_order_and_skip_hidden_items() {
    let item = MetricItem::new;
    let layout = Layout {
        items: vec![
            item(Metric::Cpu, Placement::FarLeft),
            item(Metric::Download, Placement::NearNotifications),
            item(Metric::Gpu, Placement::Hidden),
            item(Metric::Memory, Placement::FarLeft),
        ],
        ..Layout::default()
    };
    let groups = groups(&layout);
    assert_eq!(groups[0].placement, Placement::FarLeft);
    assert_eq!(groups[0].cells, 0..2);
    assert_eq!(groups[1].cells, 2..3);
}

#[test]
fn a_pause_in_measuring_leaves_a_gap_in_the_graph() {
    let clock = ManualClock::new(0);
    let mut history = History::new(100);
    for second in 0..60_u64 {
        if !(20..40).contains(&second) {
            history.push(clock.now(), 50.0);
        }
        clock.advance(Duration::from_secs(1));
    }
    let layout = Layout {
        items: vec![MetricItem {
            graph: true,
            ..MetricItem::new(Metric::Cpu, Placement::FarLeft)
        }],
        ..Layout::default()
    };
    let shown = cells(
        &layout,
        &Snapshot::default(),
        &Series(history),
        clock.now(),
        &Settings::default(),
    );
    let points = shown[0].graph.as_ref().expect("has a graph");
    assert_eq!(points.len(), 40);
    assert_eq!(points.iter().filter(|point| point.breaks).count(), 1);
    assert!(points.iter().all(|point| (0.0..=1.0).contains(&point.x)));
}

#[test]
fn a_slow_refresh_holds_the_value_but_not_a_failure() {
    let clock = ManualClock::new(0);
    let item = MetricItem {
        refresh_millis: Some(5000),
        ..MetricItem::new(Metric::Cpu, Placement::FarLeft)
    };
    let mut throttle = Throttle::default();
    let mut show = |value: &str, available, now: Timestamp| {
        let mut shown = [Cell {
            available,
            ..cell_with(item.clone(), value, None)
        }];
        throttle.apply(&mut shown, now);
        shown[0].value.clone()
    };
    assert_eq!(show("1%", true, clock.now()), "1%");
    clock.advance(Duration::from_secs(1));
    assert_eq!(show("2%", true, clock.now()), "1%");
    assert_eq!(show("n/a", false, clock.now()), "n/a");
    assert_eq!(show("3%", true, clock.now()), "3%");
    clock.advance(Duration::from_millis(4950));
    assert_eq!(show("4%", true, clock.now()), "4%");
}

#[test]
fn a_custom_color_and_the_open_state_change_the_picture() {
    let mut renderer = StripRenderer::new();
    let style = style(1.0, 48.0, BarSide::Top);
    let color = Rgb([250, 10, 20]);
    let item = MetricItem {
        color: Some(color),
        ..MetricItem::new(Metric::Cpu, Placement::FarLeft)
    };
    let cells = [cell_with(item, "24%", None)];
    let open = Interaction {
        open: Some(Metric::Cpu),
        ..Interaction::default()
    };
    let drawing = renderer.draw(&cells, Detail::Values, &style, open);
    assert_eq!(
        drawing.pixels[..4],
        [250, 10, 20, 255],
        "the bar at the top"
    );
}

#[test]
fn the_floating_widget_is_a_solid_panel_in_every_arrangement() {
    let cells = default_cells("24%", "32.4");
    let mut renderer = StripRenderer::new();
    for arrangement in [
        Arrangement::Horizontal,
        Arrangement::Vertical,
        Arrangement::Compact,
    ] {
        let mut layout = Layout {
            background_opacity: 0,
            ..Layout::default()
        };
        layout.floating.arrangement = arrangement;
        let style = StripStyle::floating(&layout, *Mode::Dark.palette(), 1.5);
        let drawing = renderer.draw(&cells, Detail::Graphs, &style, Interaction::default());
        assert!(drawing.pixels.chunks(4).all(|pixel| pixel[3] == 255));
        assert_eq!(drawing.targets.len(), 4);
        assert_eq!(
            drawing.height > drawing.width,
            arrangement == Arrangement::Vertical
        );
        for (_, [x, y, width, height]) in &drawing.targets {
            assert!(*x > 0 && *y > 4);
            assert!(x + width < drawing.width && y + height < drawing.height);
        }
        layout.floating.opacity = 40;
        let style = StripStyle::floating(&layout, *Mode::Dark.palette(), 1.5);
        let faint = renderer.draw(&cells, Detail::Graphs, &style, Interaction::default());
        let opacity = faint.pixels.chunks(4).map(|pixel| pixel[3]);
        assert_eq!(opacity.min(), Some(102));
    }
}

#[test]
fn the_view_in_a_window_reports_clicks_on_the_metric_under_the_pointer() {
    let cells = default_cells("24%", "32.4");
    let context = egui::Context::default();
    let mut view = StripView::default();
    let mut activated = Vec::new();
    let mut at = egui::Pos2::ZERO;
    let press = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for frame in 0..5 {
        let input = egui::RawInput {
            events: match frame {
                2 => vec![egui::Event::PointerMoved(at)],
                3 => vec![press(at, true), press(at, false)],
                _ => Vec::new(),
            },
            ..egui::RawInput::default()
        };
        let mut output = context.run_ui(input, |ui| {
            let style = style(ui.pixels_per_point(), 48.0, BarSide::Top);
            let corner = ui.cursor().min;
            let drawn =
                StripRenderer::new().draw(&cells, Detail::Values, &style, Interaction::default());
            let [x, y, width, height] = drawn.targets[1].1.map(|value| value as f32);
            at = corner + egui::vec2(x + width / 2.0, y + height / 2.0) / ui.pixels_per_point();
            activated.extend(view.show(ui, &cells, Detail::Values, &style, None));
        });
        output.textures_delta.clear();
    }
    assert_eq!(activated, [Metric::Memory]);
}

/// Draws every state for a person to look at:
/// `cargo test -p slothbar-widgets pictures -- --ignored`, then open the files it names.
#[test]
#[ignore = "writes pictures for review"]
fn pictures() {
    let directory = std::env::temp_dir().join("slothbar-strip");
    std::fs::create_dir_all(&directory).expect("creates the folder");
    let save = |name: &str, drawing: &Drawing| {
        let mut file = format!("P6 {} {} 255\n", drawing.width, drawing.height).into_bytes();
        for pixel in drawing.pixels.as_chunks::<4>().0 {
            file.extend(&pixel[..3]);
        }
        let path = directory.join(format!("{name}.ppm"));
        std::fs::write(&path, file).expect("writes the picture");
        println!("{}", path.display());
    };
    let mut renderer = StripRenderer::new();
    let wave = |phase: f32| {
        Some(
            (0..60)
                .map(|index| GraphPoint {
                    x: index as f32 / 59.0,
                    y: 0.35 + 0.25 * (index as f32 / 5.0 + phase).sin(),
                    breaks: index == 30,
                })
                .collect::<Vec<_>>(),
        )
    };
    let mut shown = default_cells("24%", "32.4");
    for (cell, phase) in shown.iter_mut().take(2).zip([0.0, 2.0]) {
        cell.graph = wave(phase);
        cell.item.graph = true;
    }
    shown[1].item.graph_style = GraphStyle::Bars;
    shown[0].item.icon = true;
    shown.insert(
        1,
        Cell {
            available: false,
            ..cell_with(
                MetricItem::new(Metric::Gpu, Placement::FarLeft),
                "n/a",
                None,
            )
        },
    );
    shown.push(cell_with(
        MetricItem::new(Metric::Disk, Placement::FarLeft),
        "11.0",
        Some("MB/s"),
    ));
    let interaction = Interaction {
        hovered: Some(Metric::Disk),
        focused: Some(Metric::Gpu),
        open: Some(Metric::Cpu),
    };
    for mode in [Mode::Light, Mode::Dark, Mode::HighContrast] {
        for scale in [1.0, 1.5, 2.0] {
            for (name, points, bar) in [
                ("bottom", 48.0, BarSide::Top),
                ("small", 32.0, BarSide::Top),
                ("left", 60.0, BarSide::Right),
            ] {
                for detail in Detail::ALL {
                    let style = StripStyle {
                        palette: *mode.palette(),
                        opacity: 1.0,
                        ..style(scale, points, bar)
                    };
                    let drawing = renderer.draw(&shown, detail, &style, interaction);
                    save(&format!("{name}-{mode:?}-{scale}-{detail:?}"), &drawing);
                }
            }
        }
        for arrangement in [Arrangement::Horizontal, Arrangement::Vertical] {
            let layout = Layout {
                arrangement,
                ..Layout::default()
            };
            let style = StripStyle::floating(&layout, *mode.palette(), 2.0);
            let drawing = renderer.draw(&shown, Detail::Graphs, &style, interaction);
            save(&format!("floating-{arrangement:?}-{mode:?}"), &drawing);
        }
    }
}
