//! The metric overlays and the application inspector with invented sample data.
//!
//!     cargo run -p slothbar-ui --example overlays -- [light|dark|contrast] [VIEW ...]
//!
//! A view is `network`, `cpu`, `ram`, `gpu` or `inspector`. Without one, all of them open. Add
//! `past` to select an earlier moment, `limited` for a computer that reports little, and `small`
//! for the smallest size. `still` stops the time. With `ask`, the speeds of applications need a
//! permission, which is given four seconds after it was asked for.
//!
//! The windows are drawn without a graphics driver, as on Windows and Linux. Add `driver` to draw
//! them as on macOS.

mod sample;

use std::error::Error;
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, ViewportCommand, ViewportId, pos2};
use slothbar_core::activity::ActivityLog;
use slothbar_core::layout::Metric;
use slothbar_core::overlay::OverlaySettings;
use slothbar_core::settings::Settings;
use slothbar_core::speed::{SpeedTestPhase, SpeedTestProgress, SpeedTestStatus, SpeedTestTrigger};
use slothbar_core::{Demand, Payload, Reading, Topic, Update};
use slothbar_theme::tokens::overlay;
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{Action, AppSpeeds, DataUsage, Inputs, Overlays, Series};
use slothbar_window::Program;
use winit::event_loop::EventLoop;

struct Demo {
    mode: Mode,
    limited: bool,
    /// With `ask`: when the speeds of applications were asked for.
    ask: bool,
    asked: Option<Instant>,
    settings: Settings,
    overlays: Overlays,
    activity: ActivityLog,
    usage: DataUsage,
    speed_test: SpeedTestStatus,
    started: Instant,
    recorded: u64,
    still: bool,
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

impl Demo {
    fn elapsed(&self) -> Duration {
        if self.still {
            Duration::ZERO
        } else {
            self.started.elapsed()
        }
    }

    fn show_overlays(&mut self, ctx: &egui::Context) {
        let elapsed = self.elapsed();
        while self.recorded < elapsed.as_secs() {
            self.recorded += 1;
            if self.recorded.is_multiple_of(2) {
                self.record(self.recorded.cast_signed());
            }
        }
        let now = sample::at(elapsed);
        let measured = sample::at(Duration::from_secs(elapsed.as_secs()));
        let app_speeds = match self.asked {
            _ if !self.ask => AppSpeeds::NotOffered,
            None => AppSpeeds::Offered,
            Some(at) if at.elapsed() < Duration::from_secs(4) => AppSpeeds::Asking,
            Some(_) => AppSpeeds::Measured,
        };
        let snapshot = if self.limited {
            sample::limited(measured)
        } else if self.ask && app_speeds != AppSpeeds::Measured {
            sample::without_app_speeds(measured)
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
                        Series::Metric(Metric::Disk) => {
                            sample::wave(seconds, 17_600_000.0, 8_000_000.0, 0.0)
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
            ctx,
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
                app_speeds,
                may_end: &|_, name| name != "explorer.exe",
            },
        );
        for action in actions {
            match action {
                Action::SetPrivacyMode(on) => self.settings.privacy_mode = on,
                Action::ShowAppSpeeds => self.asked = Some(Instant::now()),
                Action::HideAppSpeeds => self.asked = None,
                _ => {}
            }
            println!("{action:?}");
        }
        if self.overlays.is_open() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn show_buttons(&mut self, ui: &mut egui::Ui) {
        let now = sample::at(self.elapsed());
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
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show_overlays(ui.ctx());
        self.show_buttons(ui);
    }
}

impl Program for Demo {
    fn frame(&mut self, ui: &mut egui::Ui) {
        self.show_overlays(ui.ctx());
        let id = ViewportId::from_hash_of("buttons");
        let builder = buttons_window().with_title(TITLE);
        let close = ui.ctx().show_viewport_immediate(id, builder, |ui, _| {
            self.show_buttons(ui);
            ui.input(|input| input.viewport().close_requested())
        });
        if close {
            ui.ctx()
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
    }
}

const TITLE: &str = "SlothBar overlays with sample data";

fn buttons_window() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_inner_size([420.0, 80.0])
        .with_position([1000.0, 10.0])
}

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| words.iter().any(|given| given == word);
    let mode = match () {
        () if has("dark") => Mode::Dark,
        () if has("contrast") => Mode::HighContrast,
        () => Mode::Light,
    };
    let views = ["network", "cpu", "ram", "gpu", "disk", "inspector"];
    let all = !views.iter().any(|view| has(view));
    let chosen: Vec<&str> = views.into_iter().filter(|view| all || has(view)).collect();
    let (past, limited, small) = (has("past"), has("limited"), has("small"));
    let (still, ask) = (has("still"), has("ask"));
    let start = move |ctx: &egui::Context| {
        slothbar_theme::install_fonts(ctx);
        slothbar_theme::apply(ctx, mode, Density::Compact, still);
        let mut settings = Settings {
            application_history: true,
            ..Settings::default()
        };
        settings.public_address.enabled = true;
        settings.usage.record_disk_use = !limited;
        let mut overlays = Overlays::new(Demand::default(), OverlaySettings::default());
        let mut left = 10.0;
        for view in &chosen {
            let metric = match *view {
                "network" => Metric::Download,
                "cpu" => Metric::Cpu,
                "ram" => Metric::Memory,
                "gpu" => Metric::Gpu,
                "disk" => Metric::Disk,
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
            ask,
            asked: None,
            settings,
            overlays,
            activity: ActivityLog::default(),
            usage: DataUsage {
                today: Reading::Available((4_800_000_000, 1_100_000_000)),
                period: Reading::Available(375_000_000_000),
                period_name: "December".to_owned(),
                quota_left: Reading::Available(125_000_000_000),
                disk_today: Reading::Available((18_400_000_000, 7_900_000_000)),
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
            still,
        };
        for second in (-600..=0).step_by(2) {
            demo.record(second);
        }
        demo
    };
    if !has("driver") {
        let mut event_loop = EventLoop::with_user_event().build()?;
        return Ok(slothbar_window::run(
            &mut event_loop,
            None,
            &mut None,
            start,
        )?);
    }
    let options = eframe::NativeOptions {
        viewport: buttons_window(),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |creation| Ok(Box::new(start(&creation.egui_ctx)))),
    )?;
    Ok(())
}
