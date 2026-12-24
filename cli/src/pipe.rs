//! The local pipe between the remote-connect command and the running app.
//!
//! Only the signed-in Windows user (and SYSTEM) may open it, and never over the network. Its name is random for each
//! start of the app, which tells it through a small shared section only this Windows session can see, so nobody can take
//! the name first. The app holds every instance the pipe may have, so nothing else can answer beside it, and the command
//! checks that the program at the other end is the installed app before it sends anything.
//!
//! One message is one JSON object. Messages are limited in size, and every read and write in time.
use std::{
    fs, io,
    mem::zeroed,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
    },
    Security::{
        Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION,
        SECURITY_SQOS_PRESENT, SYNCHRONIZE, WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Memory::{CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile},
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_MESSAGE, PeekNamedPipe, SetNamedPipeHandleState, WaitNamedPipeW,
        },
        Threading::{
            CreateEventW, GetCurrentProcess, INFINITE, OpenEventW, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
};

use crate::wide;

/// The longest request: a command with a pairing code.
pub const MAX_REQUEST: usize = 4 * 1024;
/// The longest answer: a status.
pub const MAX_ANSWER: usize = 64 * 1024;
/// How many commands may talk to the app at once.
pub const INSTANCES: usize = 4;
/// How long either end waits for the other to send or take one message that should be ready.
pub const PROMPT: Duration = Duration::from_secs(5);
/// The random part of the name, in hex digits.
const TOKEN: usize = 32;

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the caller just got this handle from Windows and passes it on.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// One end of the pipe.
pub struct Pipe {
    handle: OwnedHandle,
    event: OwnedHandle,
}

impl Pipe {
    fn new(handle: OwnedHandle) -> io::Result<Self> {
        // SAFETY: an unnamed manual-reset event with default security.
        let event = owned(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        Ok(Self { handle, event })
    }

    /// Runs one overlapped call to its end or its time limit. Returns the bytes moved.
    fn finish(&self, limit: Option<Duration>, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> io::Result<u32> {
        let handle = self.handle.as_raw_handle();
        // SAFETY: `overlapped` outlives the operation: a call that didn't finish in time is cancelled, and the last call
        // waits until Windows is done with it either way.
        unsafe {
            let mut overlapped: OVERLAPPED = zeroed();
            overlapped.hEvent = self.event.as_raw_handle();
            if start(handle, &mut overlapped) == 0 {
                match GetLastError() {
                    ERROR_IO_PENDING => {}
                    ERROR_PIPE_CONNECTED => return Ok(0),
                    ERROR_MORE_DATA => return Err(invalid("the message is too long")),
                    code => return Err(io::Error::from_raw_os_error(code as i32)),
                }
            }
            let wait = limit.map_or(INFINITE, |l| l.as_millis().min(u128::from(INFINITE - 1)) as u32);
            let late = WaitForSingleObject(overlapped.hEvent, wait) != WAIT_OBJECT_0;
            if late {
                CancelIoEx(handle, &overlapped);
            }
            let mut moved = 0;
            if GetOverlappedResult(handle, &overlapped, &mut moved, 1) != 0 {
                return Ok(moved);
            }
            Err(match GetLastError() {
                ERROR_MORE_DATA => invalid("the message is too long"),
                _ if late => io::ErrorKind::TimedOut.into(),
                code => io::Error::from_raw_os_error(code as i32),
            })
        }
    }

    /// The next message, of at most `max` bytes.
    pub fn read(&self, max: usize, limit: Duration) -> io::Result<String> {
        let mut buffer = vec![0u8; max];
        // SAFETY: the buffer is `max` bytes and outlives the call, which `finish` ends before it returns.
        let read = self.finish(Some(limit), |h, o| unsafe { ReadFile(h, buffer.as_mut_ptr(), max as u32, null_mut(), o) })?;
        buffer.truncate(read as usize);
        String::from_utf8(buffer).map_err(|_| invalid("the message isn't text"))
    }

    pub fn write(&self, message: &str) -> io::Result<()> {
        // SAFETY: the message is readable for its length and outlives the call, which `finish` ends before it returns.
        let written = self.finish(Some(PROMPT), |h, o| unsafe { WriteFile(h, message.as_ptr(), message.len() as u32, null_mut(), o) })?;
        if written as usize == message.len() { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) }
    }

    /// Whether the other end is still there.
    pub fn alive(&self) -> bool {
        // SAFETY: only asks for the state. Every out pointer may be null.
        unsafe { PeekNamedPipe(self.handle.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), null_mut()) != 0 }
    }
}

// ---------- the app's end ----------

/// Only the signed-in user and SYSTEM. Freed with LocalFree when dropped.
struct Descriptor(*mut core::ffi::c_void);

impl Descriptor {
    fn for_this_user() -> io::Result<Self> {
        let sid = user_sid()?;
        let sddl = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})(A;;GA;;;SY)"));
        let mut descriptor = null_mut();
        // SAFETY: the text ends with a null. Windows allocates the descriptor, which Drop frees.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0, bInheritHandle: 0 }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW and freed once.
        unsafe { LocalFree(self.0) };
    }
}

fn user_sid() -> io::Result<String> {
    let mut token = null_mut();
    // SAFETY: the out pointer is valid, and the token is owned from here on.
    let token = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(token)
    };
    // Room for the struct and the longest SID behind it, aligned for the pointer in it.
    let mut info = [0usize; 32];
    let mut size = 0;
    let mut text = null_mut();
    // SAFETY: the buffer's size is passed. Windows ends the text with a null and LocalFree frees it.
    unsafe {
        if GetTokenInformation(token.as_raw_handle(), TokenUser, info.as_mut_ptr().cast(), size_of_val(&info) as u32, &mut size) == 0
            || ConvertSidToStringSidW((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let length = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(sid)
    }
}

fn pipe_name(token: &str) -> Vec<u16> {
    wide(&format!(r"\\.\pipe\dev.remote.host.{token}"))
}

/// The app's end: every instance of the pipe, and the section that tells its name.
pub struct Server {
    pipes: Vec<Pipe>,
    /// Keeps the section, and so the name in it, while the app runs.
    _section: OwnedHandle,
}

impl Server {
    /// Opens the pipe under a random name and publishes the name beside `instance`.
    pub fn open(instance: &str, random: [u8; TOKEN / 2]) -> io::Result<Self> {
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let (descriptor, name) = (Descriptor::for_this_user()?, pipe_name(&token));
        let attributes = descriptor.attributes();
        let pipes = (0..INSTANCES)
            .map(|i| {
                let first = if i == 0 { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
                // SAFETY: the name ends with a null, and the attributes outlive the call.
                Pipe::new(owned(unsafe {
                    CreateNamedPipeW(
                        name.as_ptr(),
                        PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
                        PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                        INSTANCES as u32,
                        MAX_ANSWER as u32,
                        MAX_REQUEST as u32,
                        0,
                        &attributes,
                    )
                })?)
            })
            .collect::<io::Result<Vec<_>>>()?;
        let section_name = wide(&format!("{instance}.pipe"));
        // SAFETY: a section of TOKEN bytes, new to this process, written once through a view that is then released.
        let section = unsafe {
            let handle = CreateFileMappingW(INVALID_HANDLE_VALUE, &attributes, PAGE_READWRITE, 0, TOKEN as u32, section_name.as_ptr());
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let section = owned(handle)?;
            if exists {
                return Err(io::Error::from_raw_os_error(ERROR_ALREADY_EXISTS as i32));
            }
            let view = MapViewOfFile(section.as_raw_handle(), FILE_MAP_WRITE, 0, 0, TOKEN);
            if view.Value.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::ptr::copy_nonoverlapping(token.as_ptr(), view.Value.cast(), TOKEN);
            UnmapViewOfFile(view);
            section
        };
        Ok(Self { pipes, _section: section })
    }

    /// Answers commands until the process ends, one thread for each instance. `answer` gets each request and may write
    /// to the pipe before it returns the last message.
    pub fn run(self, answer: impl Fn(&Pipe, &str) -> String + Clone + Send + 'static) {
        std::mem::forget(self._section);
        for pipe in self.pipes {
            let answer = answer.clone();
            std::thread::spawn(move || loop {
                // SAFETY: `finish` keeps the overlapped record alive until the call ends.
                let connected = pipe.finish(None, |h, o| unsafe { ConnectNamedPipe(h, o) });
                match connected.and_then(|_| pipe.read(MAX_REQUEST, PROMPT)) {
                    Ok(request) => {
                        if pipe.write(&answer(&pipe, &request)).is_ok() {
                            // Disconnecting drops what wasn't read, so the command hangs up first.
                            let _ = pipe.read(1, PROMPT);
                        }
                    }
                    // A client that left or sent nonsense. Never a busy loop.
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
                // SAFETY: a server handle this thread owns.
                unsafe { DisconnectNamedPipe(pipe.handle.as_raw_handle()) };
            });
        }
    }
}

// ---------- the command's end ----------

/// Whether the app runs in this Windows session, from the event it holds (src/tray.rs).
pub fn running(instance: &str) -> bool {
    let name = wide(instance);
    // SAFETY: the name ends with a null, and an opened handle is closed at once.
    unsafe { owned(OpenEventW(SYNCHRONIZE, 0, name.as_ptr())).is_ok() || GetLastError() == ERROR_ACCESS_DENIED }
}

/// The pipe's random name, once the app published it.
fn published(instance: &str) -> Option<String> {
    let name = wide(&format!("{instance}.pipe"));
    // SAFETY: the view is TOKEN bytes, copied out and released. The section is closed when dropped.
    let bytes = unsafe {
        let section = owned(OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr())).ok()?;
        let view = MapViewOfFile(section.as_raw_handle(), FILE_MAP_READ, 0, 0, TOKEN);
        if view.Value.is_null() {
            return None;
        }
        let mut bytes = [0u8; TOKEN];
        std::ptr::copy_nonoverlapping(view.Value.cast(), bytes.as_mut_ptr(), TOKEN);
        UnmapViewOfFile(view);
        bytes
    };
    bytes.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Opens the pipe of the app at `app`, waiting up to `limit` for a copy that is still starting or busy.
pub fn connect(instance: &str, app: &Path, limit: Duration) -> io::Result<Pipe> {
    let until = Instant::now() + limit;
    loop {
        let error = match published(instance).map(|token| open(&token, app)) {
            Some(Ok(pipe)) => return Ok(pipe),
            Some(Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
            Some(Err(e)) => e,
            None => io::ErrorKind::NotFound.into(),
        };
        if Instant::now() >= until {
            return Err(error);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn open(token: &str, app: &Path) -> io::Result<Pipe> {
    let name = pipe_name(token);
    // SAFETY: the name ends with a null. The server learns who this is but can't act as them (SECURITY_IDENTIFICATION).
    let handle = unsafe {
        let open = || {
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
        let mut handle = open();
        if handle == INVALID_HANDLE_VALUE && GetLastError() == ERROR_PIPE_BUSY && WaitNamedPipeW(name.as_ptr(), 1000) != 0 {
            handle = open();
        }
        owned(handle)?
    };
    // SAFETY: an open pipe handle, and a mode that lives through the call.
    if unsafe { SetNamedPipeHandleState(handle.as_raw_handle(), &PIPE_READMODE_MESSAGE, null(), null()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // The same file, however each path spells it.
    let server = server_program(&handle)?;
    if fs::canonicalize(server)? != fs::canonicalize(app)? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "another program answered"));
    }
    Pipe::new(handle)
}

/// The program at the server's end of the pipe.
fn server_program(pipe: &OwnedHandle) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (mut id, mut path) = (0, vec![0u16; 32_768]);
    let mut length = path.len() as u32;
    // SAFETY: the buffer holds as many characters as passed, and the process handle is closed when dropped.
    unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut id) == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id))?;
        if QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut length) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(std::ffi::OsString::from_wide(&path[..length as usize]).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Names no other test or program uses.
    fn fresh() -> (String, [u8; 16]) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
        let mut random = [0; 16];
        random[..8].copy_from_slice(&time.to_le_bytes());
        random[8..12].copy_from_slice(&std::process::id().to_le_bytes());
        random[12..].copy_from_slice(&NEXT.fetch_add(1, Ordering::SeqCst).to_le_bytes());
        (format!("Local\\remote-connect-test-{:x}", u128::from_le_bytes(random)), random)
    }

    fn this_program() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    #[test]
    fn answers_one_command_after_another() {
        let (instance, random) = fresh();
        assert!(!running(&instance));
        Server::open(&instance, random).unwrap().run(|pipe, request| {
            pipe.write("first").unwrap();
            format!("{request} done")
        });
        // More commands than instances, one after another and at once.
        let ask = |text: String| {
            let pipe = connect(&instance, &this_program(), PROMPT).unwrap();
            pipe.write(&text).unwrap();
            assert_eq!(pipe.read(MAX_ANSWER, PROMPT).unwrap(), "first");
            assert_eq!(pipe.read(MAX_ANSWER, PROMPT).unwrap(), format!("{text} done"));
        };
        for i in 0..3 {
            ask(i.to_string());
        }
        std::thread::scope(|s| {
            for i in 0..8 {
                s.spawn(move || ask(i.to_string()));
            }
        });
    }

    #[test]
    fn only_the_expected_program_gets_the_command() {
        let (instance, random) = fresh();
        Server::open(&instance, random).unwrap().run(|_, _| panic!("nothing is sent"));
        let other = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap().join("explorer.exe");
        assert_eq!(connect(&instance, &other, PROMPT).err().unwrap().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_taken_name_or_section_is_refused() {
        let (instance, random) = fresh();
        let server = Server::open(&instance, random).unwrap();
        assert!(Server::open(&fresh().0, random).is_err(), "the pipe has its first instance");
        assert!(Server::open(&instance, fresh().1).is_err(), "the section is there");
        // Every instance is held, so nobody can add one.
        let name = pipe_name(&published(&instance).unwrap());
        // SAFETY: as in Server::open, with default security.
        let extra = owned(unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE, INSTANCES as u32, 16, 16, 0, null()) });
        assert!(extra.is_err());
        drop(server);
        assert!(published(&instance).is_none());
    }

    #[test]
    fn long_silent_and_gone_clients_do_not_stop_it() {
        let (instance, random) = fresh();
        Server::open(&instance, random).unwrap().run(|pipe, request| {
            if request == "wait" {
                let until = Instant::now() + PROMPT;
                while pipe.alive() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert!(!pipe.alive(), "the command left");
            }
            "ok".into()
        });
        for _ in 0..INSTANCES + 1 {
            let pipe = connect(&instance, &this_program(), PROMPT).unwrap();
            let _ = pipe.write(&"x".repeat(MAX_REQUEST + 1));
            assert!(pipe.read(MAX_ANSWER, PROMPT).is_err(), "too long");
            let pipe = connect(&instance, &this_program(), PROMPT).unwrap();
            assert_eq!(pipe.read(MAX_ANSWER, Duration::from_millis(50)).unwrap_err().kind(), io::ErrorKind::TimedOut);
            drop(pipe);
            connect(&instance, &this_program(), PROMPT).unwrap().write("wait").unwrap();
        }
        let pipe = connect(&instance, &this_program(), PROMPT).unwrap();
        pipe.write("still there?").unwrap();
        assert_eq!(pipe.read(MAX_ANSWER, PROMPT).unwrap(), "ok");
    }

    #[test]
    fn the_pipe_is_for_this_user_only() {
        use windows_sys::Win32::Security::{
            Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT},
            DACL_SECURITY_INFORMATION,
        };
        let (instance, random) = fresh();
        let server = Server::open(&instance, random).unwrap();
        for handle in server.pipes.iter().map(|p| &p.handle).chain([&server._section]) {
            let (mut descriptor, mut text) = (null_mut(), null_mut());
            // SAFETY: Windows allocates both, and the process ends soon after.
            let sddl = unsafe {
                assert_eq!(GetSecurityInfo(handle.as_raw_handle(), SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), null_mut(), &mut descriptor), 0);
                assert_ne!(ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, null_mut()), 0);
                let length = (0..).take_while(|&i| *text.add(i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
            };
            let sid = user_sid().unwrap();
            assert!(sid.starts_with("S-1-5-") && sddl.starts_with("D:P(") && sddl.matches("(A;").count() == 2, "{sddl}");
            // Windows writes the built-in Administrator, which CI runs as, by its short name.
            let user = if sid.ends_with("-500") { "LA" } else { sid.as_str() };
            assert!(sddl.contains(&format!(";;;{user})")) && sddl.contains(";;;SY)"), "{sddl}");
        }
    }
}
