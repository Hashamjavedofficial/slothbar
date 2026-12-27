//! Names and icons of running applications.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use slothbar_core::apps::{AppCatalog, AppDetails};
use slothbar_core::sample::ProcessKey;

/// Processes to remember. More than anyone scrolls through at once.
const CAPACITY: usize = 512;
/// Lookups that may wait. A view asks again while it draws, so refusing one loses nothing.
const QUEUE: usize = 64;

/// Looks applications up on a thread of its own, which sleeps while nothing is asked.
///
/// The names of executable files are used to find names and icons and are not kept with a process.
pub struct SystemAppCatalog {
    known: Arc<Mutex<Known>>,
    requests: SyncSender<ProcessKey>,
}

/// Finds the details of one process.
trait Lookup: Send + 'static {
    fn find(&mut self, process: ProcessKey) -> Arc<AppDetails>;
}

#[derive(Default)]
struct Known {
    /// `None` while a lookup is on its way.
    details: HashMap<ProcessKey, Option<Arc<AppDetails>>>,
    order: VecDeque<ProcessKey>,
}

impl SystemAppCatalog {
    /// Starts the catalog. `on_loaded` runs after each finished lookup, typically to repaint.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot create a thread.
    pub fn start(on_loaded: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        Self::with_lookup(source::applications(), on_loaded)
    }

    fn with_lookup(
        lookup: impl Lookup,
        on_loaded: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let known = Arc::<Mutex<Known>>::default();
        let (requests, queue) = sync_channel(QUEUE);
        let results = Arc::clone(&known);
        thread::Builder::new()
            .name("app-catalog".to_owned())
            // Ends when the catalog is dropped, because that closes the queue.
            .spawn(move || run(&queue, lookup, &results, on_loaded))?;
        Ok(Self { known, requests })
    }
}

impl AppCatalog for SystemAppCatalog {
    fn details(&self, process: ProcessKey) -> Option<Arc<AppDetails>> {
        let mut known = lock(&self.known);
        if let Some(details) = known.details.get(&process) {
            return details.clone();
        }
        if self.requests.try_send(process).is_ok() {
            known.details.insert(process, None);
            known.order.push_back(process);
            if known.order.len() > CAPACITY
                && let Some(oldest) = known.order.pop_front()
            {
                known.details.remove(&oldest);
            }
        }
        None
    }
}

fn lock(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(
    queue: &Receiver<ProcessKey>,
    mut lookup: impl Lookup,
    known: &Mutex<Known>,
    on_loaded: impl Fn(),
) {
    while let Ok(process) = queue.recv() {
        let details = lookup.find(process);
        // Forgotten in the meantime if it was the oldest.
        if let Some(slot) = lock(known).details.get_mut(&process) {
            *slot = Some(details);
        }
        on_loaded();
    }
}

#[cfg(windows)]
mod source {
    use std::collections::HashMap;
    use std::io;
    use std::sync::{Arc, Weak};

    use slothbar_core::apps::{AppDetails, AppIcon};
    use slothbar_core::sample::ProcessKey;
    use slothbar_core::{Reading, Unavailable, UnavailableKind};
    use slothbar_native::apps::{Executable, Process};

    /// Twice the size at which rows show icons, for sharp icons on scaled displays.
    const ICON_SIZE: u32 = 32;

    /// Shares the details of programs that run in several processes.
    #[derive(Default)]
    pub(super) struct Applications {
        programs: HashMap<Executable, Weak<AppDetails>>,
    }

    pub(super) fn applications() -> Applications {
        Applications::default()
    }

    impl super::Lookup for Applications {
        fn find(&mut self, process: ProcessKey) -> Arc<AppDetails> {
            let executable = Process::open(process.pid, process.started_at)
                .and_then(|process| process.executable());
            let executable = match executable {
                Ok(executable) => executable,
                Err(error) => return Arc::new(unknown(&error)),
            };
            if let Some(details) = self.programs.get(&executable).and_then(Weak::upgrade) {
                return details;
            }
            let details = Arc::new(describe(&executable));
            self.programs
                .retain(|_, details| details.strong_count() > 0);
            self.programs.insert(executable, Arc::downgrade(&details));
            details
        }
    }

    fn unknown(error: &io::Error) -> AppDetails {
        let reason = if error.kind() == io::ErrorKind::PermissionDenied {
            Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("Windows protects this process")
        } else {
            Unavailable::new(UnavailableKind::Disconnected).with_detail("The process has ended")
        };
        AppDetails {
            display_name: reason.clone().into(),
            icon: reason.into(),
        }
    }

    fn describe(executable: &Executable) -> AppDetails {
        AppDetails {
            display_name: Reading::from_option(executable.description().map(Arc::from)),
            icon: Reading::from_option(executable.icon(ICON_SIZE).map(|icon| {
                Arc::new(AppIcon {
                    width: icon.size,
                    height: icon.size,
                    rgba: icon.rgba,
                })
            })),
        }
    }
}

#[cfg(not(windows))]
mod source {
    use std::sync::Arc;

    use slothbar_core::Reading;
    use slothbar_core::apps::AppDetails;
    use slothbar_core::sample::ProcessKey;

    /// Linux and macOS have no lookup yet. Views fall back to the process name.
    pub(super) struct Applications;

    pub(super) const fn applications() -> Applications {
        Applications
    }

    impl super::Lookup for Applications {
        fn find(&mut self, _: ProcessKey) -> Arc<AppDetails> {
            Arc::new(AppDetails {
                display_name: Reading::unsupported(),
                icon: Reading::unsupported(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::time::Duration;

    use slothbar_core::Reading;

    use super::*;

    struct Names(Sender<ProcessKey>);
    impl Lookup for Names {
        fn find(&mut self, process: ProcessKey) -> Arc<AppDetails> {
            self.0.send(process).expect("the test listens");
            Arc::new(AppDetails {
                display_name: Reading::Available(Arc::from(format!("App {}", process.pid))),
                icon: Reading::unsupported(),
            })
        }
    }

    fn key(pid: u32) -> ProcessKey {
        ProcessKey { pid, started_at: 1 }
    }

    #[test]
    fn looks_each_process_up_once_and_never_waits() {
        let (asked, lookups) = channel();
        let (done, loaded) = channel();
        let catalog = SystemAppCatalog::with_lookup(Names(asked), move || {
            let _ = done.send(());
        })
        .expect("starts");
        assert_eq!(catalog.details(key(7)), None);
        loaded
            .recv_timeout(Duration::from_secs(5))
            .expect("finishes the lookup");
        for _ in 0..3 {
            let details = catalog.details(key(7)).expect("is known now");
            assert_eq!(
                details.display_name.value().map(|name| &**name),
                Some("App 7")
            );
        }
        assert_eq!(lookups.try_iter().count(), 1);

        // The thread ends with the catalog, which drops the lookup and its sender.
        drop(catalog);
        assert!(lookups.recv_timeout(Duration::from_secs(5)).is_err());
    }

    #[test]
    fn memory_stays_bounded() {
        let (asked, _lookups) = channel();
        let (done, loaded) = channel();
        let catalog = SystemAppCatalog::with_lookup(Names(asked), move || {
            let _ = done.send(());
        })
        .expect("starts");
        for pid in 0..CAPACITY as u32 + 50 {
            catalog.details(key(pid));
            loaded
                .recv_timeout(Duration::from_secs(5))
                .expect("finishes the lookup");
        }
        let known = lock(&catalog.known);
        assert_eq!(known.details.len(), CAPACITY);
        assert_eq!(known.order.len(), CAPACITY);
        assert!(!known.details.contains_key(&key(0)));
    }
}
