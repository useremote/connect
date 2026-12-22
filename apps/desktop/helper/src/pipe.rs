//! Local message-mode carrier. Clients use specific access bits, avoiding FILE_GENERIC_WRITE.
//! Only the channel, never a successful pipe connection, can authenticate a command.

use crate::channel::MAX_FRAME;
use std::{
    collections::VecDeque,
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_MORE_DATA, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, HANDLE,
        INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_GROUPS, TokenLogonSid,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId,
            PIPE_NOWAIT, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
        },
        RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken},
    },
};

pub const PIPE_NAME: &str = r"\\.\pipe\Remote.Uac.v1";
pub const MAX_REQUEST: usize = 4 * 1024;
/// Records a second: mouse movement is one record each.
const RATE: usize = 1_000;

#[derive(Default)]
struct Limit(VecDeque<u64>);

impl Limit {
    fn take(&mut self, now: u64) -> bool {
        while self
            .0
            .front()
            .is_some_and(|then| now.saturating_sub(*then) >= 1_000)
        {
            self.0.pop_front();
        }
        if self.0.len() == RATE {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

/// One instance is kept open across reconnects. Create only as LocalSystem, for the active console.
pub struct Pipe {
    handle: OwnedHandle,
    session: u32,
    sid: String,
    connected: bool,
    limit: Limit,
    buffer: Vec<u8>,
}

impl Pipe {
    pub fn for_active_console() -> io::Result<Self> {
        // SAFETY: these APIs have no pointer input. No console is represented by MAX.
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        let sid = logon_sid(session)?;
        let name = wide(PIPE_NAME);
        // Read/write data and attributes (mode queries and selection), and synchronize.
        // Generic write includes FILE_APPEND_DATA, an alias for FILE_CREATE_PIPE_INSTANCE.
        let sddl = wide(&format!("O:SYG:SYD:P(A;;GA;;;SY)(A;;0x00100183;;;{sid})"));
        let mut descriptor = null_mut();
        // SAFETY: SDDL is NUL terminated. Windows allocates the descriptor and LocalFree owns it.
        let raw = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let raw = CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_NOWAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                // Room for a picture while the one before it is still being read.
                2 * MAX_FRAME as u32,
                MAX_REQUEST as u32,
                0,
                &attrs,
            );
            let result = if raw == INVALID_HANDLE_VALUE {
                Err(io::Error::last_os_error())
            } else {
                Ok(raw)
            };
            LocalFree(descriptor);
            result?
        };
        // SAFETY: the successful call returned one owned handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        Ok(Self {
            handle,
            session,
            sid,
            connected: false,
            limit: Limit::default(),
            buffer: vec![0; MAX_REQUEST],
        })
    }

    /// A session ID can survive a new logon. Check the logon SID as well before each poll/write.
    /// Treat an error as closed and drop the channel/leases alongside this instance.
    fn console_is_current(&self) -> io::Result<()> {
        // SAFETY: there are no arguments or resources to free.
        if unsafe { WTSGetActiveConsoleSessionId() } != self.session
            || logon_sid(self.session)? != self.sid
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "console logon changed",
            ));
        }
        Ok(())
    }

    /// Poll one complete, bounded ciphertext record. Disconnect on any fragmented or excess input.
    pub fn poll(&mut self, now: u64) -> io::Result<Option<&[u8]>> {
        self.console_is_current()?;
        let raw = self.handle.as_raw_handle();
        if !self.connected {
            // SAFETY: the instance is alive and was opened in nonblocking mode without overlapped I/O.
            let ok = unsafe { ConnectNamedPipe(raw, null_mut()) };
            if ok != 0 {
                return Ok(None);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_PIPE_LISTENING) => return Ok(None),
                Some(ERROR_PIPE_CONNECTED) => {}
                _ => {
                    self.disconnect();
                    return Err(error);
                }
            }
            self.connected = true;
            let mut peer_session = u32::MAX;
            // SAFETY: the instance is connected and the out parameter is valid.
            if unsafe { GetNamedPipeClientSessionId(raw, &mut peer_session) } == 0
                || peer_session != self.session
            {
                self.disconnect();
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "wrong pipe session",
                ));
            }
        }

        let mut bytes_read = 0;
        // SAFETY: Windows writes at most the capacity of this initialized buffer, synchronously.
        let ok = unsafe {
            ReadFile(
                raw,
                self.buffer.as_mut_ptr(),
                MAX_REQUEST as u32,
                &mut bytes_read,
                null_mut(),
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_NO_DATA) => return Ok(None),
                Some(ERROR_MORE_DATA) => {
                    self.disconnect();
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "oversized UAC pipe record",
                    ));
                }
                _ => {
                    self.disconnect();
                    return Err(error);
                }
            }
        }
        if bytes_read == 0 || !self.limit.take(now) {
            self.disconnect();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "UAC pipe record refused",
            ));
        }
        Ok(Some(&self.buffer[..bytes_read as usize]))
    }

    pub fn send(&mut self, frame: &[u8]) -> io::Result<()> {
        self.console_is_current()?;
        if !self.connected || frame.is_empty() || frame.len() > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "UAC pipe unavailable or record size invalid",
            ));
        }
        let mut written = 0;
        // SAFETY: frame is readable for its full length and the write is synchronous.
        let ok = unsafe {
            WriteFile(
                self.handle.as_raw_handle(),
                frame.as_ptr(),
                frame.len() as u32,
                &mut written,
                null_mut(),
            )
        };
        if ok == 0 || written as usize != frame.len() {
            self.disconnect();
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "UAC pipe write failed",
            ));
        }
        Ok(())
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn disconnect(&mut self) {
        // SAFETY: this is a server pipe handle owned by self. The limiter survives a reconnect.
        unsafe { DisconnectNamedPipe(self.handle.as_raw_handle()) };
        self.connected = false;
    }
}

fn logon_sid(session: u32) -> io::Result<String> {
    if session == u32::MAX {
        return Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "no active console",
        ));
    }
    let mut raw: HANDLE = null_mut();
    // SAFETY: the out parameter is valid and a successful call transfers an owned token handle.
    let token = unsafe {
        if WTSQueryUserToken(session, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    let mut needed = 0;
    // SAFETY: size query convention for GetTokenInformation.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenLogonSid,
            null_mut(),
            0,
            &mut needed,
        )
    };
    if !(size_of::<TOKEN_GROUPS>() as u32..=512).contains(&needed) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected logon token size",
        ));
    }
    // usize storage provides the alignment needed for the embedded SID_AND_ATTRIBUTES.
    let mut info = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    let mut text = null_mut();
    // SAFETY: this aligned buffer holds the TOKEN_GROUPS and the SID Windows returns in it.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenLogonSid,
            info.as_mut_ptr().cast(),
            needed,
            &mut needed,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let groups = &*info.as_ptr().cast::<TOKEN_GROUPS>();
        if groups.GroupCount != 1 || groups.Groups[0].Sid.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing logon SID",
            ));
        }
        if ConvertSidToStringSidW(groups.Groups[0].Sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = (0..).take_while(|&offset| *text.add(offset) != 0).count();
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(result)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnects_do_not_refill_the_rolling_limit() {
        let mut limit = Limit::default();
        for _ in 0..RATE {
            assert!(limit.take(123));
        }
        assert!(!limit.take(124));
        assert!(!limit.take(1122));
        assert!(limit.take(1123));
    }
}
