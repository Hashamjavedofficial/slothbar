//! Keyboard shortcuts, registered with Windows for the controller window.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use slothbar_core::shortcut::{Key, Shortcut, ShortcutAction, Shortcuts};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_F1,
};

use super::thread::{Command, ShellThread, with_state};
use crate::ShellError;
use crate::shortcut::ShortcutListener;
use crate::tray::Wake;

/// What the application side and the shell thread share.
pub(super) struct ShortcutShared {
    state: Mutex<Reported>,
    wake: Wake,
}

#[derive(Default)]
struct Reported {
    pressed: Vec<ShortcutAction>,
    problems: Vec<(ShortcutAction, String)>,
}

impl ShortcutShared {
    fn lock(&self) -> MutexGuard<'_, Reported> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct WindowsShortcuts {
    thread: Arc<ShellThread>,
    shared: Arc<ShortcutShared>,
}

pub(super) fn listen(wake: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    Ok(Box::new(WindowsShortcuts {
        thread: ShellThread::shared()?,
        shared: Arc::new(ShortcutShared {
            state: Mutex::default(),
            wake,
        }),
    }))
}

impl ShortcutListener for WindowsShortcuts {
    fn set(&mut self, shortcuts: &Shortcuts) {
        let shared = Arc::clone(&self.shared);
        self.thread
            .send(Command::SetShortcuts(shortcuts.clone(), shared));
    }

    fn poll(&mut self) -> Vec<ShortcutAction> {
        std::mem::take(&mut self.shared.lock().pressed)
    }

    fn problems(&self) -> Vec<(ShortcutAction, String)> {
        self.shared.lock().problems.clone()
    }
}

impl Drop for WindowsShortcuts {
    fn drop(&mut self) {
        self.thread.send(Command::RemoveShortcuts);
    }
}

/// The registered shortcuts, owned by the shell thread.
pub(super) struct ShortcutHost {
    window: HWND,
    shared: Arc<ShortcutShared>,
    /// The number that Windows reports, and what it stands for.
    registered: Vec<(i32, ShortcutAction)>,
}

impl ShortcutHost {
    pub(super) fn new(window: HWND, shortcuts: &Shortcuts, shared: Arc<ShortcutShared>) -> Self {
        let mut host = Self {
            window,
            shared,
            registered: Vec::new(),
        };
        let mut problems = Vec::new();
        for (id, (action, shortcut)) in (1..).zip(shortcuts.iter()) {
            match register(window, id, shortcut) {
                Ok(()) => host.registered.push((id, action)),
                Err(error) => {
                    tracing::info!(%shortcut, %error, "a shortcut was not registered");
                    problems.push((action, reason(shortcut, &error)));
                }
            }
        }
        let changed = {
            let mut state = host.shared.lock();
            let changed = state.problems != problems;
            state.problems = problems;
            changed
        };
        if changed {
            (host.shared.wake)();
        }
        host
    }
}

impl Drop for ShortcutHost {
    fn drop(&mut self) {
        for (id, _) in &self.registered {
            // SAFETY: this thread registered it for this window.
            if let Err(error) = unsafe { UnregisterHotKey(Some(self.window), *id) } {
                tracing::debug!(%error, "a shortcut was not given back");
            }
        }
    }
}

fn register(window: HWND, id: i32, shortcut: Shortcut) -> windows::core::Result<()> {
    let held = shortcut.modifiers();
    let mut modifiers = MOD_NOREPEAT;
    for (is_held, modifier) in [
        (held.control, MOD_CONTROL),
        (held.alt, MOD_ALT),
        (held.shift, MOD_SHIFT),
        (held.system, MOD_WIN),
    ] {
        if is_held {
            modifiers |= modifier;
        }
    }
    // SAFETY: the window belongs to this thread, which receives the message.
    unsafe {
        RegisterHotKey(
            Some(window),
            id,
            HOT_KEY_MODIFIERS(modifiers.0),
            code(shortcut.key()),
        )
    }
}

/// The virtual key. Those of letters and digits are the same as their characters.
fn code(key: Key) -> u32 {
    match key {
        Key::Character(character) => u32::from(character),
        Key::Function(number) => u32::from(VK_F1.0) + u32::from(number) - 1,
    }
}

fn reason(shortcut: Shortcut, error: &windows::core::Error) -> String {
    if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
        format!("Windows or another program already uses {shortcut}.")
    } else {
        format!("Windows does not accept {shortcut}: {}", error.message())
    }
}

/// Carries out a shortcut or passes it on. `id` is the number it was registered with.
pub(super) fn pressed(id: usize) {
    with_state(|state| {
        let Some(shortcuts) = &state.shortcuts else {
            return;
        };
        let known = shortcuts.registered.iter();
        let Some((_, action)) = known
            .copied()
            .find(|(known, _)| usize::try_from(*known) == Ok(id))
        else {
            return;
        };
        let handled = state.strip.as_mut().is_some_and(|strip| match action {
            ShortcutAction::FocusStrip => strip.focus_by_shortcut(),
            ShortcutAction::OpenMetric(metric) => strip.open_by_shortcut(metric),
            ShortcutAction::OpenWindow => false,
        });
        if !handled {
            shortcuts.shared.lock().pressed.push(action);
            (shortcuts.shared.wake)();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn problems(listener: &mut dyn ShortcutListener, shortcuts: &Shortcuts) -> usize {
        listener.set(shortcuts);
        // The answer comes from another thread.
        let start = Instant::now();
        let expected = usize::from(!shortcuts.is_empty());
        while listener.problems().len() != expected && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        listener.problems().len()
    }

    #[test]
    fn a_shortcut_that_is_taken_is_reported_until_it_changes() {
        let taken: Shortcut = "Ctrl+Alt+Shift+F23".parse().expect("valid");
        // SAFETY: registers for this thread, without a window.
        unsafe {
            RegisterHotKey(
                None,
                1,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT,
                code(taken.key()),
            )
        }
        .expect("nobody else uses it");
        let mut listener = listen(Arc::new(|| {})).expect("a listener");
        let mut shortcuts = Shortcuts::default();
        shortcuts.set(ShortcutAction::OpenWindow, Some(taken));
        assert_eq!(problems(&mut *listener, &shortcuts), 1);
        let (action, reason) = listener.problems().remove(0);
        assert_eq!(action, ShortcutAction::OpenWindow);
        assert!(reason.contains("Ctrl+Alt+Shift+F23"), "{reason}");
        assert_eq!(problems(&mut *listener, &Shortcuts::default()), 0);
    }
}
