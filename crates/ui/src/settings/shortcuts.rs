//! Keyboard shortcuts that work while another program is in front.

use egui::{Event, EventFilter, Ui};
use slothbar_core::layout::Metric;
use slothbar_core::shortcut::{Key, Modifiers, Shortcut, ShortcutAction, Shortcuts};
use slothbar_theme::tokens::space;

use super::section;
use crate::controls::{button, caption, field, note_below, primary_button};
use crate::{View, value};

/// What is being chosen on this page.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The action whose new shortcut the user presses next.
    recording: Option<ShortcutAction>,
    /// What the user pressed for an action and why it is not in use.
    answer: Option<(ShortcutAction, Answer)>,
}

#[derive(Clone, Copy, Debug)]
enum Answer {
    Refused(&'static str),
    /// The shortcut belongs to another action.
    Taken(Shortcut),
}

impl State {
    /// Whether the next keys are a new shortcut. The ones in use must not act meanwhile.
    pub(super) const fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
}

pub(super) fn show(ui: &mut Ui, view: &View<'_>, state: &mut State, shortcuts: &mut Shortcuts) {
    let palette = view.palette;
    let problems = match &view.host.shortcuts {
        Ok(problems) => problems.as_slice(),
        Err(reason) => {
            state.recording = None;
            ui.add(egui::Label::new(reason).wrap());
            return;
        }
    };
    let note = "These shortcuts work while another program is in front. None is set until you choose one. Hold at least two of Ctrl, Alt and Shift with a letter or digit, or one of them with a function key.";
    ui.add(egui::Label::new(caption(note, palette)).wrap());
    ui.add_space(space::MD);
    let row = |ui: &mut Ui, state: &mut State, shortcuts: &mut Shortcuts, action| {
        let problem = problems.iter().find(|(known, _)| *known == action);
        let problem = problem.map(|(_, reason)| reason.as_str());
        entry(ui, view, state, shortcuts, action, problem);
    };
    // Without metrics on a taskbar there is nothing to move the keyboard to.
    let strip = ShortcutAction::FocusStrip;
    if view.host.taskbar_place().is_some() || shortcuts.get(strip).is_some() {
        row(ui, state, shortcuts, strip);
    }
    row(ui, state, shortcuts, ShortcutAction::OpenWindow);
    if shortcuts.iter().any(|(_, shortcut)| is_alt_gr(shortcut)) {
        let note = "On many keyboards AltGr is the same as Ctrl+Alt. If you type a character such as \u{20ac} or @ with it, choose another combination for that key.";
        ui.add(egui::Label::new(caption(note, palette)).wrap());
    }
    section(ui, view, "Open the details of a metric");
    for metric in Metric::ALL {
        row(ui, state, shortcuts, ShortcutAction::OpenMetric(metric));
    }
}

const fn name(action: ShortcutAction) -> &'static str {
    match action {
        ShortcutAction::FocusStrip => "Go to the taskbar",
        ShortcutAction::OpenWindow => "Open SlothBar",
        ShortcutAction::OpenMetric(metric) => value::name(metric),
    }
}

fn entry(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut State,
    shortcuts: &mut Shortcuts,
    action: ShortcutAction,
    problem: Option<&str>,
) {
    let palette = view.palette;
    let current = shortcuts.get(action);
    field(ui, palette, name(action), |ui| {
        ui.horizontal_wrapped(|ui| {
            let recording = state.recording == Some(action);
            let label = match current {
                _ if recording => "Press the keys".to_owned(),
                Some(shortcut) => shortcut.to_string(),
                None => "Choose".to_owned(),
            };
            let chooser = button(ui, palette, &label);
            let chooser = chooser.accessible_name(format!("{}: {label}", name(action)));
            if recording {
                record(ui, &chooser, state, shortcuts, action);
            } else if chooser.clicked() {
                state.recording = Some(action);
                state.answer = None;
                chooser.request_focus();
            }
            if recording {
                ui.label(caption("Esc cancels", palette));
            } else if current.is_some() {
                let remove = button(ui, palette, "Remove");
                let remove = remove.accessible_name(format!("Remove the one for {}", name(action)));
                if remove.clicked() {
                    shortcuts.set(action, None);
                    state.answer = None;
                }
            }
        });
        if let Some(problem) = problem
            && !state.is_recording()
        {
            ui.colored_label(palette.warning, problem);
        }
        match state.answer {
            Some((asked, Answer::Refused(reason))) if asked == action => {
                note_below(ui, palette, &format!("{reason}."));
            }
            Some((asked, Answer::Taken(shortcut))) if asked == action => {
                let Some(owner) = shortcuts.action(shortcut) else {
                    state.answer = None;
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    let owner = name(owner);
                    ui.label(format!("{shortcut} belongs to \u{201c}{owner}\u{201d}."));
                    if primary_button(ui, palette, "Use it here").clicked() {
                        shortcuts.set(action, Some(shortcut));
                        state.answer = None;
                    }
                    if button(ui, palette, "Leave it").clicked() {
                        state.answer = None;
                    }
                });
            }
            _ => {}
        }
    });
}

/// Waits for a combination of keys while `chooser` has the keyboard.
fn record(
    ui: &Ui,
    chooser: &egui::Response,
    state: &mut State,
    shortcuts: &mut Shortcuts,
    action: ShortcutAction,
) {
    // Leaving the button or the window ends it, because other shortcuts are off until then.
    let left = chooser.lost_focus() || chooser.clicked_elsewhere();
    if left || ui.input(|input| input.viewport().focused == Some(false)) {
        state.recording = None;
        return;
    }
    let every_key = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(chooser.id, every_key));
    let pressed = ui.input_mut(|input| {
        let pressed = input.events.iter().find_map(|event| match event {
            Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                modifiers,
            } if !is_modifier(*key) => Some((*key, *physical_key, *modifiers)),
            _ => None,
        });
        if pressed.is_some() {
            input
                .events
                .retain(|event| !matches!(event, Event::Key { .. }));
        }
        pressed
    });
    let Some((logical, physical, held)) = pressed else {
        return;
    };
    // The key that began the recording can arrive once more.
    let plain = held.is_none();
    if plain && matches!(logical, egui::Key::Enter | egui::Key::Space) {
        return;
    }
    state.recording = None;
    if plain && matches!(logical, egui::Key::Escape | egui::Key::Tab) {
        return;
    }
    let modifiers = Modifiers {
        control: held.ctrl,
        alt: held.alt,
        shift: held.shift,
        system: held.mac_cmd,
    };
    // With Shift a digit is another character, but its key is still the one with the digit.
    let key = key(logical).or_else(|| key(physical?));
    let shortcut = key
        .ok_or("Use a letter, a digit or a function key")
        .and_then(|key| Shortcut::new(modifiers, key));
    let answer = match shortcut {
        Err(reason) => Answer::Refused(reason),
        Ok(shortcut) => match shortcuts.action(shortcut) {
            Some(owner) if owner != action => Answer::Taken(shortcut),
            _ => {
                shortcuts.set(action, Some(shortcut));
                return;
            }
        },
    };
    state.answer = Some((action, answer));
}

/// Whether the key only changes others, and so begins a combination.
const fn is_modifier(key: egui::Key) -> bool {
    use egui::Key::{
        AltLeft, AltRight, ControlLeft, ControlRight, ShiftLeft, ShiftRight, SuperLeft, SuperRight,
    };
    matches!(
        key,
        AltLeft
            | AltRight
            | ControlLeft
            | ControlRight
            | ShiftLeft
            | ShiftRight
            | SuperLeft
            | SuperRight
    )
}

/// Whether Windows takes the shortcut for AltGr with a character, as in Ctrl+Alt+E for the euro
/// sign on many keyboards.
fn is_alt_gr(shortcut: Shortcut) -> bool {
    let held = shortcut.modifiers();
    let both = held.control && held.alt && !held.system;
    cfg!(windows) && both && matches!(shortcut.key(), Key::Character(_))
}

fn key(key: egui::Key) -> Option<Key> {
    // Letters, digits and function keys have the same names in both.
    key.name().parse().ok()
}
