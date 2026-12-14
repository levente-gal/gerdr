//! Local sockets on Windows: named pipes.
//!
//! A socket path names the pipe `\\.\pipe\gerdr<path>`, and binding also
//! makes an empty file at the path, so code that looks for the socket file,
//! or removes it before binding, works as on Linux. Pipes are opened
//! overlapped: one clone can read while another writes, and reads and writes
//! can time out. Only the user who made a pipe can open it.

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING,
    ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, FALSE, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree, TRUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    PeekNamedPipe, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};

/// Each way of a pipe buffers this much before a write waits for the reader.
const BUFFER: u32 = 64 * 1024;
/// No timeout set.
const NO_TIMEOUT: u64 = u64::MAX;

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

/// The pipe a socket path stands for: the path as written after the pipe
/// prefix, as herdr names its pipes (`interprocess`'s namespaced names), so
/// gerdr reaches a herdr server by its socket path. Pipe names ignore case.
fn pipe_name(path: &Path) -> Vec<u16> {
    wide(&format!(r"\\.\pipe\{}", path.to_string_lossy()))
}

fn is(err: &io::Error, code: u32) -> bool {
    err.raw_os_error() == Some(code as i32)
}

/// A handle Windows gave, or the error it set.
fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a valid handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Runs one overlapped call on `pipe`, `start`, and waits up to `wait_ms` for
/// it. One that takes longer is cancelled and ends as `WouldBlock`, as a
/// socket's timeout does on Linux.
fn overlapped(
    pipe: HANDLE,
    wait_ms: u32,
    start: impl FnOnce(*mut OVERLAPPED) -> i32,
) -> io::Result<u32> {
    // SAFETY: an unnamed manual-reset event, owned right away.
    let event = owned(unsafe { CreateEventW(null(), TRUE, FALSE, null()) })?;
    let mut call = OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    };
    if start(&mut call) == FALSE {
        let err = io::Error::last_os_error();
        if !is(&err, ERROR_IO_PENDING) {
            return Err(err);
        }
        // SAFETY: the event lives until the end of this function.
        if unsafe { WaitForSingleObject(call.hEvent, wait_ms) } == WAIT_TIMEOUT {
            // SAFETY: cancels only this call; it may have just finished.
            unsafe { CancelIoEx(pipe, &call) };
        }
    }
    let mut done = 0;
    // SAFETY: waits for the call to end, so its buffer is no longer used.
    if unsafe { GetOverlappedResult(pipe, &call, &mut done, TRUE) } == FALSE {
        let err = io::Error::last_os_error();
        if is(&err, ERROR_OPERATION_ABORTED) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        return Err(err);
    }
    Ok(done)
}

/// The current user's SID, as text.
fn own_sid() -> io::Result<String> {
    let mut token = null_mut();
    // SAFETY: the token handle is owned right away.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == FALSE {
        return Err(io::Error::last_os_error());
    }
    let token = owned(token)?;
    let mut size = 0;
    // SAFETY: a size query; it fails with the size needed.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size) };
    // u64s, so the TOKEN_USER in it is aligned.
    let mut info = vec![0u64; (size as usize).div_ceil(8).max(1)];
    // SAFETY: `info` holds `size` bytes.
    let got = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    };
    if got == FALSE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Windows filled `info` with a TOKEN_USER.
    let sid = unsafe { (*info.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = null_mut();
    // SAFETY: `text` is freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == FALSE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a NUL-ended string from Windows.
    let sid = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: Windows allocated it with LocalAlloc.
    unsafe { LocalFree(text as HLOCAL) };
    Ok(sid)
}

/// A security descriptor that lets only the current user in, as the socket
/// folder's 0700 does on Linux.
struct OwnerOnly(PSECURITY_DESCRIPTOR);

impl OwnerOnly {
    fn new() -> io::Result<Self> {
        let sddl = wide(&format!("D:P(A;;GA;;;{})", own_sid()?));
        let mut descriptor = null_mut();
        // SAFETY: the descriptor is freed on drop.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if made == FALSE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for OwnerOnly {
    fn drop(&mut self) {
        // SAFETY: Windows allocated it with LocalAlloc.
        unsafe { LocalFree(self.0 as HLOCAL) };
    }
}

/// A new server end of pipe `name`, waiting for a client. The `first` one
/// fails if the name is taken, so no other program can listen in its place.
fn instance(name: &[u16], first: bool) -> io::Result<OwnedHandle> {
    let owner = OwnerOnly::new()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: owner.0,
        bInheritHandle: FALSE,
    };
    let only = if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    // SAFETY: `name` is NUL-ended and the attributes outlive the call.
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | only,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    owned(pipe).map_err(|err| {
        if first && is(&err, ERROR_ACCESS_DENIED) {
            io::Error::new(io::ErrorKind::AddrInUse, "another program listens there")
        } else {
            err
        }
    })
}

/// A milliseconds timeout from a socket timeout: `None` waits for ever, and
/// zero is refused as std refuses it.
fn timeout_ms(timeout: Option<Duration>) -> io::Result<u64> {
    match timeout {
        None => Ok(NO_TIMEOUT),
        Some(time) if time.is_zero() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a zero timeout",
        )),
        Some(time) => Ok((time.as_millis() as u64).clamp(1, u64::from(INFINITE - 1))),
    }
}

#[derive(Debug)]
struct Pipe {
    /// Closed by a shutdown that ends writing, so the other end reads the end.
    /// Each call holds it shared while it runs.
    handle: RwLock<Option<OwnedHandle>>,
    read_ms: AtomicU64,
    write_ms: AtomicU64,
    nonblocking: AtomicBool,
    shut_read: AtomicBool,
    shut_write: AtomicBool,
}

impl Pipe {
    fn wait_ms(&self, timeout: &AtomicU64) -> u32 {
        if self.nonblocking.load(Ordering::Relaxed) {
            return 0;
        }
        match timeout.load(Ordering::Relaxed) {
            NO_TIMEOUT => INFINITE,
            ms => ms as u32,
        }
    }

    /// Runs `call` on the handle, or gives `None` once `shut` is set or the
    /// handle is closed.
    fn with<T>(&self, shut: &AtomicBool, call: impl FnOnce(HANDLE) -> T) -> Option<T> {
        let handle = self.handle.read().unwrap_or_else(|e| e.into_inner());
        let handle = handle.as_ref()?;
        if shut.load(Ordering::Relaxed) {
            return None;
        }
        Some(call(handle.as_raw_handle()))
    }
}

/// One end of a connected pipe. Its clones share the pipe, its timeouts and
/// its shutdown, as a socket's do.
#[derive(Debug)]
pub(crate) struct Stream(Arc<Pipe>);

impl Stream {
    fn of(handle: OwnedHandle) -> Self {
        Self(Arc::new(Pipe {
            handle: RwLock::new(Some(handle)),
            read_ms: AtomicU64::new(NO_TIMEOUT),
            write_ms: AtomicU64::new(NO_TIMEOUT),
            nonblocking: AtomicBool::new(false),
            shut_read: AtomicBool::new(false),
            shut_write: AtomicBool::new(false),
        }))
    }

    pub(crate) fn connect(path: &Path) -> io::Result<Self> {
        let name = pipe_name(path);
        // Every server end busy: wait for one, a few times.
        for _ in 0..20 {
            // SAFETY: `name` is NUL-ended. The server may only identify the
            // caller, not act as it.
            let pipe = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            match owned(pipe) {
                Ok(pipe) => return Ok(Self::of(pipe)),
                Err(err) if is(&err, ERROR_PIPE_BUSY) => {
                    // SAFETY: `name` is NUL-ended.
                    unsafe { WaitNamedPipeW(name.as_ptr(), 100) };
                }
                // The socket file is there but nothing listens: as Linux says.
                Err(err) if is(&err, ERROR_FILE_NOT_FOUND) && path.exists() => {
                    return Err(io::ErrorKind::ConnectionRefused.into());
                }
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "the pipe stays busy"))
    }

    pub(crate) fn pair() -> io::Result<(Self, Self)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = wide(&format!(
            r"\\.\pipe\gerdr-pair-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let server = instance(&name, true)?;
        // SAFETY: as in `connect`.
        let client = owned(unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        })?;
        let handle = server.as_raw_handle();
        // SAFETY: the call's OVERLAPPED lives through `overlapped`.
        match overlapped(handle, INFINITE, |call| unsafe {
            ConnectNamedPipe(handle, call)
        }) {
            Err(err) if !is(&err, ERROR_PIPE_CONNECTED) => return Err(err),
            _ => {}
        }
        Ok((Self::of(server), Self::of(client)))
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }

    pub(crate) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.read_ms.store(timeout_ms(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.write_ms.store(timeout_ms(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.0.nonblocking.store(nonblocking, Ordering::Relaxed);
        Ok(())
    }

    /// Ends reading or writing here, waking a clone blocked on it. Ending
    /// writing closes the pipe, so the other end reads the end as on Linux.
    /// shortcut: a pipe can't be half closed, so `Write` alone also ends
    /// reading here; no caller shuts only writing yet.
    pub(crate) fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        let pipe = &self.0;
        if matches!(how, Shutdown::Read | Shutdown::Both) {
            pipe.shut_read.store(true, Ordering::Relaxed);
        }
        if matches!(how, Shutdown::Write | Shutdown::Both) {
            pipe.shut_write.store(true, Ordering::Relaxed);
        }
        let cancel = || {
            let handle = pipe.handle.read().unwrap_or_else(|e| e.into_inner());
            if let Some(handle) = handle.as_ref() {
                // SAFETY: cancels the calls of every clone; each then sees the flags.
                unsafe { CancelIoEx(handle.as_raw_handle(), null()) };
            }
        };
        if !pipe.shut_write.load(Ordering::Relaxed) {
            cancel();
            return Ok(());
        }
        // A call that checked the flags just before they were set may start
        // after a cancel: cancel again until every call has let go.
        loop {
            cancel();
            if let Ok(mut handle) = pipe.handle.try_write() {
                handle.take();
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn read_into(&self, buf: &mut [u8]) -> io::Result<usize> {
        let pipe = &self.0;
        if buf.is_empty() {
            return Ok(0);
        }
        let len = buf.len().min(u32::MAX as usize) as u32;
        let wait = pipe.wait_ms(&pipe.read_ms);
        let read = pipe.with(&pipe.shut_read, |handle| {
            // SAFETY: `overlapped` waits for the read to end before `buf` goes.
            overlapped(handle, wait, |call| unsafe {
                ReadFile(handle, buf.as_mut_ptr(), len, null_mut(), call)
            })
        });
        let Some(read) = read else { return Ok(0) };
        match read {
            Ok(done) => Ok(done as usize),
            Err(_) if pipe.shut_read.load(Ordering::Relaxed) => Ok(0),
            // The other end is gone: the end of the stream.
            Err(err) if is(&err, ERROR_BROKEN_PIPE) || is(&err, ERROR_PIPE_NOT_CONNECTED) => {
                Ok(0)
            }
            Err(err) => Err(err),
        }
    }

    fn write_from(&self, buf: &[u8]) -> io::Result<usize> {
        let pipe = &self.0;
        let len = buf.len().min(u32::MAX as usize) as u32;
        let wait = pipe.wait_ms(&pipe.write_ms);
        let wrote = pipe.with(&pipe.shut_write, |handle| {
            if buf.is_empty() {
                return Ok(0);
            }
            // SAFETY: `overlapped` waits for the write to end before `buf` goes.
            overlapped(handle, wait, |call| unsafe {
                WriteFile(handle, buf.as_ptr(), len, null_mut(), call)
            })
        });
        let Some(wrote) = wrote else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        match wrote {
            Err(_) if pipe.shut_write.load(Ordering::Relaxed) => {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            wrote => wrote.map(|done| done as usize),
        }
    }
}

impl crate::sys::tty::Waitable for Stream {
    fn has_input(&self) -> bool {
        let mut available = 0u32;
        // SAFETY: only the count is asked for; `handle` is live while `with` runs.
        let peeked = self.0.with(&self.0.shut_read, |handle| unsafe {
            PeekNamedPipe(handle, null_mut(), 0, null_mut(), &mut available, null_mut())
        });
        // Shut, closed, or the other end gone: a read returns at once.
        peeked.is_none_or(|ok| ok == 0) || available > 0
    }
}

impl Read for &Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_into(buf)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_into(buf)
    }
}

impl Write for &Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_from(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_from(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct Listening {
    name: Vec<u16>,
    /// The server end the next client gets. One is always there while the
    /// listener lives, or clients would find no pipe at all.
    next: Mutex<Option<OwnedHandle>>,
    nonblocking: AtomicBool,
}

#[derive(Debug)]
pub(crate) struct Listener(Arc<Listening>);

impl Listener {
    pub(crate) fn bind(path: &Path) -> io::Result<Self> {
        let name = pipe_name(path);
        // A socket file already there is refused, as Linux refuses it.
        std::fs::File::create_new(path).map_err(|err| match err.kind() {
            io::ErrorKind::AlreadyExists => io::ErrorKind::AddrInUse.into(),
            _ => err,
        })?;
        let first = instance(&name, true).inspect_err(|_| {
            let _ = std::fs::remove_file(path);
        })?;
        Ok(Self(Arc::new(Listening {
            name,
            next: Mutex::new(Some(first)),
            nonblocking: AtomicBool::new(false),
        })))
    }

    pub(crate) fn accept(&self) -> io::Result<(Stream, ())> {
        let listening = &self.0;
        let mut next = listening.next.lock().unwrap_or_else(|e| e.into_inner());
        let pipe = match next.take() {
            Some(pipe) => pipe,
            None => instance(&listening.name, false)?,
        };
        let handle = pipe.as_raw_handle();
        let wait = if listening.nonblocking.load(Ordering::Relaxed) {
            0
        } else {
            INFINITE
        };
        // SAFETY: the call's OVERLAPPED lives through `overlapped`.
        let joined = overlapped(handle, wait, |call| unsafe { ConnectNamedPipe(handle, call) });
        match joined {
            Ok(_) => {}
            // ERROR_NO_DATA: the client came, wrote and hung up before the
            // call. What it wrote is still there to read, then the end.
            Err(err) if is(&err, ERROR_PIPE_CONNECTED) || is(&err, ERROR_NO_DATA) => {}
            Err(err) => {
                *next = Some(pipe);
                return Err(err);
            }
        }
        // Failing here only leaves the next client to `accept` making one.
        *next = instance(&listening.name, false).ok();
        Ok((Stream::of(pipe), ()))
    }

    pub(crate) fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.0.nonblocking.store(nonblocking, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }
}

/// A datagram socket on pipes: a bound one takes each client's whole stream
/// as one message, and sending connects, writes the message and hangs up.
#[derive(Debug)]
pub(crate) struct Datagram {
    inbox: Option<Mutex<mpsc::Receiver<Vec<u8>>>>,
    /// The other end of a `pair`.
    peer: Option<mpsc::Sender<Vec<u8>>>,
    read_ms: AtomicU64,
    nonblocking: AtomicBool,
}

impl Datagram {
    fn of(inbox: Option<mpsc::Receiver<Vec<u8>>>, peer: Option<mpsc::Sender<Vec<u8>>>) -> Self {
        Self {
            inbox: inbox.map(Mutex::new),
            peer,
            read_ms: AtomicU64::new(NO_TIMEOUT),
            nonblocking: AtomicBool::new(false),
        }
    }

    /// shortcut: the thread taking messages lives on after the socket is
    /// dropped, until the next message, and holds the pipe name until then;
    /// stop it on drop if a path is ever bound twice in one run.
    pub(crate) fn bind(path: &Path) -> io::Result<Self> {
        let listener = Listener::bind(path)?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let Ok((stream, ())) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut message = Vec::new();
                if (&stream).read_to_end(&mut message).is_ok() && tx.send(message).is_err() {
                    return;
                }
            }
        });
        Ok(Self::of(Some(rx), None))
    }

    pub(crate) fn unbound() -> io::Result<Self> {
        Ok(Self::of(None, None))
    }

    pub(crate) fn pair() -> io::Result<(Self, Self)> {
        let (a_tx, a_rx) = mpsc::channel();
        let (b_tx, b_rx) = mpsc::channel();
        Ok((Self::of(Some(a_rx), Some(b_tx)), Self::of(Some(b_rx), Some(a_tx))))
    }

    pub(crate) fn send_to(&self, buf: &[u8], path: &Path) -> io::Result<usize> {
        let mut stream = Stream::connect(path)?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        stream.write_all(buf)?;
        Ok(buf.len())
    }

    pub(crate) fn send(&self, buf: &[u8]) -> io::Result<usize> {
        let peer = self.peer.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        peer.send(buf.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(buf.len())
    }

    /// One message into `buf`; a longer one is cut, as a datagram is.
    pub(crate) fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        let inbox = self.inbox.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        let inbox = inbox.lock().unwrap_or_else(|e| e.into_inner());
        let message = if self.nonblocking.load(Ordering::Relaxed) {
            inbox.try_recv().map_err(|err| match err {
                mpsc::TryRecvError::Empty => io::ErrorKind::WouldBlock,
                mpsc::TryRecvError::Disconnected => io::ErrorKind::BrokenPipe,
            })?
        } else {
            match self.read_ms.load(Ordering::Relaxed) {
                NO_TIMEOUT => inbox.recv().map_err(|_| io::ErrorKind::BrokenPipe)?,
                ms => inbox
                    .recv_timeout(Duration::from_millis(ms))
                    .map_err(|err| match err {
                        mpsc::RecvTimeoutError::Timeout => io::ErrorKind::WouldBlock,
                        mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
                    })?,
            }
        };
        let len = message.len().min(buf.len());
        buf[..len].copy_from_slice(&message[..len]);
        Ok(len)
    }

    pub(crate) fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.nonblocking.store(nonblocking, Ordering::Relaxed);
        Ok(())
    }

    pub(crate) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_ms.store(timeout_ms(timeout)?, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    fn temp_socket(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-ipc-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("s.sock")
    }

    #[test]
    fn a_pair_carries_both_ways_while_a_clone_waits_to_read() {
        let (a, b) = Stream::pair().unwrap();
        let reader = b.try_clone().unwrap();
        let waiting = std::thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(reader).read_line(&mut line).unwrap();
            line
        });
        std::thread::sleep(Duration::from_millis(50));
        // A write on the clone's pipe while it waits to read.
        (&b).write_all(b"back\n").unwrap();
        let mut got = [0; 5];
        (&a).read_exact(&mut got).unwrap();
        assert_eq!(&got, b"back\n");
        (&a).write_all(b"hello\n").unwrap();
        assert_eq!(waiting.join().unwrap(), "hello\n");
    }

    #[test]
    fn a_read_times_out_and_shutdown_wakes_a_waiting_clone() {
        let (a, b) = Stream::pair().unwrap();
        a.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let err = (&a).read(&mut [0; 4]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        a.set_read_timeout(None).unwrap();
        let clone = a.try_clone().unwrap();
        let waiting = std::thread::spawn(move || (&clone).read(&mut [0; 4]).unwrap());
        std::thread::sleep(Duration::from_millis(50));
        a.shutdown(Shutdown::Both).unwrap();
        assert_eq!(waiting.join().unwrap(), 0, "the end of the stream");
        assert_eq!((&b).read(&mut [0; 4]).unwrap(), 0, "the other end too");
    }

    #[test]
    fn a_bound_path_takes_clients_and_a_dropped_one_reads_as_the_end() {
        let path = temp_socket("listen");
        let _ = std::fs::remove_file(&path);
        let listener = Listener::bind(&path).unwrap();
        assert!(path.exists(), "a file stands for the socket");
        assert_eq!(
            Listener::bind(&path).unwrap_err().kind(),
            io::ErrorKind::AddrInUse
        );
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        listener.set_nonblocking(false).unwrap();
        for word in ["one", "two"] {
            let mut client = Stream::connect(&path).unwrap();
            let (server, ()) = listener.accept().unwrap();
            client.write_all(word.as_bytes()).unwrap();
            drop(client);
            let mut got = String::new();
            (&server).read_to_string(&mut got).unwrap();
            assert_eq!(got, word);
        }
        // A client that writes and hangs up before the accept is still heard.
        let mut client = Stream::connect(&path).unwrap();
        client.write_all(b"early").unwrap();
        drop(client);
        let (server, ()) = listener.accept().unwrap();
        let mut got = String::new();
        (&server).read_to_string(&mut got).unwrap();
        assert_eq!(got, "early");
        // An open server end keeps the pipe name, so the client below would
        // find it busy, not refused.
        drop(server);
        drop(listener);
        assert_eq!(
            Stream::connect(&path).unwrap_err().kind(),
            io::ErrorKind::ConnectionRefused
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            Stream::connect(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn a_datagram_sent_to_a_bound_path_arrives_whole() {
        let path = temp_socket("datagram");
        let _ = std::fs::remove_file(&path);
        let bound = Datagram::bind(&path).unwrap();
        Datagram::unbound().unwrap().send_to(b"ping", &path).unwrap();
        let mut buf = [0; 16];
        let len = bound.recv(&mut buf).unwrap();
        assert_eq!(&buf[..len], b"ping");
        bound.set_nonblocking(true).unwrap();
        assert_eq!(bound.recv(&mut buf).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        let (a, b) = Datagram::pair().unwrap();
        a.send(b"pong").unwrap();
        let len = b.recv(&mut buf).unwrap();
        assert_eq!(&buf[..len], b"pong");
    }
}
