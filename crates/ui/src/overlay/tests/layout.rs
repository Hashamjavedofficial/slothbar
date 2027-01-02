//! Reads what a surface paints, and checks that people can read it too: nothing cut off, nothing
//! on top of other text, enough contrast, at every size, scale and theme.

use std::fmt::Write as _;

use egui::{Color32, Shape};

use super::super::ending::EndQuestion;
use super::super::table::RowId;
use super::*;

/// One painted line of text.
#[derive(Clone, Debug)]
struct Text {
    words: String,
    /// The space it takes, without the empty part above and below the letters.
    ink: Rect,
    clip: Rect,
    color: Color32,
    /// The last opaque color painted behind the middle of its visible part.
    behind: Color32,
    size: f32,
}

/// What the screen shows: its texts, and where the surface with the given size is.
fn painted(screen: &Screen, size: egui::Vec2) -> (Rect, Vec<Text>) {
    fn visit(shape: &Shape, clip: Rect, fills: &mut Vec<(Rect, Color32)>, texts: &mut Vec<Text>) {
        match shape {
            Shape::Vec(shapes) => {
                for shape in shapes {
                    visit(shape, clip, fills, texts);
                }
            }
            Shape::Rect(rect) if rect.fill.a() == 255 => {
                fills.push((rect.rect.intersect(clip), rect.fill));
            }
            Shape::Text(text) if !text.galley.text().trim().is_empty() => {
                let ink = text.visual_bounding_rect();
                let format = &text.galley.job.sections[0].format;
                let color = match text.override_text_color {
                    Some(color) => color,
                    None if format.color == Color32::PLACEHOLDER => text.fallback_color,
                    None => format.color,
                };
                let behind = fills
                    .iter()
                    .rev()
                    .find(|(area, _)| area.contains(ink.intersect(clip).center()))
                    .map_or(Color32::TRANSPARENT, |(_, fill)| *fill);
                texts.push(Text {
                    words: text
                        .galley
                        .rows
                        .iter()
                        .map(|row| row.text())
                        .collect::<Vec<_>>()
                        .join(" / "),
                    ink,
                    clip,
                    color: color.gamma_multiply(text.opacity_factor),
                    behind,
                    size: format.font_id.size,
                });
            }
            _ => {}
        }
    }
    let (mut fills, mut texts) = (Vec::new(), Vec::new());
    for shape in &screen.shapes {
        visit(&shape.shape, shape.clip_rect, &mut fills, &mut texts);
    }
    let surface = fills
        .iter()
        .find(|(area, _)| (area.size() - size).length() <= 2.0)
        .expect("the surface has a background");
    (surface.0, texts)
}

/// Contrast as WCAG 2 defines it.
fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |color: Color32| {
        let linear = egui::Rgba::from(color);
        0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
    };
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// Everything that makes a surface hard to read, as sentences.
fn problems(screen: &Screen, size: egui::Vec2) -> Vec<String> {
    let (surface, texts) = painted(screen, size);
    assert!(!texts.is_empty(), "nothing was painted");
    let mut found = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        let visible = text.ink.intersect(text.clip);
        // Rows scrolled out of the table are not visible at all, and those at its edge partly.
        if !visible.is_positive() {
            continue;
        }
        let name = &text.words;
        if text.ink.left() < surface.left() || text.ink.right() > surface.right() {
            found.push(format!("\"{name}\" leaves the surface"));
        }
        if text.ink.left() < text.clip.left() - 0.5 || text.ink.right() > text.clip.right() + 0.5 {
            found.push(format!("\"{name}\" is cut off at the side"));
        }
        if text.size < slothbar_theme::tokens::text::AXIS {
            found.push(format!("\"{name}\" is only {} points high", text.size));
        }
        let ratio = contrast(text.color, text.behind);
        if ratio < 4.5 {
            found.push(format!("\"{name}\" has a contrast of only {ratio:.2}"));
        }
        for other in &texts[..index] {
            let shared = visible.intersect(other.ink.intersect(other.clip));
            if shared.width() > 0.5 && shared.height() > 0.5 {
                found.push(format!("\"{}\" and \"{name}\" overlap", other.words));
            }
        }
    }
    found
}

const SIZES: [egui::Vec2; 6] = [
    vec2(340.0, 320.0),
    vec2(340.0, 560.0),
    vec2(420.0, 440.0),
    vec2(420.0, 560.0),
    vec2(560.0, 520.0),
    vec2(1000.0, 800.0),
];
const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

/// Opens every surface at every size, scale and theme, after `prepare`, and collects problems.
#[track_caller]
fn check(sizes: &[egui::Vec2], scales: &[f32], modes: &[Mode], prepare: &dyn Fn(&mut Screen)) {
    let mut found: Vec<(String, String)> = Vec::new();
    for mode in modes {
        for scale in scales {
            for size in sizes {
                for metric in METRICS.into_iter().map(Some).chain([None]) {
                    let mut screen = Screen::new();
                    screen.mode = *mode;
                    screen.scale = *scale;
                    // Without it, the first frames are partly transparent.
                    screen.settings.reduced_motion = true;
                    slothbar_theme::apply(&screen.ctx, *mode, Density::Compact, true);
                    prepare(&mut screen);
                    let place = Rect::from_min_size(Pos2::ZERO, *size);
                    match metric {
                        Some(metric) => {
                            screen
                                .overlays
                                .activate(metric, Some(place.into()), screen.now);
                        }
                        None => {
                            screen.overlays.inspect(chrome());
                            screen.overlays.windows[0].opening_size = *size;
                        }
                    }
                    if let Some(ago) = screen.look_back {
                        screen.overlays.select(screen.now.monotonic - ago);
                    }
                    if screen.asking {
                        let chrome = RowId {
                            app: chrome(),
                            member: None,
                        };
                        let name = "Example Professional Photo Studio and Editor 2027";
                        let window = &mut screen.overlays.windows[0];
                        window.table.selected = Some(chrome);
                        window.question = Some(EndQuestion::about(chrome, name.to_owned()));
                    }
                    for _ in 0..3 {
                        screen.frame(Vec::new());
                    }
                    let subject = metric.map_or("Inspector".to_owned(), |it| format!("{it:?}"));
                    let place_name = format!("{subject} {}x{} {scale} {mode:?}", size.x, size.y);
                    for problem in problems(&screen, *size) {
                        found.push((format!("{subject}: {problem}"), place_name.clone()));
                    }
                }
            }
        }
    }
    let mut report = String::new();
    let mut seen = std::collections::BTreeMap::<&str, (usize, &str)>::new();
    for (problem, place) in &found {
        seen.entry(problem).or_insert((0, place)).0 += 1;
    }
    for (problem, (count, first)) in &seen {
        let _ = writeln!(report, "{problem} ({count} times, first at {first})");
    }
    assert!(seen.is_empty(), "{} problems:\n{report}", seen.len());
}

#[test]
fn everything_is_readable_at_every_size_and_scale() {
    check(&SIZES, &SCALES, &[Mode::Light], &|_| {});
}

#[test]
fn everything_is_readable_in_every_theme() {
    let modes = [Mode::Light, Mode::Dark, Mode::HighContrast];
    check(&SIZES[2..4], &[1.0], &modes, &|_| {});
}

/// Changes a topic's current sample.
macro_rules! edit {
    ($screen:expr, $topic:ident, |$sample:ident| $change:expr) => {{
        let slot = &mut $screen.snapshot.slots.$topic;
        let (at, old) = slot.last_good.take().expect("the sample has every topic");
        let mut edited = (*old).clone();
        {
            let $sample = &mut edited;
            $change;
        }
        let new = Arc::new(edited);
        slot.reading = Reading::Available(Arc::clone(&new));
        slot.last_good = Some((at, new));
    }};
}

/// A large workstation under full load, with names as long as real ones get.
fn crowded(screen: &mut Screen) {
    const GIB: u64 = 1024 * 1024 * 1024;
    let adapter = "Ethernet 10 (Example Virtual Switch, External Network, Building 7)";
    edit!(screen, cpu, |cpu| {
        cpu.model = Reading::Available(
            "Example(R) Threaded(TM) PRO 7995WX with 96 Cores and Very Long Name".to_owned(),
        );
        cpu.physical_cores = Reading::Available(96);
        cpu.utilization = Reading::Available(100.0);
        cpu.power_watts = Reading::Available(350.0);
        cpu.temperature_celsius = Reading::Available(104.0);
        let core = cpu.logical[0].clone();
        cpu.logical = vec![core; 192];
        for core in &mut cpu.logical {
            core.utilization = Reading::Available(100.0);
        }
    });
    edit!(screen, memory, |memory| {
        memory.installed = Reading::Available(2048 * GIB);
        memory.total = 2047 * GIB;
        memory.used = 1023 * GIB + GIB / 2;
        memory.available = 1023 * GIB + GIB / 2;
        memory.cached = Reading::Available(1000 * GIB + GIB / 3);
        memory.compressed = Reading::Available(1022 * GIB + GIB / 3);
        memory.swap_used = 1021 * GIB + GIB / 3;
        memory.swap_total = 2048 * GIB;
        memory.pressure = Reading::Available(slothbar_core::sample::MemoryPressure::Elevated);
    });
    edit!(screen, gpu, |gpu| {
        let device = &mut gpu.devices[0];
        device.name = "Example Graphics Professional 6000 Workstation Edition 96 GB".to_owned();
        device.utilization = Reading::Available(100.0);
        device.dedicated_used = Reading::Available(95 * GIB + GIB / 3);
        device.dedicated_total = Reading::Available(96 * GIB - GIB / 3);
        device.clock_mhz = Reading::Available(12_345);
        device.power_watts = Reading::Available(1_150.0);
        device.fan_rpm = Reading::Available(12_800);
        for kind in [
            slothbar_core::sample::GpuEngineKind::Copy,
            slothbar_core::sample::GpuEngineKind::Other,
        ] {
            let mut engine = device.engines[0].clone();
            engine.kind = kind;
            device.engines.push(engine);
        }
        for engine in &mut device.engines {
            engine.utilization = Reading::Available(100.0);
        }
    });
    edit!(screen, network, |network| {
        let busy = slothbar_core::CounterStep::Delta {
            amount: 1_249_900_000,
            elapsed: Duration::from_secs(1),
        };
        network.interfaces[0].name = adapter.to_owned();
        network.interfaces[0].received = busy;
        network.interfaces[0].transmitted = busy;
        network.interfaces[0].connected_since = Reading::Available(1_000);
        network.selection.explanation = format!("Physical adapters that lead to it: {adapter}");
    });
    edit!(screen, adapter_details, |details| {
        let details = &mut details.adapters[0];
        details.wifi_signal_percent = Reading::Available(100);
        details.link_speed = Reading::Available(slothbar_core::sample::LinkSpeed {
            receive: 2_882_000_000,
            transmit: 2_882_000_000,
        });
        let address = "2001:db8:1234:5678:9abc:def0:1234:5678";
        details.addresses = Reading::Available(vec![slothbar_core::sample::AdapterAddress {
            address: address.parse().expect("is an address"),
            prefix: 64,
        }]);
    });
    edit!(screen, processes, |table| {
        for process in &mut table.processes {
            process.cpu = Reading::Available(100.0);
            process.memory = 1023 * GIB + GIB / 2;
            process.private_memory = Reading::Available(1023 * GIB + GIB / 2);
            process.threads = Reading::Available(123_456);
            if process.key != chrome() && process.parent_pid.is_none() {
                process.name = format!(
                    "{} Background Service Host for Example.exe",
                    process.name.trim_end_matches(".exe")
                )
                .into();
                process.key.pid += 4_194_000;
            }
        }
    });
    edit!(screen, process_network, |table| {
        table.unattributed_connections = 65_535;
        for entry in &mut table.entries {
            entry.rate = Reading::Available(slothbar_core::sample::TransferRate {
                received: 124_900_000.0,
                transmitted: 124_900_000.0,
            });
            entry.received = Reading::Available(999_900_000_000);
            entry.transmitted = Reading::Available(10);
            entry.connections = Reading::Available(12_345);
        }
    });
    edit!(screen, disk_health, |health| {
        let disk = &mut health.disks[0];
        disk.name = "Example Professional Enterprise Solid State Drive 30.72 TB".to_owned();
        disk.written_bytes = Reading::Available(18_888_800_000_000_000);
        disk.temperature_celsius = Reading::Available(104.0);
        disk.media_errors = Reading::Available(4_294_967_295);
        let disk = disk.clone();
        health.disks = vec![disk; 12];
        for (index, disk) in health.disks.iter_mut().enumerate() {
            disk.id = slothbar_core::SourceId::new(format!("disk {index}"));
        }
    });
    edit!(screen, process_gpu, |table| {
        for entry in &mut table.entries {
            entry.utilization = Reading::Available(100.0);
            entry.dedicated_memory = Reading::Available(95 * GIB + GIB / 3);
        }
    });
    screen.usage = DataUsage {
        today: Reading::Available((999_900_000_000, 999_900_000_000)),
        period: Reading::Available(999_900_000_000_000),
        period_name: "27 November to 26 December".to_owned(),
        quota_left: Reading::Available(999_900_000_000),
        disk_today: Reading::Available((999_900_000_000, 999_900_000_000)),
    };
}

#[test]
fn a_crowded_computer_stays_readable() {
    check(&SIZES, &[1.0, 1.5], &[Mode::Light], &crowded);
}

#[test]
fn a_crowded_computer_stays_readable_with_long_units() {
    use slothbar_core::units::{RateUnit, UnitBase, UnitFormat};
    check(&SIZES[..4], &[1.0], &[Mode::Light], &|screen| {
        crowded(screen);
        screen.settings.units = UnitFormat {
            rate: RateUnit::Bytes,
            base: UnitBase::Binary,
            precision: 3,
            ..UnitFormat::default()
        };
    });
}

#[test]
fn every_choice_of_units_stays_readable() {
    use slothbar_core::units::{RateUnit, TemperatureUnit, UnitBase, UnitFormat};
    for precision in [0, 3] {
        for (rate, base) in [
            (RateUnit::Bits, UnitBase::Binary),
            (RateUnit::Bytes, UnitBase::Binary),
        ] {
            let units = UnitFormat {
                rate,
                base,
                precision,
                temperature: TemperatureUnit::Fahrenheit,
            };
            check(&SIZES[..4], &[1.0], &[Mode::Light], &|screen| {
                screen.settings.units = units;
            });
        }
    }
}

#[test]
fn a_past_moment_stays_readable() {
    check(&SIZES, &[1.0], &[Mode::Light, Mode::Dark], &|screen| {
        screen.record_past(300, |_, _| {});
        screen.look_back = Some(Duration::from_secs(125));
    });
}

#[test]
fn the_question_before_a_program_ends_stays_readable() {
    let ask = |screen: &mut Screen| screen.asking = true;
    let modes = [Mode::Light, Mode::Dark, Mode::HighContrast];
    check(&SIZES[..3], &[1.0, 1.5], &modes, &ask);
}

#[test]
fn lines_across_a_surface_leave_its_outline_whole() {
    for metric in METRICS.into_iter().map(Some).chain([None]) {
        let mut screen = Screen::new();
        // Without it, the first frames are partly transparent.
        screen.settings.reduced_motion = true;
        let size = SIZES[3];
        match metric {
            Some(metric) => {
                let place = Rect::from_min_size(Pos2::ZERO, size);
                screen
                    .overlays
                    .activate(metric, Some(place.into()), screen.now);
            }
            None => {
                screen.overlays.inspect(chrome());
                screen.overlays.windows[0].opening_size = size;
            }
        }
        for _ in 0..3 {
            screen.frame(Vec::new());
        }
        let (surface, _) = painted(&screen, size);
        let mut outlines = screen.shapes.iter().enumerate().filter(|(_, shape)| {
            matches!(&shape.shape, Shape::Rect(it) if it.rect == surface && !it.stroke.is_empty())
        });
        let (last, outline) = outlines.next_back().expect("the surface has an outline");
        let lines: Vec<_> = screen
            .shapes
            .iter()
            .map(|shape| {
                shape
                    .shape
                    .visual_bounding_rect()
                    .intersect(shape.clip_rect)
            })
            .enumerate()
            .filter(|(_, area)| {
                let line = area.width() >= surface.width() - 2.0 && area.height() < 5.0;
                line && area.is_positive() && surface.expand(1.0).contains_rect(*area)
            })
            .collect();
        assert!(!lines.is_empty(), "{metric:?}: no lines across it");
        let repaired = outline.clip_rect.y_range();
        for (index, area) in lines {
            assert!(
                index < last && repaired.contains(area.top()) && repaired.contains(area.bottom()),
                "{metric:?}: {area:?} covers the outline"
            );
        }
    }
}
