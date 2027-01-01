//! Ending a program: what is asked first, what is requested and what is said afterwards.

use slothbar_core::ending::{EndRefusal, EndRequest, Ending};

use super::*;

impl Screen {
    /// What the user has confirmed since the last call.
    fn requests(&mut self) -> Vec<EndRequest> {
        std::mem::take(&mut self.actions)
            .into_iter()
            .filter_map(|action| match action {
                Action::EndProgram(request) => Some(request),
                _ => None,
            })
            .collect()
    }

    fn hover(&mut self, part: &str) {
        let pos = self.place(part).center();
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(Vec::new());
    }

    /// Asks to close Chrome with the button in its row.
    fn ask_about_chrome(&mut self) {
        self.hover("chrome, ");
        self.click("Close chrome");
        self.frame(Vec::new());
        assert!(self.shows("Close chrome?"), "{:#?}", self.labels());
    }

    fn chrome_processes(&self) -> usize {
        let (_, table) = self
            .snapshot
            .processes
            .last_good
            .as_ref()
            .expect("measured");
        let chrome = table.processes.iter();
        chrome
            .filter(|process| &*process.name == "chrome.exe")
            .count()
    }
}

#[test]
fn a_program_is_closed_only_after_the_question() {
    for metric in [Metric::Cpu, Metric::Memory, Metric::Gpu] {
        let mut screen = Screen::open(metric);
        screen.ask_about_chrome();
        assert_eq!(screen.requests(), [], "{metric:?}");
        screen.click("Cancel");
        screen.frame(Vec::new());
        assert!(!screen.shows("Close chrome?"));
        assert_eq!(screen.requests(), [], "{metric:?}");

        screen.ask_about_chrome();
        screen.click("Close program");
        let requests = screen.requests();
        assert_eq!(requests.len(), 1, "{metric:?}");
        assert_eq!(requests[0].how, Ending::Ask);
        assert_eq!(requests[0].processes[0], chrome());
        assert_eq!(requests[0].processes.len(), screen.chrome_processes());
        assert!(screen.shows("Closing chrome"));

        screen.advance(2, |snapshot| remove(snapshot, |name| name == "chrome.exe"));
        assert!(screen.shows("chrome has closed"), "{:#?}", screen.labels());
        screen.advance(5, |snapshot| remove(snapshot, |name| name == "chrome.exe"));
        screen.frame(Vec::new());
        assert!(!screen.shows("chrome has closed"));
    }
}

#[test]
fn a_program_that_does_not_close_can_be_ended() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.ask_about_chrome();
    screen.click("Close program");
    screen.requests();
    screen.advance(2, |_| {});
    assert!(!screen.shows("End now"));
    screen.advance(4, |_| {});
    assert!(screen.shows("chrome is still running"));
    assert_eq!(screen.requests(), []);
    screen.click("End now");
    let requests = screen.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].how, Ending::Force);
    assert!(screen.shows("Ending chrome"));
}

#[test]
fn a_refusal_is_explained() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.ask_about_chrome();
    screen.click("Close program");
    let request = screen.requests().remove(0);
    screen.overlays.refuse_end(&request, &EndRefusal::NoWindow);
    screen.frame(Vec::new());
    assert!(screen.shows("It has no window"));
    screen.click("End now");
    let request = screen.requests().remove(0);
    assert_eq!(request.how, Ending::Force);
    screen.overlays.refuse_end(&request, &EndRefusal::Denied);
    screen.frame(Vec::new());
    assert!(screen.shows("chrome was not ended. The system does not allow it"));
    screen.click("OK");
    screen.frame(Vec::new());
    assert!(!screen.shows("was not ended"));
}

#[test]
fn the_keyboard_can_close_a_program() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.press(Key::ArrowDown, Modifiers::NONE);
    let selected = |screen: &Screen| screen.overlays.windows[0].table.selected;
    while selected(&screen).is_none_or(|row| row.app != chrome()) {
        screen.press(Key::ArrowDown, Modifiers::NONE);
    }
    screen.press(Key::Delete, Modifiers::NONE);
    screen.frame(Vec::new());
    assert!(screen.shows("Close chrome?"));
    assert_eq!(screen.focus.as_deref(), Some("Close program"));

    // Escape takes the question away, and not the overlay.
    screen.press(Key::Escape, Modifiers::NONE);
    screen.frame(Vec::new());
    assert!(!screen.shows("Close chrome?"));
    assert_eq!(screen.overlays.windows.len(), 1);
    assert!(
        screen
            .focus
            .as_ref()
            .is_some_and(|label| label.starts_with("Applications"))
    );
    assert_eq!(screen.requests(), []);

    screen.press(Key::Delete, Modifiers::NONE);
    screen.frame(Vec::new());
    screen.press(Key::Enter, Modifiers::NONE);
    assert_eq!(screen.requests().len(), 1);
}

#[test]
fn what_the_computer_needs_is_not_offered() {
    let mut screen = Screen::open(Metric::Cpu);
    screen.click("Search applications");
    screen.frame(vec![Event::Text("explorer".to_owned())]);
    screen.hover("explorer, ");
    assert!(!screen.shows("Close explorer"), "{:#?}", screen.labels());
    screen.press(Key::ArrowDown, Modifiers::NONE);
    screen.press(Key::ArrowDown, Modifiers::NONE);
    assert!(screen.overlays.windows[0].table.selected.is_some());
    screen.press(Key::Delete, Modifiers::NONE);
    screen.frame(Vec::new());
    assert!(screen.overlays.windows[0].question.is_none());
}

#[test]
fn a_moment_in_the_past_offers_nothing_to_close() {
    let mut screen = Screen::new();
    screen.record_past(600, |_, _| {});
    screen.click_metric(Metric::Cpu);
    screen
        .overlays
        .select(screen.now.monotonic - Duration::from_secs(120));
    screen.frame(Vec::new());
    screen.frame(Vec::new());
    screen.hover("chrome, ");
    assert!(!screen.shows("Close chrome"), "{:#?}", screen.labels());
}

#[test]
fn the_inspector_closes_its_program_or_one_process() {
    let mut screen = Screen::inspecting(chrome());
    screen.click("Close program…");
    screen.frame(Vec::new());
    screen.click("Close program");
    let requests = screen.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].processes.len(), screen.chrome_processes());

    let mut screen = Screen::inspecting(chrome());
    screen.hover("GPU process, ");
    screen.click("End GPU process");
    screen.frame(Vec::new());
    assert!(
        screen.shows("End GPU process of chrome?"),
        "{:#?}",
        screen.labels()
    );
    assert!(!screen.shows("lets it save first"));
    screen.click("End now");
    let requests = screen.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].how, Ending::Force);
    assert_eq!(requests[0].processes.len(), 1);
    assert_ne!(requests[0].processes[0], chrome());
}
