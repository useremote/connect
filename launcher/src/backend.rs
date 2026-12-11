use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Credentials::*;
use windows_sys::Win32::System::Console::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

const CREDENTIAL_NAME: &str = "Remote Desktop Launcher/cloudflared";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
const START_TIMEOUT: Duration = Duration::from_secs(45);

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

struct Handle(HANDLE);

fn kill_on_close_job() -> io::Result<Handle> {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Handle(job);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct Settings {
    node: PathBuf,
    meshcentral: PathBuf,
    cloudflared: PathBuf,
    browser_port: u16,
    agent_port: u16,
    metrics_port: u16,
    directory: PathBuf,
}

impl Settings {
    fn load() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|_| "Cannot locate the launcher.")?;
        let directory = exe
            .parent()
            .ok_or("Cannot locate the launcher directory.")?;
        let file = fs::read_to_string(directory.join("launcher.ini"))
            .map_err(|_| "Place launcher.ini next to Remote Desktop.exe.")?;
        let mut values = std::collections::HashMap::new();
        for line in file.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or("Invalid launcher.ini line.")?;
            if values.insert(key.trim(), value.trim()).is_some() {
                return Err("Duplicate setting in launcher.ini.".into());
            }
        }
        let path = |key| {
            let path = PathBuf::from(values.get(key).ok_or("Missing launcher path setting.")?);
            if !path.is_absolute() || !path.exists() {
                return Err(
                    "A launcher path must be absolute and point to an existing installation.",
                );
            }
            Ok(path)
        };
        let port = |key| {
            values
                .get(key)
                .and_then(|value| value.parse::<u16>().ok())
                .filter(|port| *port != 0)
                .ok_or("Invalid loopback port in launcher.ini.")
        };
        let settings = Self {
            node: path("node")?,
            meshcentral: path("meshcentral")?,
            cloudflared: path("cloudflared")?,
            browser_port: port("browser_port")?,
            agent_port: port("agent_port")?,
            metrics_port: port("metrics_port")?,
            directory: directory.to_owned(),
        };
        if !settings.node.is_file()
            || !settings.cloudflared.is_file()
            || !settings
                .meshcentral
                .join("node_modules/meshcentral/package.json")
                .is_file()
            || !settings
                .meshcentral
                .join("meshcentral-data/config.json")
                .is_file()
            || !settings.directory.join("connector.yml").is_file()
        {
            return Err(
                "Check the installed binaries, MeshCentral configuration, and connector.yml."
                    .into(),
            );
        }
        if settings.browser_port == settings.agent_port
            || settings.browser_port == settings.metrics_port
            || settings.agent_port == settings.metrics_port
        {
            return Err("The three loopback ports must be distinct.".into());
        }
        Ok(settings)
    }
}

struct Credential(*mut CREDENTIALW);

impl Credential {
    fn read() -> Result<Self, String> {
        let mut credential = null_mut();
        if unsafe {
            CredReadW(
                wide(CREDENTIAL_NAME).as_ptr(),
                CRED_TYPE_GENERIC,
                0,
                &mut credential,
            )
        } == 0
        {
            return Err(format!(
                "Add the generic credential {} in Windows Credential Manager before connecting.",
                CREDENTIAL_NAME
            ));
        }
        Ok(Self(credential))
    }

    fn token(&self) -> Result<OsString, String> {
        let credential = unsafe { &*self.0 };
        let size = credential.CredentialBlobSize as usize;
        if size == 0 || size % 2 != 0 || credential.CredentialBlob.is_null() {
            return Err("The Cloudflare credential has no usable password.".into());
        }
        let blob = unsafe {
            std::slice::from_raw_parts(credential.CredentialBlob.cast::<u16>(), size / 2)
        };
        if blob
            .iter()
            .any(|&character| character <= 32 || character >= 127)
        {
            return Err("The Cloudflare credential must contain only the tunnel token.".into());
        }
        Ok(OsString::from_wide(blob))
    }
}

impl Drop for Credential {
    fn drop(&mut self) {
        unsafe {
            let credential = &*self.0;
            for offset in 0..credential.CredentialBlobSize as usize {
                credential.CredentialBlob.add(offset).write_volatile(0);
            }
            CredFree(self.0.cast());
        }
    }
}

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn listening(port: u16) -> bool {
    TcpStream::connect_timeout(&loopback(port), CONNECT_TIMEOUT).is_ok()
}

fn tunnel_ready(port: u16) -> bool {
    let probe = || -> io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&loopback(port), CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
        stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
        stream.write_all(b"GET /ready HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut status = [0; 12];
        stream.read_exact(&mut status)?;
        Ok(status == *b"HTTP/1.0 200" || status == *b"HTTP/1.1 200")
    };
    probe().unwrap_or(false)
}

fn connector_already_running(exe: &Path) -> io::Result<bool> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = Handle(snapshot);
        let mut item = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot.0, &mut item);
        while found != 0 {
            let end = item
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(item.szExeFile.len());
            let name = OsString::from_wide(&item.szExeFile[..end]);
            if exe
                .file_name()
                .is_some_and(|expected| expected.eq_ignore_ascii_case(&name))
            {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, item.th32ProcessID);
                if !process.is_null() {
                    let process = Handle(process);
                    let mut path = vec![0; 32768];
                    let mut length = path.len() as u32;
                    if QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) != 0
                        && exe
                            .as_os_str()
                            .eq_ignore_ascii_case(OsStr::new(&OsString::from_wide(
                                &path[..length as usize],
                            )))
                    {
                        return Ok(true);
                    }
                }
            }
            found = Process32NextW(snapshot.0, &mut item);
        }
        Ok(false)
    }
}

struct MeshProcess {
    handle: Handle,
    id: u32,
    job: Handle,
}

impl MeshProcess {
    fn start(settings: &Settings) -> io::Result<Self> {
        let job = kill_on_close_job()?;
        let info = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESHOWWINDOW,
            wShowWindow: SW_HIDE as u16,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        let result = unsafe {
            CreateProcessW(
                wide(&settings.node).as_ptr(),
                wide("node ./node_modules/meshcentral").as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NEW_CONSOLE | CREATE_SUSPENDED,
                null(),
                wide(&settings.meshcentral).as_ptr(),
                &info,
                &mut process,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        let thread = Handle(process.hThread);
        let handle = Handle(process.hProcess);
        unsafe {
            // Assign before resuming so the MeshCentral supervisor and every descendant share this job.
            if AssignProcessToJobObject(job.0, handle.0) == 0 || ResumeThread(thread.0) == u32::MAX
            {
                let error = io::Error::last_os_error();
                TerminateProcess(handle.0, 1);
                return Err(error);
            }
        }
        Ok(Self {
            handle,
            id: process.dwProcessId,
            job,
        })
    }

    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle.0, 0) == WAIT_TIMEOUT }
    }

    fn interrupt(&self) {
        unsafe {
            if AttachConsole(self.id) != 0 {
                if SetConsoleCtrlHandler(None, 1) != 0 {
                    GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
                }
                FreeConsole();
            }
        }
    }
}

pub struct Backend {
    job: Handle,
    running: Option<Running>,
}

struct Running {
    settings: Settings,
    mesh: MeshProcess,
    tunnel: Option<Child>,
    started: Instant,
    connected_once: bool,
}

impl Backend {
    pub fn new() -> io::Result<Self> {
        let job = kill_on_close_job()?;
        if unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { job, running: None })
    }

    pub fn connect(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let settings = Settings::load()?;
        if connector_already_running(&settings.cloudflared)
            .map_err(|_| "Cannot check for an existing cloudflared process.")?
        {
            return Err("This cloudflared is already running outside the launcher. Stop it in its original terminal before connecting here.".into());
        }
        if listening(settings.browser_port)
            || listening(settings.agent_port)
            || listening(settings.metrics_port)
        {
            return Err("A configured port is already in use. Stop the existing MeshCentral instance or resolve the port conflict before connecting here.".into());
        }
        drop(Credential::read()?);
        let mesh = MeshProcess::start(&settings)
            .map_err(|e| format!("MeshCentral could not start. {e}"))?;
        self.running = Some(Running {
            settings,
            mesh,
            tunnel: None,
            started: Instant::now(),
            connected_once: false,
        });
        Ok(())
    }

    pub fn active(&self) -> bool {
        self.running.is_some()
    }

    pub fn poll(&mut self) -> Result<(bool, bool), String> {
        let Some(running) = self.running.as_mut() else {
            return Ok((false, false));
        };
        if !running.mesh.alive() {
            return Err(
                "MeshCentral exited. Check the existing installation before retrying.".into(),
            );
        }
        let mesh_ready =
            listening(running.settings.browser_port) && listening(running.settings.agent_port);
        if mesh_ready && running.tunnel.is_none() {
            running.tunnel = Some(start_tunnel(&running.settings)?);
            running.started = Instant::now();
        }
        let mut cloud_ready = false;
        if let Some(tunnel) = running.tunnel.as_mut() {
            if !matches!(tunnel.try_wait(), Ok(None)) {
                return Err("cloudflared exited. Check the saved tunnel credential and the connector installation.".into());
            }
            cloud_ready = tunnel_ready(running.settings.metrics_port);
        }
        running.connected_once |= mesh_ready && cloud_ready;
        if !running.connected_once && running.started.elapsed() > START_TIMEOUT {
            return Err("Startup timed out. Check the MeshCentral configuration and tunnel connection before retrying.".into());
        }
        Ok((cloud_ready, mesh_ready))
    }

    pub fn disconnect(&mut self) -> bool {
        let Some(mut running) = self.running.take() else {
            return true;
        };
        if let Some(tunnel) = running.tunnel.as_mut() {
            let _ = tunnel.kill();
            let _ = tunnel.wait();
        }
        running.mesh.interrupt();
        if self.wait_for_children_to_stop(Duration::from_secs(6)) {
            return true;
        }
        // Stop only the managed MeshCentral tree if it did not respond to Ctrl+C.
        unsafe { TerminateJobObject(running.mesh.job.0, 1) };
        self.wait_for_children_to_stop(Duration::from_secs(2))
    }

    fn wait_for_children_to_stop(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        loop {
            if self.has_no_children() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn has_no_children(&self) -> bool {
        let mut stats = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let result = unsafe {
            QueryInformationJobObject(
                self.job.0,
                JobObjectBasicAccountingInformation,
                (&mut stats as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&stats) as u32,
                null_mut(),
            )
        };
        result != 0 && stats.ActiveProcesses <= 1
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        if self.has_no_children() {
            let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            unsafe {
                SetInformationJobObject(
                    self.job.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of_val(&limits) as u32,
                )
            };
        }
    }
}

fn start_tunnel(settings: &Settings) -> Result<Child, String> {
    let credential = Credential::read()?;
    let mut command = Command::new(&settings.cloudflared);
    command.env_clear();
    for key in [
        "SystemRoot",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .current_dir(&settings.directory)
        .args([
            "tunnel",
            "--config",
            "connector.yml",
            "--no-autoupdate",
            "--metrics",
        ])
        .arg(loopback(settings.metrics_port).to_string())
        .arg("run")
        .env("TUNNEL_TOKEN", credential.token()?)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cloudflared could not start. {e}"))
}
