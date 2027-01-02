//! The dashboard: one time axis for every metric, with a page each for network, hardware and
//! applications.

pub mod applications;
pub mod disks;
pub mod hardware;
pub mod lanes;
pub mod network;
pub mod programs;
pub mod reports;
pub mod side;
pub mod speed;

use egui::{Frame, Panel, ScrollArea, Ui};
use slothbar_core::Topic;
use slothbar_core::layout::Metric;
use slothbar_core::sample::ProcessKey;
use slothbar_core::usage::DataPlan;

use crate::records::Question;
use crate::window::Page;
use crate::{Action, View, value};

/// The pages of the dashboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// Every metric on one time axis.
    #[default]
    Timeline,
    /// Transfer rates, adapters, connections and quality.
    Network,
    /// One device at a time.
    Hardware,
    /// Health, totals and details of the disks, and what programs do with them.
    Disks,
    /// Every process.
    Applications,
    /// Data plans and usage per day, week, month and year.
    Reports,
}

impl Tab {
    /// Every tab, in order.
    pub const ALL: [Self; 6] = [
        Self::Timeline,
        Self::Network,
        Self::Hardware,
        Self::Disks,
        Self::Applications,
        Self::Reports,
    ];

    /// Whether the tab has graphs on the shared time axis.
    #[must_use]
    pub const fn has_time_axis(self) -> bool {
        matches!(
            self,
            Self::Timeline | Self::Network | Self::Hardware | Self::Disks
        )
    }

    /// The name on the tab.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::Network => "Network",
            Self::Hardware => "Hardware",
            Self::Disks => "Disks",
            Self::Applications => "Applications",
            Self::Reports => "Reports",
        }
    }
}

/// What the dashboard remembers while the window is open.
#[derive(Debug, Default)]
pub struct Dashboard {
    /// The shared time axis.
    pub timeline: lanes::Timeline,
    /// The process chosen in the side panel.
    pub chosen: Option<ProcessKey>,
    /// The network page.
    pub network: network::Network,
    /// The device on the hardware page.
    pub device: hardware::Device,
    /// The page of disks.
    pub disks: disks::Disks,
    /// The process table.
    pub applications: applications::Applications,
    /// The reports page.
    pub reports: reports::Reports,
}

/// The metrics on the timeline. Temperature joins them where it is measured.
fn metrics(view: &View<'_>) -> Vec<Metric> {
    let mut metrics = vec![
        Metric::Cpu,
        Metric::Gpu,
        Metric::Memory,
        Metric::Download,
        Metric::Upload,
        Metric::Disk,
    ];
    let temperature = value::current(Metric::Temperature, view.snapshot, view.now, view.settings);
    if temperature.value().is_some() {
        metrics.insert(1, Metric::Temperature);
    }
    metrics
}

impl Dashboard {
    /// Topics that `tab` needs.
    #[must_use]
    pub fn topics(&self, tab: Tab) -> Vec<Topic> {
        match tab {
            Tab::Timeline => vec![
                Topic::Cpu,
                Topic::Memory,
                Topic::Gpu,
                Topic::Network,
                Topic::DiskActivity,
                Topic::Processes,
                Topic::ProcessGpu,
                Topic::ProcessNetwork,
            ],
            Tab::Network => network::topics(&self.network),
            Tab::Hardware => self.device.topics(),
            Tab::Disks => disks::TOPICS.to_vec(),
            Tab::Applications => vec![Topic::Processes, Topic::ProcessGpu, Topic::ProcessNetwork],
            Tab::Reports => Vec::new(),
        }
    }

    /// What `tab` wants to know from saved history.
    #[must_use]
    pub fn questions(&self, tab: Tab, plans: &[DataPlan]) -> Vec<Question> {
        match tab {
            Tab::Timeline => {
                let cursor = self.timeline.cursor;
                cursor.map(side::question).into_iter().collect()
            }
            Tab::Network => vec![Question::SpeedTests],
            Tab::Disks => self.disks.questions(),
            Tab::Reports => self.reports.questions(plans),
            _ => Vec::new(),
        }
    }

    /// Draws one tab. Returns actions, and another page to open if the user asked for one.
    pub fn show(&mut self, ui: &mut Ui, view: &View<'_>, tab: Tab) -> (Vec<Action>, Option<Page>) {
        let content = Frame::new().fill(view.palette.panel);
        match tab {
            Tab::Timeline => {
                let mut requests = side::Requests::default();
                // In a narrow window the graphs matter more than the list.
                if ui.available_width() >= 700.0 {
                    let frame = Frame::new().fill(view.palette.window);
                    requests = Panel::right("running")
                        .default_size(280.0)
                        .size_range(240.0..=440.0)
                        .frame(frame)
                        .show(ui, |ui| {
                            side::show(ui, view, &mut self.timeline, &mut self.chosen)
                        })
                        .inner;
                }
                egui::CentralPanel::no_frame()
                    .frame(content)
                    .show(ui, |ui| {
                        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                            let height = ui.available_height();
                            lanes::show(ui, view, &mut self.timeline, &metrics(view), height);
                        });
                    });
                (requests.actions, requests.open)
            }
            Tab::Network => {
                let mut actions = Vec::new();
                let page = egui::CentralPanel::no_frame()
                    .frame(content)
                    .show(ui, |ui| {
                        let state = &mut self.network;
                        network::show(ui, view, &mut self.timeline, state, &mut actions)
                    });
                (actions, page.inner)
            }
            Tab::Hardware => {
                egui::CentralPanel::no_frame()
                    .frame(content)
                    .show(ui, |ui| {
                        hardware::show(ui, view, &mut self.timeline, &mut self.device);
                    });
                (Vec::new(), None)
            }
            Tab::Disks => {
                let actions = egui::CentralPanel::no_frame()
                    .frame(content)
                    .show(ui, |ui| {
                        disks::show(ui, view, &mut self.timeline, &mut self.disks)
                    });
                (actions.inner, None)
            }
            Tab::Applications => {
                let frame = content.inner_margin(egui::Margin::same(12));
                let actions = egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| {
                    applications::show(ui, view, &mut self.applications)
                });
                (actions.inner, None)
            }
            Tab::Reports => reports::show(ui, view, &mut self.reports),
        }
    }
}
