//! What is hidden, kept and contacted.

use egui::{RichText, Ui};
use slothbar_core::settings::{Settings, SpeedTestServer};
use slothbar_core::usage::Retention;
use slothbar_theme::tokens::space;

use super::{days, network, profiles, section};
use crate::controls::{button, caption, field, option_row, show_focus};
use crate::records::Forget;
use crate::{Action, View, value};

/// What is waiting for an answer on this page.
#[derive(Debug, Default)]
pub(super) struct State {
    /// A deletion that waits for confirmation.
    forget: Option<Forget>,
    /// Changed times that are not used yet, because shorter ones delete history.
    retention: Option<Retention>,
    /// Whether to ask before those are used.
    shorten: bool,
    /// Whether to ask before the backup replaces the history.
    restore: bool,
}

pub(super) fn show(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut State,
    settings: &mut Settings,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    option_row(
        ui,
        palette,
        "Privacy mode",
        "Hides addresses, Wi-Fi names and connection partners, for screenshots and shared screens.",
        &mut settings.privacy_mode,
    );
    option_row(
        ui,
        palette,
        "Record applications in the background",
        &format!(
            "Lets you look back at what was running. Every minute, the 24 busiest applications are saved on this computer with their use of the processor, memory and network, for {}. Without it, SlothBar knows only the last hour, and only while a list of applications was open.",
            days(settings.usage.retention.limited().application_days)
        ),
        &mut settings.application_history,
    );
    option_row(
        ui,
        palette,
        "Track disk use per program",
        &format!(
            "Adds up how much each program reads and writes, for the page of disks. The names of programs and their totals are saved on this computer for {}. Programs are then measured while no window is open too.",
            days(settings.usage.retention.limited().program_days)
        ),
        &mut settings.usage.record_disk_use,
    );
    let applications = view.records.deletion(Forget::Applications);
    let saved = applications.is_some_and(|known| known.is_ok_and(|known| known.applications > 0));
    ui.horizontal(|ui| {
        let recorded = saved || !view.activity.is_empty();
        ui.add_enabled_ui(recorded, |ui| {
            if button(ui, palette, "Forget applications").clicked() {
                state.forget = Some(Forget::Applications);
            }
        });
        if !recorded {
            ui.label(caption("Nothing is recorded", palette));
        }
    });
    section(ui, view, "Saved on this computer");
    if let Some(folder) = &view.host.data_folder {
        let what = "Settings, network traffic and the average of other readings per minute, when the computer was off, outages while internet quality is checked, results of speed tests, applications and the disk use of programs if you turn that on, sent alerts, and a daily backup of all of this. Reports are saved only when you ask for them.";
        ui.add(egui::Label::new(what).wrap());
        ui.add_space(space::SM);
        ui.label("The folder is:");
        let shown = if settings.privacy_mode {
            "Hidden by privacy mode"
        } else {
            folder
        };
        ui.add(egui::Label::new(RichText::new(shown).monospace()).wrap());
    } else {
        ui.label("Nothing is saved, because no folder for it is available.");
    }
    if let Some(Ok(all)) = view.records.deletion(Forget::Everything)
        && all.entries + all.applications > 0
    {
        ui.add_space(space::SM);
        if button(ui, palette, "Delete all history").clicked() {
            state.forget = Some(Forget::Everything);
        }
    }
    if let Some(what) = state.forget
        && let Some(answer) = confirm_deletion(ui, view, what)
    {
        actions.extend(answer.then_some(Action::Delete(what)));
        state.forget = None;
    }
    record(ui, view, state, settings);
    backups(ui, view, state, actions);
    section(ui, view, "Servers that SlothBar contacts");
    for line in contacted(settings) {
        ui.add(egui::Label::new(line).wrap());
    }
}

/// Every connection that SlothBar makes with these settings.
fn contacted(settings: &Settings) -> Vec<String> {
    let mut lines = Vec::new();
    if settings.quality.enabled {
        lines.push(format!(
            "Internet quality checks contact {} and your router, and ask the name servers of your system for {}.",
            network::server_names(&settings.quality.targets),
            settings.quality.dns_name
        ));
    }
    match &settings.speed_test.server {
        None => {}
        Some(SpeedTestServer::MLab) => lines.push(
            "Speed tests contact Measurement Lab, which publishes the results with your public IP address."
                .to_owned(),
        ),
        Some(SpeedTestServer::LibreSpeed(_)) if settings.privacy_mode => {
            lines.push("Speed tests contact the LibreSpeed server that you entered.".to_owned());
        }
        Some(SpeedTestServer::LibreSpeed(address)) => {
            lines.push(format!("Speed tests contact {address}."));
        }
    }
    if settings.public_address.enabled {
        let services = network::address_services(&settings.public_address);
        lines.push(format!("Your public address comes from {services}."));
    }
    lines.push(if lines.is_empty() {
        "None. There is no account, no tracking and no automatic update check.".to_owned()
    } else {
        "Nothing else is contacted.".to_owned()
    });
    lines
}

/// What is recorded besides applications, and for how long all of it is kept.
fn record(ui: &mut Ui, view: &View<'_>, state: &mut State, settings: &mut Settings) {
    let palette = view.palette;
    section(ui, view, "How long history is kept");
    option_row(
        ui,
        palette,
        "Record system metrics and disk health",
        "Record processor, memory and graphics use, daily disk health and changes in disk errors. Also check for disk warnings while the window is closed.",
        &mut settings.usage.record_metrics,
    );
    let saved = settings.usage.retention.limited();
    let mut wanted = state.retention.unwrap_or(saved);
    for (name, count) in [
        ("Each minute", &mut wanted.minute_days),
        ("Each hour", &mut wanted.hour_days),
        ("Each day", &mut wanted.day_days),
        ("Applications", &mut wanted.application_days),
        ("Disk use", &mut wanted.program_days),
    ] {
        field(ui, palette, name, |ui| {
            let number = ui.add(
                egui::DragValue::new(count)
                    .range(1..=36_500)
                    .suffix(" days"),
            );
            show_focus(ui, &number, palette);
            let _ = number.accessible_name(format!("{name}, days"));
        });
    }
    state.retention = (wanted != saved).then_some(wanted);
    let Some(changed) = state.retention else {
        let note = "Older history has less detail: first minutes, then hours, then days.";
        ui.add(egui::Label::new(caption(note, palette)).wrap());
        return;
    };
    // Coarse history cannot be shorter than fine history.
    let used = changed.limited();
    let shorter = used.minute_days < saved.minute_days
        || used.hour_days < saved.hour_days
        || used.day_days < saved.day_days
        || used.application_days < saved.application_days
        || used.program_days < saved.program_days;
    if used != changed {
        let note = format!(
            "This will be {} for minutes, {} for hours and {} for days, because older history cannot have more detail.",
            days(used.minute_days),
            days(used.hour_days),
            days(used.day_days)
        );
        ui.add(egui::Label::new(caption(note, palette)).wrap());
    }
    ui.horizontal(|ui| {
        if button(ui, palette, "Use these times").clicked() {
            if shorter {
                state.shorten = true;
            } else {
                settings.usage.retention = used;
                state.retention = None;
            }
        }
        if button(ui, palette, "Undo").clicked() {
            state.retention = None;
        }
    });
    if state.shorten {
        let detail = "Everything older is deleted, or kept with less detail. It cannot be undone.";
        let question = "Keep history for a shorter time?";
        if let Some(answer) = profiles::confirm(ui, view, question, detail, "Keep it shorter") {
            if answer {
                settings.usage.retention = used;
            }
            state.retention = None;
            state.shorten = false;
        }
    }
}

fn backups(ui: &mut Ui, view: &View<'_>, state: &mut State, actions: &mut Vec<Action>) {
    let Some(usage) = view.usage.filter(|usage| usage.updated_at > 0) else {
        return;
    };
    let palette = view.palette;
    let units = view.settings.units;
    section(ui, view, "Size and backup");
    let storage = usage.storage;
    let mut line = format!("History takes {}.", units.bytes(storage.database));
    if let Some(at) = storage.backed_up_at {
        let age = view.now.unix_millis.saturating_sub(at) / 1000;
        let age = value::duration(u64::try_from(age).unwrap_or(0));
        line.push_str(&format!(
            " Backups and copies take {}. The last backup was made {age} ago.",
            units.bytes(storage.copies)
        ));
    } else {
        line.push_str(" There is no backup yet. One is made every day.");
    }
    ui.add(egui::Label::new(line).wrap());
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        if button(ui, palette, "Back up now").clicked() {
            actions.push(Action::BackUp);
        }
        if storage.backed_up_at.is_some() && button(ui, palette, "Restore the backup").clicked() {
            state.restore = true;
        }
    });
    if state.restore {
        let question = "Replace the history with the last backup?";
        let detail = "What was recorded since that backup is no longer shown. A copy of the current history is kept beside it.";
        if let Some(answer) = profiles::confirm(ui, view, question, detail, "Restore the backup") {
            actions.extend(answer.then_some(Action::RestoreBackup));
            state.restore = false;
        }
    }
}

/// Says how much would be gone, and asks. Waits until that is known.
fn confirm_deletion(ui: &Ui, view: &View<'_>, what: Forget) -> Option<bool> {
    // Without saved history, what is in memory can still be forgotten.
    let known = view.records.deletion(what)?.unwrap_or_default();
    let (question, detail, action) = match what {
        Forget::Applications => (
            "Forget which applications were running and what they read and wrote?",
            if known.applications == 0 {
                "This forgets the last hour, which is only in memory.".to_owned()
            } else {
                format!(
                    "This deletes {} saved entries, the last hour in memory, and the backups, because they hold the same entries. A new backup is made within a day.",
                    known.applications
                )
            },
            "Forget applications",
        ),
        Forget::Everything => (
            "Delete all history?",
            format!(
                "This deletes the record of {} of traffic, {} entries in total, and every backup. It cannot be undone. Reports you saved stay.",
                view.settings.units.bytes(known.traffic_bytes),
                known.entries + known.applications
            ),
            "Delete all history",
        ),
    };
    profiles::confirm(ui, view, question, &detail, action)
}
