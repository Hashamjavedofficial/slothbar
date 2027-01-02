//! Opens and closes every overlay many times and looks at what stays behind.

use std::error::Error;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, vec2};
use slothbar_core::layout::Metric;
use slothbar_core::overlay::OverlaySettings;
use slothbar_core::speed::SpeedTestStatus;
use slothbar_core::{Reading, Topic};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{AppSpeeds, DataUsage, Inputs, Overlays, Series};

use crate::usage::{Reader, Usage};
use crate::workload::Harness;

const METRICS: [Metric; 4] = [Metric::Cpu, Metric::Gpu, Metric::Memory, Metric::Download];

/// What stays measured while every overlay is closed.
const STRIP: [Topic; 4] = [Topic::Network, Topic::Cpu, Topic::Memory, Topic::Gpu];

/// The overlays with live measurements, laid out for a screen that does not exist.
struct Screen {
    harness: Harness,
    context: egui::Context,
    overlays: Overlays,
}

impl Screen {
    fn new() -> Result<Self, Box<dyn Error>> {
        let harness = Harness::start()?;
        let context = egui::Context::default();
        slothbar_theme::install_fonts(&context);
        slothbar_theme::apply(&context, Mode::Dark, Density::Compact, true);
        Ok(Self {
            overlays: Overlays::new(harness.engine.demand(), OverlaySettings::default()),
            context,
            harness,
        })
    }

    fn frame(&mut self) {
        let Self {
            harness,
            context,
            overlays,
        } = self;
        let now = harness.clock.now();
        let snapshot = harness.engine.snapshot();
        let history = |series: &Series| {
            harness.engine.with_history(|history| {
                match series {
                    Series::Metric(metric) => history.series(*metric),
                    Series::Gpu(device) => history.gpu(device),
                }
                .map(|series| series.iter().copied().collect())
                .unwrap_or_default()
            })
        };
        let usage = DataUsage::default();
        let speed_test = SpeedTestStatus::default();
        let inputs = Inputs {
            snapshot: &snapshot,
            now,
            settings: &harness.settings,
            mode: Mode::Dark,
            density: Density::Compact,
            history: &history,
            activity: Some(&harness.activity),
            catalog: None,
            usage: &usage,
            speed_test: &speed_test,
            app_speeds: AppSpeeds::NotOffered,
            may_end: &|_, _| true,
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 900.0))),
            time: Some(now.monotonic.as_secs_f64()),
            ..RawInput::default()
        };
        let mut output = context.run_ui(input, |ui| {
            overlays.show(ui.ctx(), &inputs);
        });
        // There is no graphics card to send the font texture to.
        output.textures_delta.clear();
        // Turning shapes into triangles is part of every real frame.
        std::hint::black_box(context.tessellate(output.shapes, output.pixels_per_point));
    }

    fn open(&mut self, metric: Metric) {
        self.overlays
            .activate(metric, None, self.harness.clock.now());
        self.frame();
        self.frame();
    }

    fn close(&mut self) {
        self.overlays.close_all();
        self.frame();
    }
}

fn percent_known(screen: &Screen) -> bool {
    match &screen.harness.engine.snapshot().processes.reading {
        Reading::Available(table) => table
            .processes
            .iter()
            .any(|process| process.cpu.value().is_some()),
        Reading::Unavailable(_) => false,
    }
}

/// Prints how long a closed overlay needs until its list has names, and until it has processor
/// use, while only the strip is measured.
pub fn first_readings() -> Result<(), Box<dyn Error>> {
    let mut screen = Screen::new()?;
    let _demand = screen.harness.request(&STRIP);
    for round in 0..5 {
        // Long enough for the process readings of the last round to count as old.
        std::thread::sleep(Duration::from_millis(600));
        let before = screen.harness.clock.now().monotonic;
        let started = Instant::now();
        screen.open(Metric::Cpu);
        let drawn = started.elapsed();
        let fresh = |screen: &Screen| {
            let snapshot = screen.harness.engine.snapshot();
            snapshot
                .processes
                .last_good
                .as_ref()
                .is_some_and(|(at, _)| at.monotonic >= before)
        };
        let limit = started + Duration::from_secs(5);
        while !fresh(&screen) && Instant::now() < limit {
            screen.harness.changed(Some(limit));
        }
        let listed = started.elapsed();
        while !percent_known(&screen) && Instant::now() < limit {
            screen.harness.changed(Some(limit));
        }
        let complete = started.elapsed();
        println!(
            "opening {}: laid out after {:.1} ms, process list after {:.0} ms, processor use after {:.0} ms",
            round + 1,
            drawn.as_secs_f64() * 1e3,
            listed.as_secs_f64() * 1e3,
            complete.as_secs_f64() * 1e3,
        );
        screen.close();
    }
    screen.harness.engine.shutdown(Duration::from_secs(2));
    Ok(())
}

/// Memory that one opened overlay may leave behind, in kilobytes, before it counts as a leak. The
/// record of the busiest processes grows during the test too, by less than this.
const MAX_GROWTH: f64 = 2.0;
/// With fewer openings, the noise of the allocator hides a leak.
const ENOUGH_TO_JUDGE: u32 = 400;

/// Opens every overlay `rounds` times. Fails if threads, handles, topics or memory stay behind.
pub fn run(rounds: u32, hold: Duration) -> Result<(), Box<dyn Error>> {
    const PARTS: u32 = 5;
    let mut screen = Screen::new()?;
    let _demand = screen.harness.request(&STRIP);
    // Some system handles are opened once, by the first overlay that needs them, and then kept.
    for metric in METRICS {
        screen.open(metric);
        std::thread::sleep(Duration::from_millis(300));
        screen.close();
    }

    let own = |usage: &Usage| usage.own() as f64;
    let mut reader = Reader::new()?;
    let mut show = |label: String| -> Result<Usage, Box<dyn Error>> {
        // Let workers finish what they started.
        std::thread::sleep(Duration::from_millis(500));
        let usage = reader.read(std::process::id())?;
        let count = |value: Option<u64>| value.map_or("?".to_owned(), |value| value.to_string());
        println!(
            "{label}: {:.2} MB of its own, {} threads, {} handles",
            own(&usage) / 1048576.0,
            count(usage.threads),
            count(usage.handles),
        );
        Ok(usage)
    };
    let before = show("after a warm-up".to_owned())?;
    let mut settled = None;
    let mut opened = 0;
    for part in 1..=PARTS {
        for _ in 0..rounds.div_ceil(PARTS) {
            for metric in METRICS {
                screen.open(metric);
                std::thread::sleep(hold);
                screen.close();
            }
        }
        opened = rounds.div_ceil(PARTS) * part * METRICS.len() as u32;
        let usage = show(format!("after {opened} overlays"))?;
        // Buffers reach their size in the first part.
        settled.get_or_insert((opened, own(&usage)));
    }
    let after = show("at the end".to_owned())?;

    let demand = screen.harness.engine.demand();
    for topic in Topic::ALL {
        let expected = usize::from(STRIP.contains(topic));
        if demand.consumers(*topic) != expected {
            return Err(format!("{topic:?} is still requested").into());
        }
    }
    if after.threads > before.threads || after.handles > before.handles {
        return Err("threads or handles stayed behind".into());
    }
    if let Some((first, memory)) = settled {
        let growth = (own(&after) - memory) / f64::from(opened - first) / 1024.0;
        println!("memory left behind by each overlay: {growth:.1} KB");
        if opened >= ENOUGH_TO_JUDGE && growth > MAX_GROWTH {
            return Err("memory grows with every overlay".into());
        }
    }
    screen.harness.engine.shutdown(Duration::from_secs(2));
    Ok(())
}

/// Fills an hour of history in a moment, to see how much memory a full record needs.
pub fn full_history(processes: usize) -> Result<(), Box<dyn Error>> {
    use slothbar_core::sample::{ProcessKey, ProcessSample, ProcessTable};
    use slothbar_core::{ActivityLog, ManualClock, ObservationSink, Payload, Update};

    let mut reader = Reader::new()?;
    let mut used = || -> Result<f64, Box<dyn Error>> {
        let usage = reader.read(std::process::id())?;
        Ok(usage.own() as f64 / 1048576.0)
    };
    let log = ActivityLog::default();
    let mut recorder = log.recorder();
    let clock = ManualClock::new(0);
    let before = used()?;
    let samples = 1800_u32;
    for index in 0..samples {
        clock.advance(Duration::from_secs(2));
        let table = ProcessTable {
            processes: (0..processes)
                .map(|pid| ProcessSample {
                    key: ProcessKey {
                        pid: pid as u32,
                        start: 1,
                    },
                    name: format!("process-{pid}").into(),
                    cpu: Reading::Available(((pid * 7 + index as usize) % 100) as f32 / 100.0),
                    memory: (pid as u64 + 1) << 20,
                    ..ProcessSample::default()
                })
                .collect(),
        };
        recorder.observe(&Update {
            topic: Topic::Processes,
            at: slothbar_core::Clock::now(&clock),
            took: Duration::ZERO,
            result: Ok(Payload::Processes(table.into())),
        })?;
    }
    println!(
        "An hour of the busiest processes, {} samples: {:.1} MB",
        log.len(),
        used()? - before
    );
    Ok(())
}

/// Runs each collector by itself and prints how long one measurement takes.
pub fn collectors(count: usize) {
    use slothbar_core::Clock;
    let clock = slothbar_core::SystemClock::new();
    println!("| Collector | Middle | 95 of 100 below | Longest |\n|---|---|---|---|");
    let all = slothbar_collectors::all()
        .into_iter()
        .chain(slothbar_hardware::all())
        .chain(slothbar_network::all(&slothbar_network::Shared::default()));
    for mut collector in all {
        // The first measurements open handles and set baselines.
        for _ in 0..3 {
            let _ = collector.collect(clock.now());
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut times: Vec<f64> = (0..count.max(1))
            .map(|_| {
                std::thread::sleep(Duration::from_millis(20));
                let started = Instant::now();
                let _ = std::hint::black_box(collector.collect(clock.now()));
                started.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let at = |share: usize| times[(times.len() * share / 100).min(times.len() - 1)];
        println!(
            "| {:?} | {:.2} ms | {:.2} ms | {:.2} ms |",
            collector.topic(),
            at(50),
            at(95),
            at(100)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workload::Load;

    #[test]
    fn overlays_leave_nothing_behind() {
        run(5, Duration::from_millis(20)).expect("returns to where it started");
        // Every scenario must also stop by itself.
        for load in [Load::Nothing, Load::Strip, Load::Overlays] {
            crate::workload::run(load, Some(Duration::from_millis(50))).expect("runs");
        }
    }
}
