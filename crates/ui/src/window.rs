//! The main window: which page is shown, and what has to be measured for it.

use egui::{Frame, Margin, Panel, RichText, Sense, Ui, Vec2, vec2};
use slothbar_core::Topic;
use slothbar_core::settings::Settings;
use slothbar_theme::tokens::{HIT_TARGET_MIN, space, stroke, text};
use slothbar_theme::{Icon, focus_ring, icon, ui_font, ui_medium};

use crate::compact::{self, Compact};
use crate::controls::{
    button, choice, describe_choice, describe_choices, icon_button, primary_button, rule,
    segmented, toggle,
};
use crate::dashboard::{Dashboard, Tab};
use crate::onboarding::{self, Onboarding};
use crate::records::Question;
use crate::settings::{self, SettingsPages};
use crate::timeline::Range;
use crate::{Action, View, value};

/// Parts of the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    /// Start, appearance and units.
    #[default]
    General,
    /// The taskbar strip and the floating widget.
    Layout,
    /// Keyboard shortcuts that work everywhere.
    Shortcuts,
    /// How often things are measured.
    Measuring,
    /// Adapters and internet quality.
    Network,
    /// Data plans, how days are counted, and scheduled reports.
    Plans,
    /// What is hidden, kept and contacted.
    Privacy,
    /// Saved profiles, export and import.
    Profiles,
    /// Version and links.
    About,
}

impl Section {
    /// Every section, in order.
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Layout,
        Self::Shortcuts,
        Self::Measuring,
        Self::Network,
        Self::Plans,
        Self::Privacy,
        Self::Profiles,
        Self::About,
    ];

    /// The name in the list.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Layout => "Taskbar and widget",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Measuring => "Measuring",
            Self::Network => "Network",
            Self::Plans => "Data plans and reports",
            Self::Privacy => "Privacy and history",
            Self::Profiles => "Profiles",
            Self::About => "About",
        }
    }
}

/// What the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// First launch.
    Onboarding,
    /// A tab of the dashboard.
    Dashboard(Tab),
    /// A section of the settings.
    Settings(Section),
    /// The compact dashboard.
    Compact,
}

impl Default for Page {
    fn default() -> Self {
        Self::Dashboard(Tab::default())
    }
}

/// The main window's content.
#[derive(Debug, Default)]
pub struct MainWindow {
    page: Page,
    /// Where "Back" in the settings leads.
    tab: Tab,
    dashboard: Dashboard,
    compact: Compact,
    onboarding: Onboarding,
    /// The settings pages.
    pub settings: SettingsPages,
    /// Whether to ask before the window closes and what was not saved is lost.
    asks_to_close: bool,
}

impl MainWindow {
    /// Opens on the dashboard, or on the first-launch page if that was never completed.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            page: if settings.onboarded {
                Page::default()
            } else {
                Page::Onboarding
            },
            ..Self::default()
        }
    }

    /// The page that is shown.
    #[must_use]
    pub const fn page(&self) -> Page {
        self.page
    }

    /// Shows another page.
    pub fn open(&mut self, page: Page) {
        if let Page::Dashboard(tab) = page {
            self.tab = tab;
        }
        self.page = page;
    }

    /// Returns whether the window can close now. If something in it was not saved, it asks the user,
    /// who answers with [`Action::CloseAnyway`] or stays.
    pub fn may_close(&mut self, settings: &Settings) -> bool {
        self.asks_to_close = self.settings.unsaved(settings).is_some();
        !self.asks_to_close
    }

    /// Whether the next keys are a new shortcut, so that the ones in use must not act.
    #[must_use]
    pub fn records_shortcut(&self) -> bool {
        self.page == Page::Settings(Section::Shortcuts) && self.settings.records_shortcut()
    }

    /// Moves the shared time cursor to a moment, or back to now.
    pub fn look_at(&mut self, moment: Option<slothbar_core::Timestamp>) {
        self.dashboard.timeline.cursor = moment;
    }

    /// Makes the timeline and its list of applications about one metric.
    pub fn look_at_metric(&mut self, metric: slothbar_core::layout::Metric) {
        self.dashboard.timeline.metric = metric;
    }

    /// Makes the page of disks show one disk. A disk that is not there is ignored.
    pub fn look_at_disk(&mut self, disk: slothbar_core::SourceId) {
        self.dashboard.disks.chosen = Some(disk);
    }

    /// Topics that the current page needs. Nothing else has to be measured for the window.
    #[must_use]
    pub fn topics(&self, settings: &Settings) -> Vec<Topic> {
        match self.page {
            Page::Onboarding => Vec::new(),
            Page::Dashboard(tab) => self.dashboard.topics(tab),
            Page::Settings(section) => self.settings.topics(section, settings),
            Page::Compact => compact::TOPICS.to_vec(),
        }
    }

    /// What the current page wants to know from saved history.
    #[must_use]
    pub fn questions(&self, settings: &Settings) -> Vec<Question> {
        match self.page {
            Page::Dashboard(tab) => self.dashboard.questions(tab, &settings.usage.plans),
            Page::Settings(section) => SettingsPages::questions(section),
            _ => Vec::new(),
        }
    }

    /// Draws the window.
    pub fn show(&mut self, ui: &mut Ui, view: &View<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut open = None;
        match self.page {
            Page::Onboarding => {
                let frame = Frame::new().fill(view.palette.panel);
                egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| {
                    if let Some(chosen) = onboarding::show(ui, view, &mut self.onboarding) {
                        actions.extend(chosen);
                        open = Some(Page::default());
                    }
                });
            }
            Page::Compact => {
                let frame = Frame::new().fill(view.palette.panel);
                egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| {
                    let (asked, page) = compact::show(ui, view, &mut self.compact);
                    actions.extend(asked);
                    open = page;
                });
            }
            Page::Dashboard(_) | Page::Settings(_) => {
                open = self.top(ui, view, &mut actions);
                notices(ui, view, &mut actions);
                match self.page {
                    Page::Settings(mut section) => {
                        let pages = &mut self.settings;
                        actions.extend(settings::show(ui, view, pages, &mut section));
                        self.page = Page::Settings(section);
                    }
                    Page::Dashboard(tab) => {
                        let (asked, page) = self.dashboard.show(ui, view, tab);
                        actions.extend(asked);
                        open = open.or(page);
                    }
                    Page::Onboarding | Page::Compact => {}
                }
            }
        }
        if let Some(page) = open {
            self.open(page);
        }
        if self.asks_to_close {
            self.ask_to_close(ui, view, &mut actions);
        }
        actions
    }

    fn ask_to_close(&mut self, ui: &Ui, view: &View<'_>, actions: &mut Vec<Action>) {
        let answer = self.settings.unsaved(view.settings).map(|what| {
            let detail = format!("You have not saved {what}. They are lost if you close now.");
            settings::confirm(
                ui,
                view,
                "Close this window?",
                &detail,
                "Close without saving",
            )
        });
        match answer {
            Some(None) => {}
            Some(Some(true)) => {
                self.asks_to_close = false;
                actions.push(Action::CloseAnyway);
            }
            Some(Some(false)) | None => self.asks_to_close = false,
        }
    }

    /// The row of tabs with the time range and window actions.
    fn top(&mut self, ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) -> Option<Page> {
        let palette = view.palette;
        let mut open = None;
        let frame = Frame::new()
            .fill(palette.window)
            .inner_margin(Margin::symmetric(space::MD as i8, 0));
        Panel::top("tabs")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    // A narrow window has room for a list and not for every tab.
                    let narrow = ui.available_width() < 500.0;
                    if narrow {
                        open = self.tab_list(ui, view);
                    } else {
                        ui.horizontal(|ui| {
                            describe_choices(ui, egui::Role::TabList, "Pages");
                            for tab in Tab::ALL {
                                let selected = self.page == Page::Dashboard(tab);
                                if tab_button(ui, view, tab.name(), selected).clicked() {
                                    open = Some(Page::Dashboard(tab));
                                }
                            }
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let in_settings = matches!(self.page, Page::Settings(_));
                        if icon_button(ui, palette, Icon::Settings, "Settings", in_settings)
                            .clicked()
                        {
                            open = Some(if in_settings {
                                Page::Dashboard(self.tab)
                            } else {
                                Page::Settings(Section::default())
                            });
                        }
                        if icon_button(ui, palette, Icon::Compact, "Compact view", false).clicked()
                        {
                            actions.push(Action::SetCompact {
                                compact: true,
                                on_top: self.compact.pinned,
                            });
                            open = Some(Page::Compact);
                        }
                        let paused = view.host.paused;
                        let name = if paused {
                            "Resume monitoring"
                        } else {
                            "Pause monitoring"
                        };
                        if icon_button(ui, palette, Icon::Pause, name, paused).clicked() {
                            actions.push(Action::SetPaused(!paused));
                        }
                    });
                });
            });
        if matches!(self.page, Page::Dashboard(tab) if tab.has_time_axis()) {
            let frame = frame.inner_margin(Margin::symmetric(space::LG as i8, space::XS as i8));
            Panel::top("range")
                .resizable(false)
                .frame(frame)
                .show(ui, |ui| {
                    self.range(ui, view);
                });
        }
        open
    }

    /// The tabs as a drop-down list.
    fn tab_list(&self, ui: &mut Ui, view: &View<'_>) -> Option<Page> {
        let mut page = self.page;
        let mut pages: Vec<(Page, String)> = Tab::ALL
            .map(|tab| (Page::Dashboard(tab), tab.name().to_owned()))
            .into();
        if matches!(page, Page::Settings(_)) {
            pages.push((page, "Settings".to_owned()));
        }
        ui.add_space(space::XS);
        choice(ui, view.palette, "Page", &pages, &mut page).then_some(page)
    }

    fn range(&mut self, ui: &mut Ui, view: &View<'_>) {
        let palette = view.palette;
        let timeline = &mut self.dashboard.timeline;
        ui.horizontal(|ui| {
            let ranges = Range::ALL.map(|range| (range, range.label()));
            segmented(ui, palette, "Time range", &ranges, &mut timeline.range);
            // Only an hour is kept in memory. Longer comparisons need saved history.
            let short = !matches!(timeline.range, Range::Hour | Range::Day);
            let possible = short || view.usage.is_some();
            timeline.compare &= possible;
            ui.add_enabled_ui(possible, |ui| {
                let label = "Compare with before";
                let name = "Compare with the period before";
                toggle(ui, palette, name, label, &mut timeline.compare);
            });
            // The timeline has its own way back, beside the time that it describes.
            if self.page != Page::Dashboard(Tab::Timeline)
                && let Some(at) = timeline.cursor
            {
                let time = value::time_of_day(at.unix_millis, &view.host.time_zone, true);
                if button(ui, palette, "Back to now")
                    .on_hover_text(format!("Looking at {time}"))
                    .clicked()
                {
                    timeline.cursor = None;
                }
            }
        });
    }
}

fn tab_button(ui: &mut Ui, view: &View<'_>, name: &str, selected: bool) -> egui::Response {
    let palette = view.palette;
    let font = if selected {
        ui_medium(text::BODY)
    } else {
        ui_font(text::BODY)
    };
    let ink = if selected {
        palette.text
    } else {
        palette.text_secondary
    };
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, ink);
    let size = vec2(galley.size().x + space::XL, HIT_TARGET_MIN + space::LG);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    describe_choice(&response, egui::Role::Tab, selected, name);
    if response.hovered() && !selected {
        ui.painter().rect_filled(rect, 0.0, palette.hover);
    }
    if selected {
        slothbar_theme::hang_line(ui.painter(), rect.min, rect.width(), palette.accent);
    }
    let origin = rect.center() - galley.size() / 2.0;
    ui.painter().galley(origin, galley, ink);
    if response.has_focus() {
        focus_ring(ui.painter(), rect.shrink(stroke::BAR), palette);
    }
    response
}

/// Paused monitoring and things that went wrong, above the content.
fn notices(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    let palette = view.palette;
    let frame = Frame::new()
        .fill(palette.window)
        .inner_margin(Margin::symmetric(space::LG as i8, space::SM as i8));
    if view.host.paused {
        Panel::top("paused")
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                    slothbar_theme::logo(ui.painter(), rect, palette, false);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Monitoring is paused").font(ui_medium(text::BODY)));
                        ui.label(
                            "Nothing is being measured. Graphs will show a gap for this time.",
                        );
                    });
                    if primary_button(ui, palette, "Resume").clicked() {
                        actions.push(Action::SetPaused(false));
                    }
                });
            });
    }
    let recording = view
        .snapshot
        .recording_error
        .as_ref()
        .map(|error| format!("Network totals are not being saved: {error}"));
    if view.host.notices.is_empty() && recording.is_none() {
        return;
    }
    Panel::top("notices")
        .resizable(false)
        .frame(frame)
        .show(ui, |ui| {
            let message = |ui: &mut Ui, text: &str, done: bool| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                let (symbol, ink) = if done {
                    (Icon::Check, palette.ok)
                } else {
                    (Icon::Warning, palette.warning)
                };
                icon(ui.painter(), symbol, rect.min, 16.0, ink);
                ui.add(egui::Label::new(text).wrap());
            };
            if let Some(recording) = &recording {
                ui.horizontal_wrapped(|ui| message(ui, recording, false));
            }
            for (index, notice) in view.host.notices.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    message(ui, &notice.text, notice.done);
                    if let Some((label, action)) = &notice.remedy
                        && button(ui, palette, label).clicked()
                    {
                        actions.push((**action).clone());
                    }
                    if icon_button(ui, palette, Icon::Close, "Dismiss", false).clicked() {
                        actions.push(Action::DismissNotice(index));
                    }
                });
            }
            rule(ui, palette);
        });
}
