//! Data plans, how days are counted, and reports on a schedule.

use egui::{RichText, Ui};
use jiff::civil::Date;
use jiff::tz::TimeZoneDatabase;
use slothbar_core::units::UnitBase;
use slothbar_core::usage::{
    Cycle, DataLimits, DataPlan, PlanScope, ReportFormat, ReportSchedule, UsageSettings, Weekday,
};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::ui_medium;

use super::network::adapters;
use super::{profiles, section};
use crate::controls::{
    button, caption, choice, field, option_row, primary_button, rule, show_focus,
};
use crate::{Action, View};

/// The percentages that the page offers.
const ALERTS: [u16; 4] = [50, 75, 90, 100];

/// A plan being written. It is used only once it is saved, so that a limit that is half typed
/// cannot raise an alert.
#[derive(Clone, Debug)]
struct Draft {
    plan: DataPlan,
    /// The first day of a period with a length in days.
    from: String,
    is_new: bool,
}

/// What is typed or waiting for an answer on this page.
#[derive(Debug, Default)]
pub(super) struct State {
    draft: Option<Draft>,
    /// The ID of a plan to delete.
    delete: Option<String>,
    time_zone: Option<String>,
}

impl State {
    /// Whether a plan was entered or changed and not saved.
    pub(super) fn has_draft(&self, usage: &UsageSettings) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            let saved = usage.plans.iter().find(|plan| plan.id == draft.plan.id);
            match saved {
                Some(saved) => *saved != draft.plan,
                None => {
                    !draft.plan.name.trim().is_empty() || draft.plan.limits != DataLimits::default()
                }
            }
        })
    }
}

pub(super) fn show(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut State,
    usage: &mut UsageSettings,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    if usage.plans.is_empty() && state.draft.is_none() {
        let note = "Tell SlothBar what your data plan includes. It then shows what is left, how much you can use each day, and warns you before the data runs out.";
        ui.add(egui::Label::new(note).wrap());
        ui.add_space(space::SM);
    }
    let mut edit = None;
    for plan in &usage.plans {
        if state
            .draft
            .as_ref()
            .is_some_and(|draft| draft.plan.id == plan.id)
        {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&plan.name).font(ui_medium(text::BODY)));
            ui.label(caption(summary(plan, view), palette));
            let name = format!("Change {}", plan.name);
            if button(ui, palette, "Change")
                .accessible_name(name)
                .clicked()
            {
                edit = Some(Draft::of(plan, false, view));
            }
            let name = format!("Delete {}", plan.name);
            if button(ui, palette, "Delete")
                .accessible_name(name)
                .clicked()
            {
                state.delete = Some(plan.id.clone());
            }
        });
        rule(ui, palette);
    }
    state.draft = edit.or(state.draft.take());
    if let Some(draft) = &mut state.draft {
        match form(ui, view, draft) {
            Some(true) => {
                let plan = draft.plan.clone();
                let known = usage.plans.iter_mut().find(|known| known.id == plan.id);
                match known {
                    Some(known) => *known = plan,
                    None => usage.plans.push(plan),
                }
                state.draft = None;
            }
            Some(false) => state.draft = None,
            None => {}
        }
    } else {
        ui.add_space(space::SM);
        if button(ui, palette, "Add a data plan").clicked() {
            // Alerts that were already shown belong to the ID of a plan, so it is never used again.
            let id = format!("plan-{}", view.now.unix_millis);
            state.draft = Some(Draft::of(&DataPlan::new(id, ""), true, view));
        }
    }
    delete(ui, view, state, usage);
    section(ui, view, "Days and weeks");
    calendar(ui, view, state, usage);
    section(ui, view, "Reports on a schedule");
    schedule(ui, view, &mut usage.reports, actions);
}

fn delete(ui: &Ui, view: &View<'_>, state: &mut State, usage: &mut UsageSettings) {
    let Some(id) = &state.delete else { return };
    let Some(plan) = usage.plans.iter().find(|plan| plan.id == *id) else {
        state.delete = None;
        return;
    };
    let question = format!("Delete the plan “{}”?", plan.name);
    let detail = "Its limits and alerts are gone. The usage that was saved stays.";
    if let Some(answer) = profiles::confirm(ui, view, &question, detail, "Delete plan") {
        if answer {
            usage.plans.retain(|plan| plan.id != *id);
        }
        state.delete = None;
    }
}

fn summary(plan: &DataPlan, view: &View<'_>) -> String {
    let units = view.settings.units;
    let limits = [
        (plan.limits.combined, "in total"),
        (plan.limits.download, "down"),
        (plan.limits.upload, "up"),
    ];
    let limits: Vec<String> = limits
        .into_iter()
        .filter_map(|(limit, name)| Some(format!("{} {name}", units.bytes(limit?))))
        .collect();
    let limits = if limits.is_empty() {
        "No limit".to_owned()
    } else {
        limits.join(", ")
    };
    let renews = match plan.cycle {
        Cycle::Day => "every day".to_owned(),
        Cycle::Week => "every week".to_owned(),
        Cycle::Month { day } => format!("every month on day {day}"),
        Cycle::Year => "every year".to_owned(),
        Cycle::Days { count, .. } => format!("every {}", super::days(u32::from(count))),
    };
    format!("{limits}, renews {renews}")
}

/// The kinds of cycle, without their details.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Renewal {
    Day,
    Week,
    Month,
    Year,
    Days,
}

impl Renewal {
    const fn of(cycle: Cycle) -> Self {
        match cycle {
            Cycle::Day => Self::Day,
            Cycle::Week => Self::Week,
            Cycle::Month { .. } => Self::Month,
            Cycle::Year => Self::Year,
            Cycle::Days { .. } => Self::Days,
        }
    }

    const fn cycle(self, today: Date) -> Cycle {
        match self {
            Self::Day => Cycle::Day,
            Self::Week => Cycle::Week,
            Self::Month => Cycle::Month { day: 1 },
            Self::Year => Cycle::Year,
            Self::Days => Cycle::Days {
                count: 30,
                from: today,
            },
        }
    }
}

fn today(view: &View<'_>) -> Date {
    let now = jiff::Timestamp::from_millisecond(view.now.unix_millis).unwrap_or_default();
    now.to_zoned_datetime(view.host.time_zone.clone()).date()
}

impl Draft {
    fn of(plan: &DataPlan, is_new: bool, view: &View<'_>) -> Self {
        let from = match plan.cycle {
            Cycle::Days { from, .. } => from,
            _ => today(view),
        };
        Self {
            plan: plan.clone(),
            from: from.to_string(),
            is_new,
        }
    }

    /// Why it cannot be saved yet.
    fn problem(&self) -> Option<&'static str> {
        let limits = &self.plan.limits;
        if self.plan.name.trim().is_empty() {
            Some("Give the plan a name.")
        } else if [limits.download, limits.upload, limits.combined].contains(&Some(0)) {
            Some("A limit cannot be zero. Untick it for unlimited data.")
        } else if self.from.trim().parse::<Date>().is_err() {
            Some("Write the first day as year-month-day.")
        } else if self.plan.scope == PlanScope::Only(Vec::new()) {
            Some("Tick at least one adapter.")
        } else {
            None
        }
    }
}

/// The form for one plan. Returns whether to save it, once the user has decided.
fn form(ui: &mut Ui, view: &View<'_>, draft: &mut Draft) -> Option<bool> {
    let palette = view.palette;
    ui.add_space(space::SM);
    field(ui, palette, "Name", |ui| {
        let edit = egui::TextEdit::singleline(&mut draft.plan.name)
            .hint_text("Such as Home internet")
            .desired_width(200.0);
        let edit = ui.add(edit);
        show_focus(ui, &edit, palette);
        let _ = edit.accessible_name("Plan name");
    });
    field(ui, palette, "Renews", |ui| cycle(ui, view, draft));
    let limits = &mut draft.plan.limits;
    for (name, bytes) in [
        ("Total limit", &mut limits.combined),
        ("Download limit", &mut limits.download),
        ("Upload limit", &mut limits.upload),
    ] {
        field(ui, palette, name, |ui| limit(ui, view, name, bytes));
    }
    field(ui, palette, "Warn me at", |ui| {
        ui.horizontal_wrapped(|ui| {
            let alerts = &mut draft.plan.alert_at;
            for percent in ALERTS {
                let mut on = alerts.contains(&percent);
                let tick = ui.checkbox(&mut on, format!("{percent}%"));
                show_focus(ui, &tick, palette);
                if tick.changed() {
                    alerts.retain(|known| *known != percent);
                    alerts.extend(on.then_some(percent));
                    alerts.sort_unstable();
                }
            }
        });
    });
    field(ui, palette, "Counts", |ui| {
        let mut all = draft.plan.scope == PlanScope::Automatic;
        let before = all;
        for (option, name) in [
            (true, "All physical adapters"),
            (false, "Only these adapters"),
        ] {
            let radio = ui.radio_value(&mut all, option, name);
            show_focus(ui, &radio, palette);
        }
        if all != before {
            draft.plan.scope = if all {
                PlanScope::Automatic
            } else {
                PlanScope::Only(Vec::new())
            };
        }
        if let PlanScope::Only(ids) = &mut draft.plan.scope {
            adapters(ui, view, ids);
        }
    });
    let problem = draft.problem();
    ui.add_space(space::SM);
    let answer = ui.horizontal(|ui| {
        let label = if draft.is_new {
            "Add plan"
        } else {
            "Save plan"
        };
        let save = ui.add_enabled_ui(problem.is_none(), |ui| {
            primary_button(ui, palette, label).clicked()
        });
        let cancel = button(ui, palette, "Cancel").clicked();
        (save.inner || cancel).then_some(save.inner)
    });
    if let Some(problem) = problem {
        ui.label(caption(problem, palette));
    }
    ui.add_space(space::SM);
    rule(ui, palette);
    if answer.inner == Some(true) {
        draft.plan.name = draft.plan.name.trim().to_owned();
        if let (Cycle::Days { from, .. }, Ok(day)) =
            (&mut draft.plan.cycle, draft.from.trim().parse())
        {
            *from = day;
        }
    }
    answer.inner
}

fn cycle(ui: &mut Ui, view: &View<'_>, draft: &mut Draft) {
    let palette = view.palette;
    let mut renewal = Renewal::of(draft.plan.cycle);
    let options = [
        (Renewal::Month, "Every month"),
        (Renewal::Days, "After a number of days"),
        (Renewal::Week, "Every week"),
        (Renewal::Day, "Every day"),
        (Renewal::Year, "Every year"),
    ]
    .map(|(renewal, name)| (renewal, name.to_owned()));
    if choice(ui, palette, "Renews", &options, &mut renewal) {
        draft.plan.cycle = renewal.cycle(today(view));
    }
    match &mut draft.plan.cycle {
        Cycle::Month { day } => {
            ui.horizontal(|ui| {
                ui.label("on day");
                let number = ui.add(egui::DragValue::new(day).range(1..=31));
                show_focus(ui, &number, palette);
                let _ = number.accessible_name("Day of the month");
            });
            if *day > 28 {
                let note = "In a shorter month it renews on the last day.";
                ui.add(egui::Label::new(caption(note, palette)).wrap());
            }
        }
        Cycle::Days { count, .. } => {
            ui.horizontal_wrapped(|ui| {
                ui.label("every");
                let number = ui.add(egui::DragValue::new(count).range(1..=366).suffix(" days"));
                show_focus(ui, &number, palette);
                let _ = number.accessible_name("Days in a period");
                ui.label("counted from");
                let edit = egui::TextEdit::singleline(&mut draft.from).desired_width(88.0);
                let edit = ui.add(edit);
                show_focus(ui, &edit, palette);
                let _ = edit.accessible_name("First day, as year, month and day");
            });
        }
        Cycle::Day | Cycle::Week | Cycle::Year => {}
    }
}

/// A limit in gigabytes that can be turned off.
fn limit(ui: &mut Ui, view: &View<'_>, name: &str, bytes: &mut Option<u64>) {
    let (size, unit) = match view.settings.units.base {
        UnitBase::Decimal => (1e9, " GB"),
        UnitBase::Binary => (1_073_741_824.0, " GiB"),
    };
    optional_amount(ui, view, name, bytes, (size, unit), "Unlimited");
}

/// A number in units of a given size, or nothing.
pub(super) fn optional_amount(
    ui: &mut Ui,
    view: &View<'_>,
    name: &str,
    bytes: &mut Option<u64>,
    (size, unit): (f64, &str),
    none: &str,
) {
    ui.horizontal(|ui| {
        let mut on = bytes.is_some();
        let tick = ui.checkbox(&mut on, "");
        show_focus(ui, &tick, view.palette);
        if tick.changed() {
            *bytes = on.then_some((100.0 * size) as u64);
        }
        let _ = tick.accessible_name(name);
        let Some(bytes) = bytes else {
            ui.label(caption(none, view.palette));
            return;
        };
        let mut amount = *bytes as f64 / size;
        let number = egui::DragValue::new(&mut amount)
            .range(0.0..=1_000_000.0)
            .speed(1.0)
            .max_decimals(2)
            .suffix(unit);
        let number = ui.add(number);
        show_focus(ui, &number, view.palette);
        if number.changed() {
            *bytes = (amount * size).round() as u64;
        }
        let _ = number.accessible_name(format!("{name}, amount"));
    });
}

fn calendar(ui: &mut Ui, view: &View<'_>, state: &mut State, usage: &mut UsageSettings) {
    let palette = view.palette;
    field(ui, palette, "Week starts on", |ui| {
        let days = [
            (Weekday::Monday, "Monday"),
            (Weekday::Tuesday, "Tuesday"),
            (Weekday::Wednesday, "Wednesday"),
            (Weekday::Thursday, "Thursday"),
            (Weekday::Friday, "Friday"),
            (Weekday::Saturday, "Saturday"),
            (Weekday::Sunday, "Sunday"),
        ]
        .map(|(day, name)| (day, name.to_owned()));
        choice(ui, palette, "Week starts on", &days, &mut usage.week_start);
    });
    let own = usage.time_zone.is_some() || state.time_zone.is_some();
    let mut use_own = own;
    option_row(
        ui,
        palette,
        "Use another time zone for days",
        "A day starts at midnight in the time zone of this computer. Change that if your provider counts in another one.",
        &mut use_own,
    );
    if use_own != own {
        usage.time_zone = None;
        let current = view.host.time_zone.iana_name().unwrap_or("UTC");
        state.time_zone = use_own.then(|| current.to_owned());
    }
    if !use_own {
        return;
    }
    let typed = state
        .time_zone
        .get_or_insert_with(|| usage.time_zone.clone().unwrap_or_default());
    field(ui, palette, "Time zone", |ui| {
        let edit = egui::TextEdit::singleline(typed)
            .hint_text("Asia/Karachi")
            .desired_width(200.0);
        let edit = ui.add(edit);
        show_focus(ui, &edit, palette);
        let _ = edit.accessible_name("Time zone");
        // The names built into SlothBar are the ones that usage is counted with.
        if TimeZoneDatabase::bundled().get(typed.trim()).is_ok() {
            usage.time_zone = Some(typed.trim().to_owned());
        } else {
            let note = "Not a known time zone. Write it like Europe/Berlin.";
            ui.label(caption(note, palette).color(palette.warning));
        }
    });
}

fn schedule(ui: &mut Ui, view: &View<'_>, reports: &mut ReportSchedule, actions: &mut Vec<Action>) {
    let palette = view.palette;
    option_row(
        ui,
        palette,
        "Save a report after each period",
        "Reports are files on this computer. SlothBar sends them nowhere.",
        &mut reports.enabled,
    );
    if !reports.enabled {
        return;
    }
    field(ui, palette, "Period", |ui| {
        let mut renewal = Renewal::of(reports.cycle);
        let options = [
            (Renewal::Day, "Every day"),
            (Renewal::Week, "Every week"),
            (Renewal::Month, "Every month"),
            (Renewal::Year, "Every year"),
        ]
        .map(|(renewal, name)| (renewal, name.to_owned()));
        if choice(ui, palette, "Report period", &options, &mut renewal) {
            reports.cycle = renewal.cycle(today(view));
        }
    });
    field(ui, palette, "Formats", |ui| {
        ui.horizontal(|ui| {
            for (format, name) in [
                (ReportFormat::Pdf, "PDF"),
                (ReportFormat::Csv, "CSV"),
                (ReportFormat::Json, "JSON"),
            ] {
                let mut on = reports.formats.contains(&format);
                let tick = ui.checkbox(&mut on, name);
                show_focus(ui, &tick, palette);
                if tick.changed() {
                    reports.formats.retain(|known| *known != format);
                    reports.formats.extend(on.then_some(format));
                }
            }
        });
        if reports.formats.is_empty() {
            let note = "Tick at least one, or no report is saved.";
            ui.label(caption(note, palette).color(palette.warning));
        }
    });
    field(ui, palette, "Folder", |ui| {
        let folder = match &reports.folder {
            None => "The folder “reports” beside the history".to_owned(),
            Some(_) if view.settings.privacy_mode => "Hidden by privacy mode".to_owned(),
            Some(folder) => folder.display().to_string(),
        };
        ui.add(egui::Label::new(folder).wrap());
        ui.horizontal(|ui| {
            if button(ui, palette, "Choose a folder").clicked() {
                actions.push(Action::ChooseReportFolder);
            }
            if reports.folder.is_some() && button(ui, palette, "Use the usual one").clicked() {
                reports.folder = None;
            }
        });
    });
}
