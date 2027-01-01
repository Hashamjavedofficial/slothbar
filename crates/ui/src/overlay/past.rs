//! Applications at an earlier moment, from the activity log.

use std::sync::Arc;
use std::time::Duration;

use egui::pos2;
use slothbar_core::activity::{ActivityLog, ActivityRow, ActivitySample};
use slothbar_core::applications::{Application, group};
use slothbar_core::overlay::HistoryRange;
use slothbar_core::sample::{
    GpuEngineKind, ProcessGpu, ProcessGpuTable, ProcessKey, ProcessNetwork, ProcessNetworkTable,
    ProcessSample, ProcessTable, TransferRate,
};
use slothbar_core::settings::Settings;
use slothbar_core::{Reading, SourceId, Timestamp, Topic};
use slothbar_theme::tokens::space;

use super::Action;
use super::paint::{Canvas, Level, Notice};

/// The applications that were recorded at a moment.
pub(crate) struct Past {
    pub apps: Vec<Application>,
    /// Processes that were running and were not recorded, because only the busiest are.
    pub omitted: usize,
}

impl Past {
    /// One line on how complete the list is.
    pub fn footer(&self) -> String {
        if self.omitted == 0 {
            "Applications that were running at this moment".to_owned()
        } else {
            format!(
                "The busiest then. {} less busy processes were not recorded",
                self.omitted
            )
        }
    }
}

/// Shows why a past moment has no applications, and the way to the setting that records them.
pub(crate) fn explain(canvas: &mut Canvas<'_>, notice: &Notice, actions: &mut Vec<Action>) {
    canvas.y += space::MD;
    canvas.notice_block(notice);
    if canvas
        .text_button(
            pos2(canvas.left() + 25.0, canvas.y + 13.0),
            "History settings",
        )
        .clicked()
    {
        actions.push(Action::OpenHistorySettings);
    }
}

/// What was running at `at`, a monotonic time, or why that is unknown. Never uses the processes
/// that are running now.
pub(crate) fn at(
    log: Option<&ActivityLog>,
    at: Duration,
    resolution: Duration,
    settings: &Settings,
) -> Result<Past, Notice> {
    let interval = settings.sampling.interval(Topic::Processes, true);
    // The log compares monotonic times only.
    let moment = Timestamp {
        unix_millis: 0,
        monotonic: at,
    };
    let tolerance = resolution.max(interval);
    let until = Timestamp {
        unix_millis: 0,
        monotonic: at + tolerance,
    };
    let sample = log.and_then(|log| {
        // A measurement describes the time before it, so the next one is about this moment.
        let next = log.between(moment, until).into_iter().next();
        next.or_else(|| log.nearest(moment, tolerance))
    });
    sample.map_or_else(
        || {
            let notice = Notice::new(Level::History, "No application history for this time");
            Err(if settings.application_history {
                notice.detail(
                    "Applications were not being measured then, so SlothBar cannot say what was \
                     running.",
                )
            } else {
                notice.detail(
                    "Recording is turned off, so SlothBar cannot say what was running. It keeps \
                     applications only while one of its views is open.",
                )
            })
        },
        |sample| {
            Ok(Past {
                apps: applications(&sample),
                omitted: sample.omitted.processes,
            })
        },
    )
}

/// Groups a recorded sample the same way as a live one.
pub(crate) fn applications(sample: &ActivitySample) -> Vec<Application> {
    let known = |value: Option<f64>| Reading::from_option(value);
    let processes = ProcessTable {
        processes: sample
            .rows
            .iter()
            .map(|row| ProcessSample {
                key: row.process,
                started_at: row.started_at,
                parent_pid: row.parent_pid,
                name: Arc::clone(&row.name),
                cpu: Reading::from_option(row.cpu),
                memory: row.memory,
                private_memory: Reading::from_option(row.private_memory),
                role: Reading::unsupported(),
                threads: Reading::unsupported(),
                disk_read_rate: known(row.disk_read_rate),
                disk_write_rate: known(row.disk_write_rate),
                disk_read_total: Reading::from_option(None),
                disk_write_total: Reading::from_option(None),
            })
            .collect(),
    };
    let any = |measured: fn(&ActivityRow) -> bool| sample.rows.iter().any(measured);
    let gpu = if any(|row| row.gpu.is_some() || row.gpu_memory.is_some()) {
        // The log keeps the busiest engine only, so its kind is unknown.
        Reading::Available(Arc::new(ProcessGpuTable {
            entries: sample
                .rows
                .iter()
                .filter(|row| row.gpu.is_some() || row.gpu_memory.is_some())
                .map(|row| ProcessGpu {
                    process: row.process,
                    device: SourceId::new("recorded"),
                    engine: GpuEngineKind::Other,
                    utilization: Reading::from_option(row.gpu),
                    dedicated_memory: Reading::from_option(row.gpu_memory),
                    shared_memory: Reading::unsupported(),
                })
                .collect(),
        }))
    } else {
        Reading::unsupported()
    };
    let network = if any(|row| row.received_rate.is_some()) {
        Reading::Available(Arc::new(ProcessNetworkTable {
            entries: sample
                .rows
                .iter()
                .map(|row| ProcessNetwork {
                    process: row.process,
                    rate: Reading::from_option(row.received_rate.zip(row.transmitted_rate).map(
                        |(received, transmitted)| TransferRate {
                            received,
                            transmitted,
                        },
                    )),
                    received: Reading::unsupported(),
                    transmitted: Reading::unsupported(),
                    connections: Reading::unsupported(),
                })
                .collect(),
            ..ProcessNetworkTable::default()
        }))
    } else {
        Reading::unsupported()
    };
    let mut apps = group(&processes, &gpu, &network, None);
    for app in &mut apps {
        // Engines are unknown, and those of different processes may not be added. The busiest
        // process is what is certain.
        let busiest = app
            .members
            .iter()
            .filter_map(|member| member.usage.gpu.value()?.percent.value().copied())
            .reduce(f32::max);
        if let Reading::Available(gpu) = &mut app.usage.gpu {
            gpu.percent = Reading::from_option(busiest);
            gpu.engine = None;
        }
    }
    apps
}

/// The last record of the application that contains `process`, for one that has exited.
pub(crate) fn find(
    log: &ActivityLog,
    now: Timestamp,
    process: ProcessKey,
) -> Option<(Timestamp, Application)> {
    let start = Timestamp {
        unix_millis: 0,
        monotonic: Duration::ZERO,
    };
    log.between(start, now)
        .iter()
        .rev()
        .filter(|sample| sample.rows.iter().any(|row| row.process == process))
        .find_map(|sample| {
            applications(sample)
                .into_iter()
                .find(|app| app.contains(process))
                .map(|app| (sample.at, app))
        })
}

/// Passes on what the last hour's record says about one application, whose processes `belongs`
/// recognizes. A sample without it is skipped, because it may have been running outside the
/// busiest processes.
pub(crate) fn each_sample(
    log: &ActivityLog,
    now: Timestamp,
    belongs: impl Fn(ProcessKey) -> bool,
    mut add: impl FnMut(Timestamp, &[Application]),
) {
    let start = Timestamp {
        unix_millis: 0,
        monotonic: now.monotonic.saturating_sub(HistoryRange::Hour.duration()),
    };
    for sample in log.between(start, now) {
        // Without its first process, which may not be among the busiest, the application falls
        // apart into several groups.
        let own = ActivitySample {
            rows: sample
                .rows
                .iter()
                .filter(|row| belongs(row.process))
                .cloned()
                .collect(),
            ..*sample
        };
        if !own.rows.is_empty() {
            add(sample.at, &applications(&own));
        }
    }
}
