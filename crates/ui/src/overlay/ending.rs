//! The question before a program is ended, and what became of it.
//!
//! It takes the place of the last rows above the footer, so the list and its figures stay in
//! view. Nothing is ended before the user has answered it.

use std::time::Duration;

use egui::{Rect, pos2, vec2};
use slothbar_core::Timestamp;
use slothbar_core::applications::Application;
use slothbar_core::ending::{EndRefusal, EndRequest, Ending};
use slothbar_core::sample::ProcessKey;
use slothbar_theme::tokens::{HIT_TARGET_MIN, space, text};
use slothbar_theme::{ui_font, ui_medium};

use super::paint::Canvas;
use super::table::{RowId, focus_table, member_name};
use super::window::Window;
use super::{Action, Inputs, Shared};

/// A program that still runs this long after the request is waiting for something.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the good news stays.
const GOODBYE: Duration = Duration::from_secs(4);

const CLOSE: &str = "Close program";
const END: &str = "End now";

/// A program that the user wants to end.
pub(crate) struct EndQuestion {
    subject: RowId,
    /// What it is called in sentences.
    name: String,
    step: Step,
    /// What was asked to end.
    processes: Vec<ProcessKey>,
    take_focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Question,
    /// The system accepted the request.
    Waiting {
        since: Timestamp,
        how: Ending,
    },
    Refused {
        how: Ending,
        why: EndRefusal,
    },
    Gone {
        since: Timestamp,
    },
}

/// The sentences and buttons of one step.
struct Panel {
    title: String,
    text: String,
    buttons: &'static [&'static str],
}

impl EndQuestion {
    pub fn new(subject: RowId, shared: &Shared<'_>) -> Option<Self> {
        let app = shared
            .all_devices
            .iter()
            .find(|app| app.contains(subject.app))?;
        let program = shared.names.name(app);
        let name = match subject.member {
            Some(key) => {
                let member = app.members.iter().find(|member| member.key == key)?;
                format!("{} of {program}", member_name(app, member))
            }
            None => program,
        };
        Some(Self::about(subject, name))
    }

    pub fn about(subject: RowId, name: String) -> Self {
        Self {
            subject,
            name,
            step: Step::Question,
            processes: Vec::new(),
            take_focus: true,
        }
    }

    /// Takes in that the system refused `request`.
    pub fn refused(&mut self, request: &EndRequest, why: EndRefusal) {
        if matches!(self.step, Step::Waiting { .. }) && self.processes == request.processes {
            self.step = Step::Refused {
                how: request.how,
                why,
            };
            self.take_focus = true;
        }
    }

    /// Every process that belongs to the program now. It may have started some since the question
    /// was asked.
    fn targets(&self, apps: &[Application]) -> Vec<ProcessKey> {
        if let Some(member) = self.subject.member {
            let runs = apps.iter().any(|app| app.contains(member));
            return runs.then_some(member).into_iter().collect();
        }
        apps.iter()
            .filter(|app| {
                app.contains(self.subject.app)
                    // Without their parent, its processes count as programs of their own.
                    || self.processes.iter().any(|process| app.contains(*process))
            })
            .flat_map(|app| &app.members)
            .map(|member| member.key)
            .collect()
    }

    /// Looks for it in the latest sample. Returns whether there is still something to say.
    fn follow(&mut self, inputs: &Inputs<'_>, apps: &[Application]) -> bool {
        if let Step::Gone { since } = self.step {
            return inputs.now.elapsed_since(since) < GOODBYE;
        }
        let Some((measured, table)) = &inputs.snapshot.processes.last_good else {
            return true;
        };
        let runs = |key: &ProcessKey| {
            table
                .processes
                .iter()
                // Linux lists a program that has ended until its parent asks for the result.
                .any(|process| process.key == *key && process.memory > 0)
        };
        let gone = match self.step {
            Step::Waiting { since, .. } => {
                measured.monotonic > since.monotonic && !self.processes.iter().any(runs)
            }
            Step::Question => self.targets(apps).is_empty(),
            Step::Refused { .. } | Step::Gone { .. } => false,
        };
        if gone {
            self.step = Step::Gone { since: inputs.now };
        }
        true
    }

    fn panel(&self, now: Timestamp, apps: &[Application]) -> Panel {
        let name = &self.name;
        let (title, text, buttons): (String, String, &'static [&'static str]) = match &self.step {
            Step::Question if self.subject.member.is_some() => (
                format!("End {name}?"),
                "It stops at once. The rest of the program keeps running, but it can lose what was \
                 not saved or stop working."
                    .to_owned(),
                &[END, "Cancel"],
            ),
            Step::Question => {
                let it = match self.targets(apps).len() {
                    0 | 1 => "it".to_owned(),
                    count => format!("its {count} processes"),
                };
                (
                    format!("Close {name}?"),
                    format!(
                        "\"{CLOSE}\" lets it save first. \"{END}\" stops {it} at once, and what \
                         was not saved is lost."
                    ),
                    &[CLOSE, END, "Cancel"],
                )
            }
            Step::Waiting { since, how } => {
                let late = now.elapsed_since(*since) >= PATIENCE;
                match (how, late) {
                    (Ending::Ask, false) => (
                        format!("Closing {name}"),
                        "It may ask you whether to save.".to_owned(),
                        &["Hide"],
                    ),
                    (Ending::Ask, true) => (
                        format!("{name} is still running"),
                        format!(
                            "It may be waiting for your answer, or keep running in the \
                             background. \"{END}\" loses what was not saved."
                        ),
                        &[END, "Leave it running"],
                    ),
                    (Ending::Force, false) => {
                        (format!("Ending {name}"), String::new(), &["Hide"][..])
                    }
                    (Ending::Force, true) => (
                        format!("{name} is still running"),
                        "The system has not ended it yet. It may be waiting for a device."
                            .to_owned(),
                        &["Hide"],
                    ),
                }
            }
            Step::Refused { how, why } => {
                let title = match how {
                    Ending::Ask => format!("{name} was not closed"),
                    Ending::Force => format!("{name} was not ended"),
                };
                let no_window = matches!(why, EndRefusal::NoWindow);
                let text = match why {
                    EndRefusal::Protected => "This computer needs it to work.".to_owned(),
                    EndRefusal::Denied => "The system does not allow it. It may belong to another \
                                           user or run with administrator rights."
                        .to_owned(),
                    EndRefusal::NoWindow => format!(
                        "It has no window that could be closed. \"{END}\" loses what was not saved."
                    ),
                    EndRefusal::Unsupported => "SlothBar cannot do this on this system.".to_owned(),
                    EndRefusal::Failed(error) => format!("The system reported: {error}"),
                };
                (title, text, if no_window { &[END, "Cancel"] } else { &["OK"] })
            }
            Step::Gone { .. } => (format!("{name} has closed"), String::new(), &["OK"]),
        };
        Panel {
            title,
            text,
            buttons,
        }
    }
}

/// Draws the question or the answer above `foot`. Returns where the space above it ends.
pub(crate) fn show(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    foot: f32,
    shared: &mut Shared<'_>,
) -> f32 {
    let (inputs, apps) = (shared.inputs, shared.all_devices);
    let Some(question) = &mut window.question else {
        return foot;
    };
    if !question.follow(inputs, apps) {
        window.question = None;
        return foot;
    }
    let p = canvas.p;
    let panel = question.panel(inputs.now, apps);
    let width = canvas.right() - canvas.left();
    let layout = |text: &str, font, color| {
        let painter = canvas.ui.painter();
        painter.layout(text.to_owned(), font, color, width)
    };
    let title = layout(&panel.title, ui_medium(text::BODY), p.text);
    let body = (!panel.text.is_empty())
        .then(|| layout(&panel.text, ui_font(text::BODY), p.text_secondary));
    let button_height = HIT_TARGET_MIN + 2.0;
    let text_height = title.size().y
        + body
            .as_ref()
            .map_or(0.0, |body| space::HAIR + body.size().y);
    let height = space::MD + text_height + space::SM + button_height + space::MD;
    let top = (foot - height).round();

    let area = Rect::from_min_max(
        pos2(canvas.rect.left(), top),
        pos2(canvas.rect.right(), foot),
    );
    canvas.ui.painter().rect_filled(area, 0.0, p.hover);
    canvas.rule(top, p.border_strong);
    let at = pos2(canvas.left(), top + space::MD);
    let below = at + vec2(0.0, title.size().y + space::HAIR);
    let painter = canvas.ui.painter();
    painter.galley(at, title, p.text);
    if let Some(body) = body {
        painter.galley(below, body, p.text_secondary);
    }
    let sentence = format!("{}. {}", panel.title, panel.text);
    let words = Rect::from_min_size(at, vec2(width, text_height));
    canvas.describe(words, "question", sentence.trim_end_matches(". "));

    let mut x = canvas.left();
    let center = foot - space::MD - button_height / 2.0;
    let mut answer = None;
    for (index, label) in panel.buttons.iter().enumerate() {
        let button = canvas.text_button(pos2(x, center), label);
        if index == 0 && question.take_focus {
            question.take_focus = false;
            button.request_focus();
        }
        if button.clicked() {
            answer = Some(*label);
        }
        x = button.rect.right() + space::SM;
    }
    let how = match answer {
        None => return top,
        Some(CLOSE) => Ending::Ask,
        Some(END) => Ending::Force,
        Some(_) => {
            dismiss(window, canvas.ui);
            return top;
        }
    };
    let processes = question.targets(apps);
    question.processes.clone_from(&processes);
    question.step = Step::Waiting {
        since: inputs.now,
        how,
    };
    question.take_focus = true;
    if !processes.is_empty() {
        let request = EndRequest { processes, how };
        shared.actions.push(Action::EndProgram(request));
    }
    canvas.ui.ctx().request_repaint();
    top
}

/// Takes the question away and gives the keyboard back to the list.
pub(crate) fn dismiss(window: &mut Window, ui: &egui::Ui) {
    window.question = None;
    focus_table(ui);
    ui.ctx().request_repaint();
}
