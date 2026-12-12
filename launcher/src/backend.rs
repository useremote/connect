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

const CREDENTIAL_NAME: &str = "Remote Launcher/cloudflared";
const LEGACY_CREDENTIAL_NAME: &str = "Remote Desktop Launcher/cloudflared";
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
    additional: Option<AdditionalSettings>,
}

struct AdditionalSettings {
    luminal: PathBuf,
    luminal_config: PathBuf,
    luminal_port: u16,
    gateway: PathBuf,
    gateway_config: PathBuf,
    gateway_port: u16,
}

impl Settings {
    fn load() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|_| "Cannot locate the launcher.")?;
        let directory = exe
            .parent()
            .ok_or("Cannot locate the launcher directory.")?;
        let file = fs::read_to_string(directory.join("launcher.ini"))
            .map_err(|_| "Place launcher.ini next to Remote.exe.")?;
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
        let additional_keys = [
            "luminal",
            "luminal_config",
            "luminal_port",
            "gateway",
            "gateway_config",
            "gateway_port",
        ];
        let additional = if additional_keys.iter().any(|key| values.contains_key(key)) {
            let services = AdditionalSettings {
                luminal: path("luminal")?,
                luminal_config: path("luminal_config")?,
                luminal_port: port("luminal_port")?,
                gateway: path("gateway")?,
                gateway_config: path("gateway_config")?,
                gateway_port: port("gateway_port")?,
            };
            if ![
                &services.luminal,
                &services.luminal_config,
                &services.gateway,
                &services.gateway_config,
            ]
            .into_iter()
            .all(|path| path.is_file())
            {
                return Err(
                    "LuminalShine and the gateway need valid executable and configuration files."
                        .into(),
                );
            }
            Some(services)
        } else {
            None
        };
        let settings = Self {
            node: path("node")?,
            meshcentral: path("meshcentral")?,
            cloudflared: path("cloudflared")?,
            browser_port: port("browser_port")?,
            agent_port: port("agent_port")?,
            metrics_port: port("metrics_port")?,
            directory: directory.to_owned(),
            additional,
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
        let mut ports = settings.ports();
        ports.sort_unstable();
        if ports.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("The configured loopback ports must be distinct.".into());
        }
        Ok(settings)
    }

    fn ports(&self) -> Vec<u16> {
        let mut ports = vec![self.browser_port, self.agent_port, self.metrics_port];
        if let Some(services) = &self.additional {
            ports.extend([services.luminal_port, services.gateway_port]);
        }
        ports
    }
}

struct Credential(*mut CREDENTIALW);

impl Credential {
    fn read() -> Result<Self, String> {
        Self::read_named(CREDENTIAL_NAME)
            .or_else(|error| {
                if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                    Self::read_named(LEGACY_CREDENTIAL_NAME)
                } else {
                    Err(error)
                }
            })
            .map_err(|_| format!(
                "Add the generic credential {} in Windows Credential Manager before connecting.",
                CREDENTIAL_NAME
            ))
    }

    fn read_named(name: &str) -> io::Result<Self> {
        let mut credential = null_mut();
        if unsafe {
            CredReadW(
                wide(name).as_ptr(),
                CRED_TYPE_GENERIC,
                0,
                &mut credential,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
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

fn process_already_running(exe: &Path) -> io::Result<bool> {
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

struct ManagedProcess {
    handle: Handle,
    id: u32,
    job: Handle,
}

impl ManagedProcess {
    fn start(executable: &Path, directory: &Path, command: impl AsRef<OsStr>) -> io::Result<Self> {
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
                wide(executable).as_ptr(),
                wide(command).as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NEW_CONSOLE | CREATE_SUSPENDED,
                null(),
                wide(directory).as_ptr(),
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
            // Assign before resuming so every descendant stays in this process tree.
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

    fn terminate(&self) {
        unsafe { TerminateJobObject(self.job.0, 1) };
    }
}

fn start_configured_process(
    executable: &Path,
    configuration: &Path,
    prefix: &str,
    suffix: &str,
) -> io::Result<ManagedProcess> {
    let directory = executable
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut command = OsString::from(prefix);
    command.push(" \"");
    command.push(configuration);
    command.push("\"");
    command.push(suffix);
    ManagedProcess::start(executable, directory, command)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Readiness {
    pub cloudflared: bool,
    pub meshcentral: bool,
    pub luminalshine: bool,
    pub gateway: bool,
}

pub struct Backend {
    job: Handle,
    running: Option<Running>,
}

struct Running {
    settings: Settings,
    mesh: ManagedProcess,
    luminal: Option<ManagedProcess>,
    gateway: Option<ManagedProcess>,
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
        if process_already_running(&settings.cloudflared)
            .map_err(|_| "Cannot check for an existing cloudflared process.")?
        {
            return Err("This cloudflared is already running outside the launcher. Stop it in its original terminal before connecting here.".into());
        }
        if settings.ports().into_iter().any(listening) {
            return Err("A configured port is already in use. Stop the existing instance or resolve the port conflict before connecting here.".into());
        }
        if let Some(services) = &settings.additional {
            for (name, executable) in [
                ("LuminalShine", &services.luminal),
                ("Caddy", &services.gateway),
            ] {
                if process_already_running(executable).map_err(|error| {
                    format!("Cannot check for an existing {name} process. {error}")
                })? {
                    return Err(format!("{name} is already running outside the launcher."));
                }
            }
        }
        drop(Credential::read()?);
        let mesh = ManagedProcess::start(
            &settings.node,
            &settings.meshcentral,
            "node ./node_modules/meshcentral",
        )
        .map_err(|e| format!("MeshCentral could not start. {e}"))?;
        let luminal = settings
            .additional
            .as_ref()
            .map(|services| {
                start_configured_process(
                    &services.luminal,
                    &services.luminal_config,
                    "luminalshine",
                    "",
                )
            })
            .transpose()
            .map_err(|e| format!("LuminalShine could not start. {e}"))?;
        self.running = Some(Running {
            settings,
            mesh,
            luminal,
            gateway: None,
            tunnel: None,
            started: Instant::now(),
            connected_once: false,
        });
        Ok(())
    }

    pub fn active(&self) -> bool {
        self.running.is_some()
    }

    pub fn connected(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.connected_once)
    }

    pub fn poll(&mut self) -> Result<Readiness, String> {
        let Some(running) = self.running.as_mut() else {
            return Ok(Readiness::default());
        };
        if !running.mesh.alive() {
            return Err(
                "MeshCentral exited. Check the existing installation before retrying.".into(),
            );
        }
        let mesh_ready =
            listening(running.settings.browser_port) && listening(running.settings.agent_port);
        let mut status = Readiness {
            meshcentral: mesh_ready,
            ..Readiness::default()
        };
        if let Some(services) = &running.settings.additional {
            status.luminalshine = running.luminal.as_ref().is_some_and(ManagedProcess::alive)
                && listening(services.luminal_port);
            if mesh_ready && status.luminalshine && running.gateway.is_none() {
                running.gateway = Some(
                    start_configured_process(
                        &services.gateway,
                        &services.gateway_config,
                        "caddy run --config",
                        " --adapter caddyfile",
                    )
                    .map_err(|e| format!("The dashboard gateway could not start. {e}"))?,
                );
            }
            status.gateway = running.gateway.as_ref().is_some_and(ManagedProcess::alive)
                && listening(services.gateway_port);
        }
        let origins_ready = mesh_ready && (running.settings.additional.is_none() || status.gateway);
        if origins_ready && running.tunnel.is_none() {
            running.tunnel = Some(start_tunnel(&running.settings)?);
            running.started = Instant::now();
        }
        if let Some(tunnel) = running.tunnel.as_mut() {
            if !matches!(tunnel.try_wait(), Ok(None)) {
                return Err("cloudflared exited. Check the saved tunnel credential and the connector installation.".into());
            }
            status.cloudflared = tunnel_ready(running.settings.metrics_port);
        }
        running.connected_once |= origins_ready && status.cloudflared;
        if !running.connected_once && running.started.elapsed() > START_TIMEOUT {
            return Err("Startup timed out. Check the local services and tunnel connection before retrying.".into());
        }
        Ok(status)
    }

    pub fn disconnect(&mut self) -> bool {
        let Some(mut running) = self.running.take() else {
            return true;
        };
        if let Some(tunnel) = running.tunnel.as_mut() {
            let _ = tunnel.kill();
            let _ = tunnel.wait();
        }
        let processes = [&running.gateway, &running.luminal]
            .into_iter()
            .flatten()
            .chain([&running.mesh]);
        for process in processes.clone() {
            process.interrupt();
        }
        if self.wait_for_children_to_stop(Duration::from_secs(6)) {
            return true;
        }
        for process in processes {
            process.terminate();
        }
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
