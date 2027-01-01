//! One device at a time: processor, memory, graphics, disks, battery and sensors.

use egui::{Rect, RichText, Role, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use slothbar_core::layout::Metric;
use slothbar_core::sample::{
    Battery, CoreKind, CpuSample, GpuClass, GpuDevice, GpuEngineKind, MemoryPressure, MemorySample,
    SensorKind,
};
use slothbar_core::{Reading, Topic, Unavailable, UnavailableKind};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::{data_font, data_strong};

use super::lanes::{self, Timeline};
use super::network::unsupported;
use super::programs::{self, Programs};
use crate::controls::{caption, describe_choices, explain, explanation, heading, list_entry};
use crate::table::{self, Column, RowStyle, column};
use crate::{Action, View, value};

/// The devices in the list on the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// The processor.
    #[default]
    Processor,
    /// Memory.
    Memory,
    /// Graphics processors.
    Graphics,
    /// Disks and volumes.
    Disks,
    /// Batteries.
    Battery,
    /// Temperatures, fans and other sensors.
    Sensors,
}

impl Device {
    const ALL: [Self; 6] = [
        Self::Processor,
        Self::Memory,
        Self::Graphics,
        Self::Disks,
        Self::Battery,
        Self::Sensors,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Processor => "Processor",
            Self::Memory => "Memory",
            Self::Graphics => "Graphics",
            Self::Disks => "Disks",
            Self::Battery => "Battery",
            Self::Sensors => "Sensors",
        }
    }

    /// Topics needed while the device is shown.
    #[must_use]
    pub fn topics(self) -> Vec<Topic> {
        match self {
            Self::Processor => vec![Topic::Cpu],
            Self::Memory => vec![Topic::Memory],
            Self::Graphics => vec![Topic::Gpu],
            Self::Disks => vec![
                Topic::DiskActivity,
                Topic::StorageCapacity,
                Topic::Processes,
            ],
            Self::Battery => vec![Topic::Battery],
            Self::Sensors => vec![Topic::Sensors],
        }
    }
}

/// Draws the page. Returns actions.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    device: &mut Device,
    programs: &mut Programs,
) -> Vec<Action> {
    let mut actions = Vec::new();
    egui::Panel::left("devices")
        .exact_size(140.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(view.palette.window))
        .show(ui, |ui| {
            describe_choices(ui, Role::TabList, "Devices");
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(space::MD);
            for entry in Device::ALL {
                if list_entry(ui, view.palette, Role::Tab, entry.name(), *device == entry).clicked()
                {
                    *device = entry;
                }
            }
        });
    egui::CentralPanel::no_frame().show(ui, |ui| {
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| match device {
                Device::Processor => {
                    lanes::show(
                        ui,
                        view,
                        timeline,
                        &[Metric::Cpu, Metric::Temperature],
                        260.0,
                    );
                    page(ui, |ui| {
                        with(ui, view, "the processor", &view.snapshot.cpu.reading, cpu);
                    });
                }
                Device::Memory => {
                    lanes::show(ui, view, timeline, &[Metric::Memory], 184.0);
                    page(ui, |ui| {
                        with(ui, view, "memory", &view.snapshot.memory.reading, memory);
                    });
                }
                Device::Graphics => {
                    lanes::show(ui, view, timeline, &[Metric::Gpu], 184.0);
                    page(ui, |ui| graphics(ui, view));
                }
                Device::Disks => {
                    lanes::show(ui, view, timeline, &[Metric::Disk], 184.0);
                    page(ui, |ui| disks(ui, view, programs, &mut actions));
                }
                Device::Battery => {
                    lanes::show(ui, view, timeline, &[Metric::Battery], 184.0);
                    page(ui, |ui| batteries(ui, view));
                }
                Device::Sensors => page(ui, |ui| sensors(ui, view)),
            });
    });
    actions
}

fn page(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin::same(space::LG as i8))
        .show(ui, content);
}

fn with<T>(
    ui: &mut Ui,
    view: &View<'_>,
    subject: &str,
    reading: &Reading<std::sync::Arc<T>>,
    content: impl FnOnce(&mut Ui, &View<'_>, &T),
) {
    match reading {
        Reading::Available(sample) => content(ui, view, sample),
        Reading::Unavailable(reason) => {
            explain(ui, view.palette, &explanation(subject, reason));
        }
    }
}

/// Names and values in as many columns as fit. A value that this computer cannot report is left
/// out, and one that is missing for another reason says so.
struct Facts(Vec<(&'static str, String)>);

impl Facts {
    fn add<T>(&mut self, name: &'static str, reading: &Reading<T>, format: impl Fn(&T) -> String) {
        match reading {
            Reading::Available(value) => self.0.push((name, format(value))),
            missing if unsupported(missing) => {}
            Reading::Unavailable(reason) => self.0.push((name, short(reason).to_owned())),
        }
    }

    fn known(&mut self, name: &'static str, value: impl Into<String>) {
        self.0.push((name, value.into()));
    }

    fn show(self, ui: &mut Ui, view: &View<'_>) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(space::XXL, space::MD);
            for (name, value) in self.0 {
                let name = caption(name, view.palette);
                let value = RichText::new(value).font(data_strong(text::BODY));
                // The size has to be known first, because only then does a fact move to the next row
                // where it does not fit, and line up with the others.
                let mut size = Vec2::ZERO;
                for text in [&name, &value] {
                    let text = egui::WidgetText::from(text.clone());
                    let extend = Some(egui::TextWrapMode::Extend);
                    let laid_out =
                        text.into_galley(ui, extend, f32::INFINITY, egui::TextStyle::Body);
                    size.x = size.x.max(laid_out.size().x.ceil());
                    size.y += laid_out.size().y;
                }
                size.x = size.x.min(ui.max_rect().width());
                ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(name);
                    ui.label(value);
                });
            }
        });
        ui.add_space(space::LG);
    }
}

const fn short(reason: &Unavailable) -> &'static str {
    match reason.kind {
        UnavailableKind::Pending => "Measuring",
        UnavailableKind::PermissionDenied => "No permission",
        UnavailableKind::Disconnected => "Not connected",
        _ => "No reading",
    }
}

/// A meter with its name and value, such as one processor thread.
fn meter(
    ui: &mut Ui,
    view: &View<'_>,
    color: egui::Color32,
    (name, share, note): &(String, Option<f32>, String),
    width: f32,
) {
    let palette = view.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let figure = share.map_or_else(|| "No reading".to_owned(), |share| format!("{share:.0}%"));
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::ProgressIndicator,
            true,
            format!("{name}, {figure} {note}"),
        )
    });
    let painter = ui.painter();
    let size = data_font(text::TABLE);
    let ink = palette.text_secondary;
    let label = painter.text(
        rect.left_top(),
        egui::Align2::LEFT_TOP,
        name,
        size.clone(),
        ink,
    );
    if !note.is_empty() {
        painter.text(
            label.right_top() + vec2(space::SM, 0.0),
            egui::Align2::LEFT_TOP,
            note,
            size,
            palette.text_tertiary,
        );
    }
    painter.text(
        rect.right_top(),
        egui::Align2::RIGHT_TOP,
        figure,
        data_strong(text::TABLE),
        palette.text,
    );
    let track = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 18.0),
        pos2(rect.right(), rect.top() + 24.0),
    );
    painter.rect_filled(track, 0.0, palette.sunken);
    if let Some(share) = share {
        let filled = track.width() * (share / 100.0).clamp(0.0, 1.0);
        let fill = Rect::from_min_size(track.min, vec2(filled, track.height()));
        painter.rect_filled(fill, 0.0, color);
    }
}

/// Meters in as many equal columns as fit.
fn meters(
    ui: &mut Ui,
    view: &View<'_>,
    color: egui::Color32,
    all: &[(String, Option<f32>, String)],
) {
    const MIN_WIDTH: f32 = 150.0;
    let gap = space::XL;
    // The name, the note and the figure share a line, and must not overlap.
    let needed = all
        .iter()
        .map(|(name, _, note)| {
            let line = format!("{name} {note} No reading ");
            let font = data_font(text::TABLE);
            let ink = view.palette.text;
            ui.painter().layout_no_wrap(line, font, ink).size().x
        })
        .fold(MIN_WIDTH, f32::max);
    let columns = ((ui.available_width() + gap) / (needed + gap))
        .floor()
        .max(1.0);
    let width = ((ui.available_width() + gap) / columns - gap).floor();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, 0.0);
        for line in all.chunks(columns as usize) {
            ui.horizontal(|ui| {
                for entry in line {
                    meter(ui, view, color, entry, width);
                }
            });
        }
    });
    ui.add_space(space::MD);
}

fn gigahertz(megahertz: u64) -> String {
    format!("{:.2} GHz", megahertz as f64 / 1000.0)
}

fn watts(watts: f32) -> String {
    format!("{watts:.1} W")
}

fn cpu(ui: &mut Ui, view: &View<'_>, cpu: &CpuSample) {
    let units = view.settings.units;
    heading(
        ui,
        view.palette,
        cpu.model.value().map_or("Processor", String::as_str),
    );
    let mut facts = Facts(Vec::new());
    facts.add("Cores", &cpu.physical_cores, ToString::to_string);
    facts.known("Threads", cpu.logical.len().to_string());
    let clocks: Vec<u64> = cpu
        .logical
        .iter()
        .filter_map(|core| core.frequency_mhz.value().copied())
        .filter(|clock| *clock > 0)
        .collect();
    if let Some(fastest) = clocks.iter().max() {
        facts.known("Fastest thread", gigahertz(*fastest));
    }
    facts.add("Temperature", &cpu.temperature_celsius, |celsius| {
        units.temperature(*celsius)
    });
    facts.add("Power", &cpu.power_watts, |power| watts(*power));
    facts.add("Load, 1, 5 and 15 min", &cpu.load_average, |[a, b, c]| {
        format!("{a:.2}  {b:.2}  {c:.2}")
    });
    facts.known("Running for", value::duration(cpu.uptime_seconds));
    facts.show(ui, view);

    ui.label(caption("Use of each thread", view.palette));
    let threads: Vec<_> = cpu
        .logical
        .iter()
        .enumerate()
        .map(|(index, core)| {
            let kind = match core.kind.value() {
                Some(CoreKind::Performance) => "Performance",
                Some(CoreKind::Efficiency) => "Efficiency",
                None => "",
            };
            (
                format!("Thread {index}"),
                core.utilization.value().copied(),
                kind.to_owned(),
            )
        })
        .collect();
    meters(ui, view, view.palette.cpu, &threads);
}

fn memory(ui: &mut Ui, view: &View<'_>, memory: &MemorySample) {
    let units = view.settings.units;
    heading(ui, view.palette, "Memory");
    let mut facts = Facts(Vec::new());
    facts.known("In use", units.memory(memory.used));
    facts.known("Available", units.memory(memory.available));
    facts.known("Total", units.memory(memory.total));
    facts.add("Installed", &memory.installed, |bytes| units.memory(*bytes));
    facts.add("File cache", &memory.cached, |bytes| units.memory(*bytes));
    facts.add("Compressed", &memory.compressed, |bytes| {
        units.memory(*bytes)
    });
    facts.add("Pressure", &memory.pressure, |pressure| {
        match pressure {
            MemoryPressure::Normal => "Normal",
            MemoryPressure::Elevated => "Elevated",
            MemoryPressure::High => "High",
        }
        .to_owned()
    });
    facts.show(ui, view);
    let share =
        |used: u64, total: u64| (total > 0).then(|| (used as f64 / total as f64 * 100.0) as f32);
    let mut rows = vec![(
        "Physical memory".to_owned(),
        share(memory.used, memory.total),
        String::new(),
    )];
    if memory.swap_total > 0 {
        rows.push((
            "Swap or page file".to_owned(),
            share(memory.swap_used, memory.swap_total),
            format!(
                "{} of {}",
                units.memory(memory.swap_used),
                units.memory(memory.swap_total)
            ),
        ));
    }
    for row in rows {
        meters(ui, view, view.palette.ram, &[row]);
    }
}

fn graphics(ui: &mut Ui, view: &View<'_>) {
    with(
        ui,
        view,
        "graphics use",
        &view.snapshot.gpu.reading,
        |ui, view, sample| {
            if sample.devices.is_empty() {
                let none = Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("No graphics processor was found.");
                explain(ui, view.palette, &explanation("Graphics use", &none));
            }
            for device in &sample.devices {
                gpu(ui, view, device);
            }
        },
    );
}

fn gpu(ui: &mut Ui, view: &View<'_>, device: &GpuDevice) {
    let units = view.settings.units;
    ui.horizontal_wrapped(|ui| {
        heading(ui, view.palette, &device.name);
        let class = match device.class.value() {
            Some(GpuClass::Integrated) => "Integrated",
            Some(GpuClass::Dedicated) => "Dedicated",
            None => "",
        };
        ui.label(caption(class, view.palette));
    });
    let mut facts = Facts(Vec::new());
    facts.add("Use", &device.utilization, |share| format!("{share:.0}%"));
    facts.add(
        "Video memory",
        &device.dedicated_used,
        |used| match device.dedicated_total.value() {
            Some(total) => format!("{} of {}", units.memory(*used), units.memory(*total)),
            None => units.memory(*used),
        },
    );
    facts.add("Shared memory", &device.shared_used, |used| {
        units.memory(*used)
    });
    facts.add("Temperature", &device.temperature_celsius, |celsius| {
        units.temperature(*celsius)
    });
    facts.add("Clock", &device.clock_mhz, |clock| gigahertz(*clock));
    facts.add("Power", &device.power_watts, |power| watts(*power));
    facts.add("Fan", &device.fan_rpm, |speed| format!("{speed} rpm"));
    facts.show(ui, view);
    let engines: Vec<_> = device
        .engines
        .iter()
        .map(|engine| {
            let name = match engine.kind {
                GpuEngineKind::ThreeD => "3D",
                GpuEngineKind::Compute => "Compute",
                GpuEngineKind::VideoEncode => "Video encode",
                GpuEngineKind::VideoDecode => "Video decode",
                GpuEngineKind::Copy => "Copy",
                GpuEngineKind::Other => "Other",
            };
            (
                name.to_owned(),
                engine.utilization.value().copied(),
                String::new(),
            )
        })
        .collect();
    if !engines.is_empty() {
        ui.label(caption(
            "Engines work side by side. The use above is that of the busiest one.",
            view.palette,
        ));
        meters(ui, view, view.palette.gpu, &engines);
    }
}

fn disks(ui: &mut Ui, view: &View<'_>, state: &mut Programs, actions: &mut Vec<Action>) {
    const DISKS: [Column; 4] = [
        column("Disk", 140.0),
        column("Read", 90.0),
        column("Write", 90.0),
        column("Busy", 66.0),
    ];
    let (palette, units) = (view.palette, view.settings.units);
    heading(ui, palette, "Activity");
    with(
        ui,
        view,
        "disk activity",
        &view.snapshot.disk_activity.reading,
        |ui, _, sample| {
            table::flush(ui, |ui| {
                table::header(ui, palette, &DISKS, None);
                let rate = |reading: &Reading<f64>| {
                    reading
                        .value()
                        .map(|rate| value::disk_rate(*rate, units))
                        .unwrap_or_default()
                };
                for disk in &sample.devices {
                    let busy = disk.busy_percent.value();
                    let cells = [
                        disk.name.clone(),
                        rate(&disk.read_rate),
                        rate(&disk.write_rate),
                        busy.map(|share| format!("{share:.0}%")).unwrap_or_default(),
                    ];
                    table::row(ui, palette, &DISKS, &cells, RowStyle::default());
                }
            });
        },
    );
    ui.add_space(space::LG);
    actions.extend(programs::show(ui, view, state));
    ui.add_space(space::LG);
    heading(ui, palette, "Space");
    with(
        ui,
        view,
        "storage space",
        &view.snapshot.storage_capacity.reading,
        |ui, view, sample| {
            let volumes = sample.volumes.iter().filter(|volume| volume.total > 0);
            let all: Vec<_> = volumes
                .map(|volume| {
                    let used = volume.total.saturating_sub(volume.available);
                    let share = (used as f64 / volume.total as f64 * 100.0) as f32;
                    let note = format!(
                        "{} free of {}",
                        units.bytes(volume.available),
                        units.bytes(volume.total)
                    );
                    (volume.mount.clone(), Some(share), note)
                })
                .collect();
            meters(ui, view, palette.disk, &all);
        },
    );
}

fn batteries(ui: &mut Ui, view: &View<'_>) {
    with(
        ui,
        view,
        "the battery",
        &view.snapshot.battery.reading,
        |ui, view, sample| {
            if sample.batteries.is_empty() {
                ui.label("This computer has no battery.");
            }
            for battery in &sample.batteries {
                one_battery(ui, view, battery);
            }
        },
    );
}

fn one_battery(ui: &mut Ui, view: &View<'_>, battery: &Battery) {
    heading(ui, view.palette, &battery.name);
    let charging = battery.charging.value() == Some(&true);
    let mut facts = Facts(Vec::new());
    facts.add("Charge", &battery.charge_percent, |c| format!("{c:.0}%"));
    facts.add("State", &battery.charging, |charging| {
        if *charging {
            "Charging"
        } else {
            "Not charging"
        }
        .to_owned()
    });
    let remaining = if charging { "Full in" } else { "Empty in" };
    facts.add(remaining, &battery.remaining_seconds, |seconds| {
        value::duration(*seconds)
    });
    facts.add("Power", &battery.power_watts, |power| watts(power.abs()));
    facts.add("Health", &battery.health_percent, |h| format!("{h:.0}%"));
    facts.add("Cycles", &battery.cycles, ToString::to_string);
    let energy = |hours: &f32| format!("{hours:.1} Wh");
    facts.add("Full charge", &battery.full_capacity_wh, energy);
    facts.add("Designed for", &battery.design_capacity_wh, energy);
    facts.show(ui, view);
}

fn sensors(ui: &mut Ui, view: &View<'_>) {
    const SENSORS: [Column; 2] = [column("Sensor", 160.0), column("Reading", 110.0)];
    let (palette, units) = (view.palette, view.settings.units);
    with(
        ui,
        view,
        "sensors",
        &view.snapshot.sensors.reading,
        |ui, view, sample| {
            if sample.sensors.is_empty() {
                let none = Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("The system does not offer any sensor to SlothBar.");
                explain(ui, view.palette, &explanation("Sensors", &none));
            }
            for (kind, title) in [
                (SensorKind::Temperature, "Temperatures"),
                (SensorKind::FanSpeed, "Fans"),
                (SensorKind::Power, "Power"),
                (SensorKind::Voltage, "Voltages"),
                (SensorKind::Current, "Currents"),
            ] {
                let mut group = sample.sensors.iter().filter(|s| s.kind == kind).peekable();
                if group.peek().is_none() {
                    continue;
                }
                heading(ui, palette, title);
                table::flush(ui, |ui| {
                    table::header(ui, palette, &SENSORS, None);
                    for sensor in group {
                        let reading = sensor.value.value().map(|value| match kind {
                            SensorKind::Temperature => units.temperature(*value),
                            SensorKind::FanSpeed => format!("{value:.0} rpm"),
                            SensorKind::Voltage => format!("{value:.2} V"),
                            SensorKind::Current => format!("{value:.2} A"),
                            SensorKind::Power => watts(*value),
                        });
                        let cells = [sensor.label.clone(), reading.unwrap_or_default()];
                        table::row(ui, palette, &SENSORS, &cells, RowStyle::default());
                    }
                });
                ui.add_space(space::LG);
            }
        },
    );
}
