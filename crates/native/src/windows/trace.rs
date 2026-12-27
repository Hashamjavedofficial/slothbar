//! Network events of the Windows kernel. Needs administrator rights.
//!
//! Only the traffic helper uses this. See
//! <https://learn.microsoft.com/windows/win32/etw/about-event-tracing>.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_SUCCESS, ERROR_WMI_INSTANCE_NOT_FOUND, GetLastError, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL, EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
    ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::{GUID, PCWSTR, PWSTR, w};

use super::{OwnedHandle, error, wide};

/// Microsoft asks for a name that tells who owns the session, without random parts.
const SESSION: &str = "SlothBar network use per application";
/// `Microsoft-Windows-Kernel-Network`.
const PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
/// Its keywords for IPv4 and IPv6.
const KEYWORDS: u64 = 0x10 | 0x20;
/// Clock with a high resolution, as Microsoft recommends.
const PERFORMANCE_COUNTER: u32 = 1;

type Handler = Box<dyn Fn(u16, &[u8]) + Send + Sync>;

/// A running trace. Dropping it stops the session, which would otherwise outlive the program.
pub struct NetworkTrace {
    session: Session,
    consumer: PROCESSTRACE_HANDLE,
    reader: Option<JoinHandle<()>>,
    /// Shows other copies of the helper that this session is in use.
    _only: OwnedHandle,
}

impl NetworkTrace {
    /// Starts the trace. `handler` gets the number and the data of each event on another thread.
    ///
    /// # Errors
    ///
    /// Returns an error without administrator rights, or if another copy is tracing.
    pub fn start(handler: impl Fn(u16, &[u8]) + Send + Sync + 'static) -> io::Result<Self> {
        let only = claim(Duration::from_secs(3))?;
        // A helper that was ended by force leaves its session behind.
        match control(None, EVENT_TRACE_CONTROL_STOP) {
            Err(error)
                if error.raw_os_error() != Some(ERROR_WMI_INSTANCE_NOT_FOUND.0.cast_signed()) =>
            {
                return Err(error);
            }
            _ => {}
        }
        let session = Session::start()?;

        let handler: Box<Handler> = Box::new(Box::new(handler));
        let mut name = wide(SESSION);
        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name.as_mut_ptr()),
            Context: (&raw const *handler).cast_mut().cast::<c_void>(),
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        // SAFETY: the structure and the name outlive the call. The handler outlives the consumer,
        // because the reader thread owns it until `ProcessTrace` has returned.
        let consumer = unsafe { OpenTraceW(&mut logfile) };
        if consumer.Value == u64::MAX {
            return Err(io::Error::last_os_error());
        }
        let reader = thread::Builder::new()
            .name("network events".to_owned())
            .spawn(move || {
                // SAFETY: the handle is open. Blocks until the session stops.
                let _ = unsafe { ProcessTrace(&[consumer], None, None) };
                drop(handler);
            });
        let reader = match reader {
            Ok(reader) => reader,
            Err(error) => {
                // SAFETY: the handle is open and not used afterwards.
                let _ = unsafe { CloseTrace(consumer) };
                return Err(error);
            }
        };
        let trace = Self {
            session,
            consumer,
            reader: Some(reader),
            _only: only,
        };
        // SAFETY: the session runs and the identifier is a constant.
        check(unsafe {
            EnableTraceEx2(
                trace.session.0,
                &PROVIDER,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION as u8,
                KEYWORDS,
                0,
                0,
                None,
            )
        })?;
        Ok(trace)
    }

    /// Events and buffers of events that Windows dropped since the start.
    ///
    /// # Errors
    ///
    /// Returns an error if the session has ended, for example because someone stopped it.
    pub fn lost_events(&self) -> io::Result<u64> {
        if self.reader.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(io::Error::from_raw_os_error(
                ERROR_WMI_INSTANCE_NOT_FOUND.0.cast_signed(),
            ));
        }
        let state = control(Some(self.session.0), EVENT_TRACE_CONTROL_QUERY)?;
        Ok(u64::from(state.EventsLost) + u64::from(state.RealTimeBuffersLost))
    }
}

impl Drop for NetworkTrace {
    fn drop(&mut self) {
        self.session.stop();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // SAFETY: the handle is open, and nothing reads from it any more.
        let _ = unsafe { CloseTrace(self.consumer) };
    }
}

/// A session in the kernel, stopped when dropped.
struct Session(CONTROLTRACE_HANDLE);

impl Session {
    fn start() -> io::Result<Self> {
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut properties = Properties::new();
        properties.start.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        // Kilobytes per buffer. At most 8 MB, which is used only while events pile up.
        properties.start.BufferSize = 128;
        properties.start.MaximumBuffers = 64;
        // Seconds until a buffer that is not full is delivered.
        properties.start.FlushTimer = 1;
        let name = wide(SESSION);
        // SAFETY: the structure has room for the name at the offset it states.
        check(unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), properties.as_mut_ptr()) })?;
        Ok(Self(handle))
    }

    fn stop(&self) {
        let _ = control(Some(self.0), EVENT_TRACE_CONTROL_STOP);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Has no effect if it was stopped before.
        self.stop();
    }
}

/// The structure that Windows fills, followed by room for the names of the session and its file.
#[repr(C)]
struct Properties {
    start: EVENT_TRACE_PROPERTIES,
    session_name: [u16; 1024],
    file_name: [u16; 1024],
}

impl Properties {
    fn new() -> Box<Self> {
        let mut properties = Box::new(Self {
            start: EVENT_TRACE_PROPERTIES::default(),
            session_name: [0; 1024],
            file_name: [0; 1024],
        });
        let start = &mut properties.start;
        start.Wnode.BufferSize = size_of::<Self>() as u32;
        start.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        start.Wnode.ClientContext = PERFORMANCE_COUNTER;
        start.LoggerNameOffset = std::mem::offset_of!(Self, session_name) as u32;
        // No file, except where Windows wants to report one.
        start.LogFileNameOffset = 0;
        properties
    }

    /// A pointer that may be used for the names too, unlike one to the first field.
    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        (&raw mut *self).cast()
    }
}

/// Asks about the session or stops it, by name if there is no handle.
fn control(
    session: Option<CONTROLTRACE_HANDLE>,
    action: EVENT_TRACE_CONTROL,
) -> io::Result<EVENT_TRACE_PROPERTIES> {
    let mut properties = Properties::new();
    properties.start.LogFileNameOffset = std::mem::offset_of!(Properties, file_name) as u32;
    let name = wide(SESSION);
    let name = if session.is_some() {
        PCWSTR::null()
    } else {
        PCWSTR(name.as_ptr())
    };
    // SAFETY: the structure has room for both names, and the session's name ends with a zero.
    check(unsafe {
        ControlTraceW(
            session.unwrap_or_default(),
            name,
            properties.as_mut_ptr(),
            action,
        )
    })?;
    Ok(properties.start)
}

/// Fails if another copy of the helper keeps running, because it uses the same session. One that
/// has just lost its SlothBar needs up to two seconds to notice.
fn claim(patience: Duration) -> io::Result<OwnedHandle> {
    let deadline = Instant::now() + patience;
    loop {
        match try_claim() {
            Err(error)
                if error.raw_os_error() == Some(ERROR_ALREADY_EXISTS.0.cast_signed())
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

fn try_claim() -> io::Result<OwnedHandle> {
    // SAFETY: the name is a constant.
    let (mutex, before) = unsafe {
        let mutex = CreateMutexW(None, false, w!("Global\\SlothBar.TrafficHelper"));
        (mutex, GetLastError())
    };
    let mutex = OwnedHandle(mutex.map_err(error)?);
    if before == ERROR_ALREADY_EXISTS {
        return Err(io::Error::from_raw_os_error(
            ERROR_ALREADY_EXISTS.0.cast_signed(),
        ));
    }
    Ok(mutex)
}

fn check(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.0.cast_signed()))
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: Windows passes a valid record. The context is the handler of `NetworkTrace::start`,
    // which lives until `ProcessTrace` has returned.
    let (record, handler) = unsafe {
        let Some(record) = record.as_ref() else {
            return;
        };
        let Some(handler) = record.UserContext.cast::<Handler>().as_ref() else {
            return;
        };
        (record, handler)
    };
    if record.EventHeader.ProviderId != PROVIDER || record.UserData.is_null() {
        return;
    }
    // SAFETY: Windows states the length of the data, which stays valid during this call.
    let data = unsafe {
        std::slice::from_raw_parts(
            record.UserData.cast::<u8>(),
            usize::from(record.UserDataLength),
        )
    };
    // A panic must not unwind into Windows.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        handler(record.EventHeader.EventDescriptor.Id, data);
    }));
}

#[cfg(test)]
mod tests {
    use std::net::UdpSocket;
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_new_helper_waits_for_the_last_one_to_end() {
        let first = claim(Duration::ZERO).expect("nothing else runs");
        let error = claim(Duration::from_millis(100)).err().expect("is in use");
        assert_eq!(
            error.raw_os_error(),
            Some(ERROR_ALREADY_EXISTS.0.cast_signed())
        );
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                drop(first);
            });
            claim(Duration::from_secs(10)).expect("the first one has ended");
        });
    }

    /// Sends a packet to an address that is reserved for documentation, so nobody receives it.
    #[test]
    #[ignore = "needs administrator rights and a network"]
    fn a_packet_is_reported_with_its_owner_and_size() {
        const SIZE: u32 = 777;
        let (sender, events) = mpsc::sync_channel(1000);
        let trace = NetworkTrace::start(move |event, data| {
            let _ = sender.try_send((event, data.to_vec()));
        })
        .expect("starts");
        assert!(
            NetworkTrace::start(|_, _| {}).is_err(),
            "only one copy can measure"
        );
        let socket = UdpSocket::bind("0.0.0.0:0").expect("binds");
        let start = Instant::now();
        let found = loop {
            assert!(start.elapsed() < Duration::from_secs(15), "no event");
            socket
                .send_to(&[0; SIZE as usize], "192.0.2.1:9")
                .expect("sends");
            let mut wanted = std::process::id().to_le_bytes().to_vec();
            wanted.extend(SIZE.to_le_bytes());
            wanted.extend([192, 0, 2, 1]);
            if let Some(found) = events
                .recv_timeout(Duration::from_millis(500))
                .ok()
                .into_iter()
                .chain(events.try_iter())
                .find(|(_, data)| data.starts_with(&wanted))
            {
                break found;
            }
        };
        assert_eq!(found.0, 42, "a UDP packet over IPv4 was sent");
        assert_eq!(trace.lost_events().expect("runs"), 0);
        drop(trace);
        drop(NetworkTrace::start(|_, _| {}).expect("starts again after it was stopped"));
    }
}
