//! Keyboard shortcuts, taken from the X server for the whole display.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use slothbar_core::shortcut::{Key, Shortcut, ShortcutAction, Shortcuts};
use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, ModMask, Window,
    WindowClass,
};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;

use crate::ShellError;
use crate::shortcut::ShortcutListener;
use crate::tray::Wake;

/// The code of the F1 key in every keyboard layout. The others follow it.
const F1: u32 = 0xffbe;
/// Caps Lock and Num Lock are modifiers to the X server, so a shortcut is needed for each state.
/// Num Lock is the second modifier in every common layout.
const LOCKS: [ModMask; 2] = [ModMask::LOCK, ModMask::M2];
const HELD: u16 = 0b1111_1111;

#[derive(Default)]
struct Reported {
    pressed: Vec<ShortcutAction>,
    problems: Vec<(ShortcutAction, String)>,
}

struct Shared {
    state: Mutex<Reported>,
    wake: Wake,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Reported> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Shortcuts on X11.
pub struct X11Shortcuts {
    connection: Arc<RustConnection>,
    window: Window,
    /// Dropping it ends the thread.
    wanted: Option<Sender<Shortcuts>>,
    shared: Arc<Shared>,
}

impl X11Shortcuts {
    pub fn connect(wake: Wake) -> Result<Self, ShellError> {
        let failed = |error: &dyn std::fmt::Display| ShellError::System(error.to_string());
        let (connection, screen) = x11rb::connect(None).map_err(|error| failed(&error))?;
        let root = connection.setup().roots[screen].root;
        let window = connection.generate_id().map_err(|error| failed(&error))?;
        // An invisible window, only to receive messages from this program.
        connection
            .create_window(
                0,
                window,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new(),
            )
            .map_err(|error| failed(&error))?
            .check()
            .map_err(|error| failed(&error))?;
        let connection = Arc::new(connection);
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wake,
        });
        let (wanted, changes) = mpsc::channel();
        let keyboard = Keyboard {
            connection: Arc::clone(&connection),
            root,
            shared: Arc::clone(&shared),
            shortcuts: Shortcuts::default(),
            taken: Vec::new(),
            released: None,
        };
        thread::Builder::new()
            .name("shortcuts".to_owned())
            .spawn(move || {
                if let Err(error) = keyboard.run(&changes) {
                    tracing::warn!(%error, "shortcuts stopped working");
                }
            })
            .map_err(|error| failed(&error))?;
        Ok(Self {
            connection,
            window,
            wanted: Some(wanted),
            shared,
        })
    }

    /// Lets the thread look at the channel. It waits for the X server and for nothing else.
    fn ring(&self) {
        let message = ClientMessageEvent::new(32, self.window, 1_u32, [0_u32; 5]);
        let sent = self
            .connection
            .send_event(false, self.window, EventMask::NO_EVENT, message)
            .map(drop)
            .and_then(|()| self.connection.flush());
        if let Err(error) = sent {
            tracing::debug!(%error, "the X server is gone");
        }
    }
}

impl ShortcutListener for X11Shortcuts {
    fn set(&mut self, shortcuts: &Shortcuts) {
        if let Some(wanted) = &self.wanted
            && wanted.send(shortcuts.clone()).is_ok()
        {
            self.ring();
        }
    }

    fn poll(&mut self) -> Vec<ShortcutAction> {
        std::mem::take(&mut self.shared.lock().pressed)
    }

    fn problems(&self) -> Vec<(ShortcutAction, String)> {
        self.shared.lock().problems.clone()
    }
}

impl Drop for X11Shortcuts {
    fn drop(&mut self) {
        self.wanted = None;
        self.ring();
    }
}

/// A key with the modifiers that belong to it, as the X server counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Combination {
    code: u8,
    held: u16,
}

/// The side of the thread, which owns the shortcuts that were taken.
struct Keyboard {
    connection: Arc<RustConnection>,
    root: Window,
    shared: Arc<Shared>,
    shortcuts: Shortcuts,
    taken: Vec<(Combination, ShortcutAction)>,
    /// The key that was released last, and when.
    released: Option<(u8, u32)>,
}

impl Keyboard {
    fn run(mut self, changes: &Receiver<Shortcuts>) -> Result<(), ReplyError> {
        loop {
            match self.connection.wait_for_event()? {
                Event::ClientMessage(_) => loop {
                    match changes.try_recv() {
                        Ok(shortcuts) => {
                            self.shortcuts = shortcuts;
                            self.take_all()?;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        // The connection gives the shortcuts back when it closes.
                        Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                    }
                },
                // Another keyboard layout has its letters on other keys.
                Event::MappingNotify(_) => self.take_all()?,
                Event::KeyRelease(event) => self.released = Some((event.detail, event.time)),
                Event::KeyPress(event) => {
                    // A key that is held down is released and pressed again at the same time.
                    if self.released == Some((event.detail, event.time)) {
                        continue;
                    }
                    let locks = LOCKS.iter().fold(0, |all, lock| all | u16::from(*lock));
                    let pressed = Combination {
                        code: event.detail,
                        held: u16::from(event.state) & HELD & !locks,
                    };
                    let known = self.taken.iter().find(|(taken, _)| *taken == pressed);
                    if let Some((_, action)) = known {
                        self.shared.lock().pressed.push(*action);
                        (self.shared.wake)();
                    }
                }
                _ => {}
            }
        }
    }

    /// Gives back every shortcut and takes the wanted ones.
    fn take_all(&mut self) -> Result<(), ReplyError> {
        for (old, _) in std::mem::take(&mut self.taken) {
            self.give_back(old)?;
        }
        let mut problems = Vec::new();
        if !self.shortcuts.is_empty() {
            let codes = Codes::read(&self.connection)?;
            for (action, shortcut) in self.shortcuts.iter() {
                let Some(code) = codes.find(shortcut.key()) else {
                    let reason = format!("This keyboard has no key {}.", shortcut.key());
                    problems.push((action, reason));
                    continue;
                };
                let wanted = Combination {
                    code,
                    held: held(shortcut),
                };
                if self.take(wanted)? {
                    self.taken.push((wanted, action));
                } else {
                    let reason =
                        format!("Your desktop or another program already uses {shortcut}.");
                    problems.push((action, reason));
                }
            }
        }
        self.connection.flush()?;
        let changed = {
            let mut state = self.shared.lock();
            let changed = state.problems != problems;
            state.problems = problems;
            changed
        };
        if changed {
            (self.shared.wake)();
        }
        Ok(())
    }

    /// Returns whether nobody else has it.
    fn take(&self, wanted: Combination) -> Result<bool, ReplyError> {
        for locks in every_lock() {
            let answer = self
                .connection
                .grab_key(
                    false,
                    self.root,
                    ModMask::from(wanted.held | locks),
                    wanted.code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?
                .check();
            match answer {
                Ok(()) => {}
                Err(ReplyError::X11Error(error)) if error.error_kind == ErrorKind::Access => {
                    self.give_back(wanted)?;
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }

    fn give_back(&self, old: Combination) -> Result<(), ReplyError> {
        for locks in every_lock() {
            let modifiers = ModMask::from(old.held | locks);
            self.connection
                .ungrab_key(old.code, self.root, modifiers)?
                .check()?;
        }
        Ok(())
    }
}

/// Every state of Caps Lock and Num Lock.
fn every_lock() -> [u16; 4] {
    let [caps, num] = LOCKS.map(u16::from);
    [0, caps, num, caps | num]
}

fn held(shortcut: Shortcut) -> u16 {
    let held = shortcut.modifiers();
    [
        (held.control, ModMask::CONTROL),
        (held.alt, ModMask::M1),
        (held.shift, ModMask::SHIFT),
        (held.system, ModMask::M4),
    ]
    .into_iter()
    .filter(|(is_held, _)| *is_held)
    .fold(0, |all, (_, modifier)| all | u16::from(modifier))
}

/// Which key has which characters in the current layout.
struct Codes {
    first: u8,
    per_key: usize,
    symbols: Vec<u32>,
}

impl Codes {
    fn read(connection: &RustConnection) -> Result<Self, ReplyError> {
        let (first, last) = (
            connection.setup().min_keycode,
            connection.setup().max_keycode,
        );
        let mapping = connection
            .get_keyboard_mapping(first, last.saturating_sub(first).saturating_add(1))?
            .reply()?;
        Ok(Self {
            first,
            per_key: usize::from(mapping.keysyms_per_keycode).max(1),
            symbols: mapping.keysyms,
        })
    }

    fn find(&self, key: Key) -> Option<u8> {
        // Letters are listed in lower case. Their codes are the same as in ASCII.
        let symbol = match key {
            Key::Character(character) => u32::from(character.to_ascii_lowercase()),
            Key::Function(number) => F1 + u32::from(number) - 1,
        };
        // Some layouts have digits only with Shift, so the first column is not enough. It comes
        // first because a key that has the character without Shift is the better one.
        (0..self.per_key).find_map(|column| {
            let mut keys = self.symbols.chunks(self.per_key);
            let index = keys.position(|symbols| symbols.get(column) == Some(&symbol))?;
            u8::try_from(index).ok()?.checked_add(self.first)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_found_in_layouts_that_have_them_elsewhere() {
        // Three keys with two characters each: "a", a French "1" and F1.
        let codes = Codes {
            first: 8,
            per_key: 2,
            symbols: vec![0x61, 0x41, 0x26, 0x31, F1, F1],
        };
        assert_eq!(codes.find(Key::Character('A')), Some(8));
        assert_eq!(codes.find(Key::Character('1')), Some(9));
        assert_eq!(codes.find(Key::Function(1)), Some(10));
        assert_eq!(codes.find(Key::Function(2)), None);
    }

    #[test]
    fn modifiers_are_the_ones_of_the_x_server() {
        let shortcut: Shortcut = "Ctrl+Alt+Shift+S".parse().expect("valid");
        assert_eq!(held(shortcut), 0b1101);
        let shortcut: Shortcut = "Super+Alt+S".parse().expect("valid");
        assert_eq!(held(shortcut), 0b100_1000);
    }
}
