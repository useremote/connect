//! Starts another copy of this protected program on a chosen desktop. The service starts the worker in the console
//! session, and the worker starts one process on the secure desktop for each prompt.

use std::{
    env,
    fs::File,
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_TIMEOUT},
    Security::{
        DuplicateTokenEx, SECURITY_ATTRIBUTES, SecurityIdentification, SetTokenInformation,
        TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TokenPrimary, TokenSessionId,
    },
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Pipes::CreatePipe,
        Threading::{
            CREATE_NO_WINDOW, CreateProcessAsUserW, CreateProcessW, GetCurrentProcess,
            OpenProcessToken, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
            TerminateProcess, WaitForSingleObject,
        },
    },
};

/// Ended when this is dropped.
pub struct Child(OwnedHandle);

impl Child {
    pub fn running(&self) -> bool {
        // SAFETY: the process handle is owned and alive.
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: the process handle is owned and alive. Ending one that already ended does nothing.
        unsafe { TerminateProcess(self.0.as_raw_handle(), 1) };
    }
}

/// Takes the worker and everything it started down with the service, however that ends.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: a new unnamed job is checked and owned, and the limits' size is passed.
        unsafe {
            let raw = CreateJobObjectW(null_mut(), null_mut());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(raw);
            check(SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(Self(job))
        }
    }

    /// Starts `verb` as SYSTEM in this session, on the desktop people normally use.
    pub fn spawn(&self, verb: &str, session: u32) -> io::Result<Child> {
        let mut raw = null_mut();
        // SAFETY: both token handles are checked and owned, and the session is passed with its size.
        let token = unsafe {
            check(OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE,
                &mut raw,
            ))?;
            let own = OwnedHandle::from_raw_handle(raw);
            check(DuplicateTokenEx(
                own.as_raw_handle(),
                TOKEN_ALL_ACCESS,
                null_mut(),
                SecurityIdentification,
                TokenPrimary,
                &mut raw,
            ))?;
            let token = OwnedHandle::from_raw_handle(raw);
            check(SetTokenInformation(
                token.as_raw_handle(),
                TokenSessionId,
                (&raw const session).cast(),
                size_of::<u32>() as u32,
            ))?;
            token
        };
        let child = start(verb, r"WinSta0\Default", Some(&token), null_mut(), null_mut())?;
        // SAFETY: both handles are owned and alive.
        unsafe {
            check(AssignProcessToJobObject(
                self.0.as_raw_handle(),
                child.0.as_raw_handle(),
            ))?;
        }
        Ok(child)
    }
}

/// Starts `verb` on the secure desktop of this session, with a pipe into it and one out of it.
pub fn on_secure_desktop(verb: &str) -> io::Result<(Child, File, File)> {
    let (child_in, to_child) = pipe()?;
    let (from_child, child_out) = pipe()?;
    // SAFETY: only the child's two ends are inherited.
    unsafe {
        for end in [&child_in, &child_out] {
            check(SetHandleInformation(
                end.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
        }
    }
    let child = start(
        verb,
        r"WinSta0\Winlogon",
        None,
        child_in.as_raw_handle(),
        child_out.as_raw_handle(),
    )?;
    Ok((child, File::from(to_child), File::from(from_child)))
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: a successful call returns two owned handles.
    unsafe {
        check(CreatePipe(&mut read, &mut write, &attributes, 0))?;
        Ok((
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        ))
    }
}

fn start(
    verb: &str,
    desktop: &str,
    token: Option<&OwnedHandle>,
    stdin: HANDLE,
    stdout: HANDLE,
) -> io::Result<Child> {
    let program: Vec<u16> = env::current_exe()?
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut command: Vec<u16> = [u16::from(b'"')]
        .into_iter()
        .chain(program[..program.len() - 1].iter().copied())
        .chain(format!("\" {verb}\0").encode_utf16())
        .collect();
    let mut desktop: Vec<u16> = desktop.encode_utf16().chain(Some(0)).collect();
    let pipes = !stdin.is_null();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: desktop.as_mut_ptr(),
        dwFlags: if pipes { STARTF_USESTDHANDLES } else { 0 },
        hStdInput: stdin,
        hStdOutput: stdout,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: every string is NUL terminated and outlives the call, and the command line is writable. Both returned
    // handles are owned.
    unsafe {
        let ok = match token {
            Some(token) => CreateProcessAsUserW(
                token.as_raw_handle(),
                program.as_ptr(),
                command.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                CREATE_NO_WINDOW,
                null_mut(),
                null_mut(),
                &startup,
                &mut info,
            ),
            None => CreateProcessW(
                program.as_ptr(),
                command.as_mut_ptr(),
                null_mut(),
                null_mut(),
                i32::from(pipes),
                CREATE_NO_WINDOW,
                null_mut(),
                null_mut(),
                &startup,
                &mut info,
            ),
        };
        check(ok)?;
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok(Child(OwnedHandle::from_raw_handle(info.hProcess)))
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
