//! Opens and closes a small window several times and prints how long each part took. The windows,
//! threads and memory of the process should be back at the start every time.
//!
//!     cargo run --release -p slothbar-window --example repeat -- [TIMES]

use std::error::Error;
use std::time::{Duration, Instant};

use egui::{Ui, ViewportBuilder, ViewportCommand, ViewportId};
use slothbar_window::Program;
use winit::event_loop::EventLoop;

const SHOWN: Duration = Duration::from_millis(400);

struct Window {
    asked: Instant,
    /// When its first frame was finished.
    drawn: Option<Instant>,
    exists: bool,
}

impl Program for Window {
    fn frame(&mut self, ui: &mut Ui) {
        if self.exists && self.drawn.is_none() {
            self.drawn = Some(Instant::now());
            println!("shown after {:?}", self.asked.elapsed());
        }
        let builder = builder()
            .with_title("SlothBar repeat")
            .with_inner_size([420.0, 560.0])
            .with_position([200.0, 100.0]);
        let id = ViewportId::from_hash_of("repeat");
        ui.ctx().show_viewport_immediate(id, builder, |ui, _| {
            self.exists = ui.input(|input| input.viewport().title.is_some());
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("Drawn by the processor");
                ui.label("This window closes by itself.");
            });
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        });
        if self.drawn.is_some_and(|drawn| drawn.elapsed() > SHOWN) {
            ui.ctx()
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
    }
}

fn builder() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_decorations(false)
        .with_transparent(true)
}

fn main() -> Result<(), Box<dyn Error>> {
    let times = std::env::args().nth(1).map_or(Ok(5), |word| word.parse())?;
    let started = Instant::now();
    let mut event_loop = EventLoop::with_user_event().build()?;
    let mut spare = slothbar_window::prepare(&mut event_loop, builder())?;
    println!("prepared after {:?}", started.elapsed());
    for _ in 0..times {
        let asked = Instant::now();
        slothbar_window::run(&mut event_loop, None, &mut spare, |_| Window {
            asked,
            drawn: None,
            exists: false,
        })?;
        println!("closed after {:?}", asked.elapsed());
        std::thread::sleep(SHOWN);
    }
    Ok(())
}
