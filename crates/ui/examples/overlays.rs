//! The metric overlays and the application inspector with invented sample data.
//!
//!     cargo run -p slothbar-ui --example overlays -- [light|dark|contrast] [VIEW ...]
//!
//! A view is `network`, `cpu`, `ram`, `gpu` or `inspector`. Without one, all of them open. Add
//! `past` to select an earlier moment, `limited` for a computer that reports little, and `small`
//! for the smallest size.

mod sample;

use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, pos2};
use slothbar_core::activity::ActivityLog;
use slothbar_core::layout::Metric;
use slothbar_core::overlay::OverlaySettings;
use slothbar_core::settings::Settings;
use slothbar_core::speed::{SpeedTestPhase, SpeedTestProgress, SpeedTestStatus, SpeedTestTrigger};
use slothbar_core::{Demand, Payload, Reading, Topic, Update};
use slothbar_theme::tokens::overlay;
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{DataUsage, Inputs, Overlays, Series};

struct Demo {
    mode: Mode,
    limited: bool,
    settings: Settings,
    overlays: Overlays,
    activity: ActivityLog,
    usage: DataUsage,
    speed_test: SpeedTestStatus,
    started: Instant,
    recorded: u64,
}

impl Demo {
    fn record(&mut self, second: i64) {
        use slothbar_core::ObservationSink;
        let at = sample::at(Duration::ZERO);
        let back = Duration::from_secs(second.unsigned_abs());
        let at = if second < 0 {
            slothbar_core::Timestamp {
                unix_millis: at.unix_millis - back.as_millis() as i64,
                monotonic: at.monotonic - back,
            }
        } else {
            sample::at(back)
        };
        let snapshot = sample::snapshot(at);
        let mut recorder = self.activity.recorder();
        for (topic, payload) in [
            (
                Topic::ProcessGpu,
                snapshot
                    .process_gpu
                    .reading
                    .value()
                    .map(|table| Payload::ProcessGpu(table.clone())),
            ),
            (
                Topic::ProcessNetwork,
                snapshot
                    .process_network
                    .reading
                    .value()
                    .map(|table| Payload::ProcessNetwork(table.clone())),
            ),
            (
                Topic::Processes,
                snapshot
                    .processes
                    .reading
                    .value()
                    .map(|table| Payload::Processes(table.clone())),
            ),
        ] {
            if let Some(payload) = payload {
                let _ = recorder.observe(&Update {
                    topic,
                    at,
                    took: Duration::ZERO,
                    result: Ok(payload),
                });
            }
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let elapsed = self.started.elapsed();
        while self.recorded < elapsed.as_secs() {
            self.recorded += 1;
            if self.recorded.is_multiple_of(2) {
                self.record(self.recorded.cast_signed());
            }
        }
        let now = sample::at(elapsed);
        let measured = sample::at(Duration::from_secs(elapsed.as_secs()));
        let snapshot = if self.limited {
            sample::limited(measured)
        } else {
            sample::snapshot(measured)
        };
        let history = |series: &Series| {
            (-3600_i64..=elapsed.as_secs().cast_signed())
                .map(|second| {
                    let seconds = second as f64;
                    let value = match series {
                        Series::Metric(Metric::Download) => sample::download(seconds),
                        Series::Metric(Metric::Upload) => sample::upload(seconds),
                        Series::Metric(Metric::Memory) => {
                            sample::wave(seconds / 8.0, 58.0, 1.0, 0.0)
                        }
                        Series::Metric(_) => sample::wave(seconds, 24.0, 9.0, 0.0).min(100.0),
                        Series::Gpu(_) => sample::wave(seconds, 18.0, 6.0, 0.5).min(100.0),
                    };
                    let mut at = sample::at(Duration::ZERO);
                    at.monotonic = Duration::from_secs_f64(at.monotonic.as_secs_f64() + seconds);
                    (at, value)
                })
                .collect()
        };
        let actions = self.overlays.show(
            ui.ctx(),
            &Inputs {
                snapshot: &snapshot,
                now,
                settings: &self.settings,
                mode: self.mode,
                density: Density::Compact,
                history: &history,
                activity: Some(&self.activity),
                catalog: None,
                usage: &self.usage,
                speed_test: &self.speed_test,
            },
        );
        for action in actions {
            if let slothbar_ui::overlay::Action::SetPrivacyMode(on) = action {
                self.settings.privacy_mode = on;
            }
            println!("{action:?}");
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label("Sample data. Click a metric to open its overlay.");
            ui.horizontal(|ui| {
                for (metric, name) in [
                    (Metric::Download, "Download"),
                    (Metric::Upload, "Upload"),
                    (Metric::Cpu, "CPU"),
                    (Metric::Memory, "RAM"),
                    (Metric::Gpu, "GPU"),
                ] {
                    if ui.button(name).clicked() {
                        self.overlays.activate(metric, None, now);
                    }
                }
            });
        });
        if self.overlays.is_open() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }
}

fn main() -> eframe::Result {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| words.iter().any(|given| given == word);
    let mode = match () {
        () if has("dark") => Mode::Dark,
        () if has("contrast") => Mode::HighContrast,
        () => Mode::Light,
    };
    let views = ["network", "cpu", "ram", "gpu", "inspector"];
    let all = !views.iter().any(|view| has(view));
    let chosen: Vec<&str> = views.into_iter().filter(|view| all || has(view)).collect();
    let (past, limited, small) = (has("past"), has("limited"), has("small"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 80.0])
            .with_position([1000.0, 10.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SlothBar overlays with sample data",
        options,
        Box::new(move |creation| {
            slothbar_theme::install_fonts(&creation.egui_ctx);
            slothbar_theme::apply(&creation.egui_ctx, mode, Density::Compact, false);
            let mut settings = Settings {
                application_history: true,
                ..Settings::default()
            };
            settings.public_address.enabled = true;
            let mut overlays = Overlays::new(Demand::default(), OverlaySettings::default());
            let mut left = 10.0;
            for view in &chosen {
                let metric = match *view {
                    "network" => Metric::Download,
                    "cpu" => Metric::Cpu,
                    "ram" => Metric::Memory,
                    "gpu" => Metric::Gpu,
                    _ => {
                        overlays.inspect(sample::key(8_832, 221));
                        continue;
                    }
                };
                let size = if small {
                    egui::vec2(overlay::MIN_WIDTH, overlay::MIN_HEIGHT)
                } else {
                    overlays.size(metric)
                };
                let place = Rect::from_min_size(pos2(left, 110.0), size);
                left = place.right() + 10.0;
                overlays.activate(metric, Some(place.into()), sample::at(Duration::ZERO));
                overlays.pin_all();
            }
            if past {
                overlays.select(sample::at(Duration::ZERO).monotonic - Duration::from_secs(125));
            }
            let mut demo = Demo {
                mode,
                limited,
                settings,
                overlays,
                activity: ActivityLog::default(),
                usage: DataUsage {
                    today: Reading::Available((4_800_000_000, 1_100_000_000)),
                    period: Reading::Available(375_000_000_000),
                    period_name: "December".to_owned(),
                    quota_left: Reading::Available(125_000_000_000),
                },
                speed_test: SpeedTestStatus {
                    running: Some(SpeedTestProgress {
                        trigger: SpeedTestTrigger::Manual,
                        phase: SpeedTestPhase::Download,
                        bits_per_second: Some(93_400_000.0),
                        received: 0,
                        transmitted: 0,
                    }),
                    ..SpeedTestStatus::default()
                },
                started: Instant::now(),
                recorded: 0,
            };
            for second in (-600..=0).step_by(2) {
                demo.record(second);
            }
            Ok(Box::new(demo))
        }),
    )
}
