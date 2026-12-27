//! A pipe from a helper with administrator rights to a program without them.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, ReadFile,
    SECURITY_ANONYMOUS,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};
use windows::core::PCWSTR;

use super::elevation::ElevatedProcess;
use super::{OwnedHandle, error, wide};

/// The reading end. Reads fail if nothing arrives in time.
pub struct Receiver {
    pipe: OwnedHandle,
    /// Signalled when an operation completes.
    done: OwnedHandle,
    timeout: Duration,
}

impl Receiver {
    /// Creates a pipe for one writer on this computer.
    ///
    /// Windows lets only this user and administrators write to it.
    ///
    /// # Errors
    ///
    /// Returns an error if a pipe with this name exists, so nobody can offer one in advance.
    pub fn create(path: &str, timeout: Duration) -> io::Result<Self> {
        let path = wide(path);
        // SAFETY: the name ends with a zero, and there are no other pointers.
        let pipe = unsafe {
            CreateNamedPipeW(
                PCWSTR(path.as_ptr()),
                PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                64 * 1024,
                0,
                None,
            )
        };
        if pipe.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        let pipe = OwnedHandle(pipe);
        // SAFETY: has no pointers. The event is reset by hand, as overlapped operations need.
        let done = OwnedHandle(unsafe { CreateEventW(None, true, false, None) }.map_err(error)?);
        Ok(Self {
            pipe,
            done,
            timeout,
        })
    }

    /// Waits until `writer` has connected.
    ///
    /// # Errors
    ///
    /// Returns an error if it ended, took too long, or if another process connected.
    pub fn accept(&mut self, writer: &ElevatedProcess) -> io::Result<()> {
        self.complete(Some(writer), |pipe, state| {
            // SAFETY: `complete` keeps the state alive until the operation has ended.
            match unsafe { ConnectNamedPipe(pipe, Some(state)) } {
                Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(true),
                Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => Ok(false),
                Err(error) => Err(error),
                Ok(()) => Ok(false),
            }
        })?;
        let mut client = 0;
        // SAFETY: the pipe is open, and the result points to a live variable.
        unsafe { GetNamedPipeClientProcessId(self.pipe.0, &mut client) }.map_err(error)?;
        if client == writer.id() {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }

    /// Starts an operation and waits for its end. The operation returns whether it ended already.
    fn complete(
        &mut self,
        writer: Option<&ElevatedProcess>,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<bool>,
    ) -> io::Result<usize> {
        let mut state = OVERLAPPED {
            hEvent: self.done.0,
            ..Default::default()
        };
        let state = &raw mut state;
        if start(self.pipe.0, state).map_err(error)? {
            return Ok(0);
        }
        let mut handles = vec![self.done.0];
        handles.extend(writer.map(ElevatedProcess::handle));
        let timeout = u32::try_from(self.timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: every handle is open.
        let ended = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if ended != WAIT_OBJECT_0 {
            // SAFETY: the state belongs to an operation on this pipe. If it has just ended, there
            // is nothing to cancel.
            let _ = unsafe { CancelIoEx(self.pipe.0, Some(state)) };
        }
        let mut length = 0;
        // SAFETY: waits until Windows no longer uses the state and the buffer.
        let result = unsafe { GetOverlappedResult(self.pipe.0, state, &mut length, true) };
        if ended != WAIT_OBJECT_0 && result.is_err() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        result.map_err(error)?;
        Ok(length as usize)
    }
}

impl Read for Receiver {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let result = self.complete(None, |pipe, state| {
            // SAFETY: `complete` returns only after the operation has ended, so the buffer and the
            // state stay valid while Windows uses them.
            match unsafe { ReadFile(pipe, Some(buffer), None, Some(state)) } {
                Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => Ok(false),
                Err(error) => Err(error),
                Ok(()) => Ok(false),
            }
        });
        match result {
            // The writer has closed its end.
            Err(error) if error.raw_os_error() == Some(ERROR_BROKEN_PIPE.0.cast_signed()) => Ok(0),
            result => result,
        }
    }
}

/// Opens the writing end. The reader learns nothing about this process's rights and cannot borrow
/// them, which matters because the writer has more of them.
///
/// # Errors
///
/// Returns an error if there is no such pipe.
pub fn connect(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS.0)
        .open(path)
}
