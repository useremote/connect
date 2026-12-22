//! Service lifecycle and authenticated health. No interactive desktop work runs in session zero.

use remote_uac_helper::{
    enrollment::Enrollment,
    health::Health,
    pipe::Pipe,
    protected_path::{Name, ProtectedDir},
};
use sha2::{Digest, Sha256};
use std::{
    env,
    error::Error,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_service::{
    define_windows_service,
    service::{
        Service, ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl,
        ServiceExitCode, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SHARING_VIOLATION,
};

pub const SERVICE_NAME: &str = "RemoteUacHelper";
const DISPLAY_NAME: &str = "Remote Windows Permission Helper";
const CONTROL_ACCESS: ServiceAccess = ServiceAccess::QUERY_CONFIG
    .union(ServiceAccess::QUERY_STATUS)
    .union(ServiceAccess::START)
    .union(ServiceAccess::STOP)
    .union(ServiceAccess::DELETE);
const WAIT: Duration = Duration::from_secs(15);

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn command() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [verb, device, pin, digest] if verb == "install" => install(device, pin, digest),
        [verb] if verb == "uninstall" => uninstall(),
        [verb] if verb == "run" => Ok(service_dispatcher::start(SERVICE_NAME, ffi_main)?),
        _ => Err(
            "expected install DEVICE SERVER_PUBLIC_KEY RELEASE_SHA256, uninstall, or run".into(),
        ),
    }
}

fn install(device: &OsStr, pin: &OsStr, digest: &OsStr) -> Result<()> {
    let device = device.to_str().ok_or("invalid device ID")?;
    if device.len() != 32
        || !device
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err("invalid device ID".into());
    }
    let pin = raw_key(pin)?;
    let digest = raw_key(digest)?;
    let enrollment = Enrollment::generate(device.as_bytes().try_into()?, pin)
        .map_err(|_| "cannot create helper enrollment")?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    if optional_service(&manager)?.is_some() {
        return Err("the helper service already exists".into());
    }
    let source = env::current_exe()?;
    let dir = ProtectedDir::create()?;
    let result = place_and_register(&dir, &manager, &source, digest, &enrollment);
    if let Err(error) = result {
        if let Err(rollback) = remove_files(dir) {
            return Err(format!("{error}. Installation cleanup failed: {rollback}").into());
        }
        return Err(error);
    }
    println!("{}", hex::encode(enrollment.public_key()));
    Ok(())
}

fn raw_key(value: &OsStr) -> Result<[u8; 32]> {
    let value = value.to_str().ok_or("invalid key or digest")?;
    let mut bytes = [0; 32];
    hex::decode_to_slice(value, &mut bytes)?;
    Ok(bytes)
}

fn place_and_register(
    dir: &ProtectedDir,
    manager: &ServiceManager,
    source: &Path,
    digest: [u8; 32],
    enrollment: &Enrollment,
) -> Result<()> {
    {
        let mut target = dir.create_file(Name::Executable)?;
        io::copy(&mut File::open(source)?, &mut target)?;
        target.sync_all()?;
    }
    // Keep the verified copy open without write/delete sharing until the install completes.
    let mut target = dir.read(Name::Executable)?;
    let mut hash = Sha256::new();
    io::copy(&mut target, &mut hash)?;
    if <[u8; 32]>::from(hash.finalize()) != digest {
        return Err("the protected helper copy does not match its release digest".into());
    }
    {
        let mut record = dir.create_file(Name::Enrollment)?;
        enrollment.write(&mut record)?;
        record.sync_all()?;
    }
    let config = ServiceInfo {
        name: SERVICE_NAME.into(),
        display_name: DISPLAY_NAME.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        // windows-service quotes the path in ImagePath. DIRECTORY_NAME contains spaces.
        executable_path: dir.path(Name::Executable),
        launch_arguments: vec!["run".into()],
        dependencies: Vec::new(),
        account_name: None,
        account_password: None,
    };
    let service = manager.create_service(&config, CONTROL_ACCESS)?;
    if let Err(error) = service
        .start::<&str>(&[])
        .map_err(|e| -> Box<dyn Error> { e.into() })
        .and_then(|()| wait_for_state(&service, ServiceState::Running))
    {
        stop(&service)?;
        service.delete()?;
        return Err(error);
    }
    Ok(())
}

fn uninstall() -> Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = optional_service(&manager)?;
    let dir = match ProtectedDir::open() {
        Ok(dir) => dir,
        Err(error) if service.is_none() && error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if let Some(service) = service {
        let config = service.query_config()?;
        let mut expected = OsString::from("\"");
        expected.push(dir.path(Name::Executable));
        expected.push("\" run");
        if config.executable_path.as_os_str() != expected
            || config.service_type != ServiceType::OWN_PROCESS
        {
            return Err(
                "the registered service configuration does not match Remote UAC Helper".into(),
            );
        }
        stop(&service)?;
        service.delete()?;
    }
    Ok(remove_files(dir)?)
}

fn remove_files(mut dir: ProtectedDir) -> io::Result<()> {
    // SCM can report Stopped just before the process releases its executable image. Retry only
    // OS sharing/access failures. A failed owner, link, or ACL check has no native error code.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match dir.remove() {
            Err(error)
                if Instant::now() < deadline
                    && matches!(
                        error.raw_os_error().map(|code| code as u32),
                        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
                    ) =>
            {
                thread::sleep(Duration::from_millis(100));
                dir = ProtectedDir::open()?;
            }
            result => return result,
        }
    }
}

fn optional_service(manager: &ServiceManager) -> Result<Option<Service>> {
    match manager.open_service(SERVICE_NAME, CONTROL_ACCESS) {
        Ok(service) => Ok(Some(service)),
        Err(windows_service::Error::Winapi(error))
            if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) =>
        {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

fn stop(service: &Service) -> Result<()> {
    match service.query_status()?.current_state {
        ServiceState::Stopped => return Ok(()),
        ServiceState::StopPending => {}
        _ => {
            service.stop()?;
        }
    }
    wait_for_state(service, ServiceState::Stopped)
}

fn wait_for_state(service: &Service, goal: ServiceState) -> Result<()> {
    let start = Instant::now();
    while start.elapsed() < WAIT {
        let status = service.query_status()?;
        if status.current_state == goal {
            return Ok(());
        }
        if status.current_state == ServiceState::Stopped {
            return Err("helper service stopped during startup".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("timed out waiting for helper service".into())
}

define_windows_service!(ffi_main, service_main);

fn service_main(_args: Vec<OsString>) {
    let (stop_tx, stop_rx) = mpsc::channel();
    let handler = service_control_handler::register(SERVICE_NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    });
    let Ok(handler) = handler else { return };
    let serve = || -> Result<()> {
        handler.set_service_status(ServiceStatus {
            checkpoint: 1,
            wait_hint: WAIT,
            ..status(ServiceState::StartPending, ServiceControlAccept::empty(), 0)
        })?;
        let dir = ProtectedDir::open()?;
        let _executable = dir.read(Name::Executable)?;
        if fs::canonicalize(env::current_exe()?)? != fs::canonicalize(dir.path(Name::Executable))? {
            return Err("helper is not running from its protected installation".into());
        }
        let enrollment = Enrollment::read(dir.read(Name::Enrollment)?)?;
        let peer = enrollment.peer().map_err(|_| "invalid helper enrollment")?;
        handler.set_service_status(status(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            0,
        ))?;
        let started = Instant::now();
        let mut retry_at = started;
        let mut pipe = None;
        let mut health = Health::new(&peer);
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            stop_rx.recv_timeout(Duration::from_millis(50))
        {
            if pipe.is_none() && Instant::now() >= retry_at {
                pipe = Pipe::for_active_console().ok();
                retry_at = Instant::now() + Duration::from_millis(250);
            }
            let Some(pipe_server) = pipe.as_mut() else {
                continue;
            };
            let now = started.elapsed().as_millis() as u64;
            match pipe_server.poll(now) {
                Ok(Some(frame)) => {
                    let result = health.reply(frame, now);
                    if !result.is_ok_and(|response| pipe_server.send(&response).is_ok()) {
                        pipe_server.disconnect();
                        health = Health::new(&peer);
                    }
                }
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    pipe = None;
                    health = Health::new(&peer);
                }
                Err(_) => {
                    pipe_server.disconnect();
                    health = Health::new(&peer);
                }
            }
        }
        Ok(())
    };
    let exit = u32::from(serve().is_err());
    let _ = handler.set_service_status(status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        exit,
    ));
}

fn status(state: ServiceState, controls: ServiceControlAccept, exit: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: controls,
        exit_code: ServiceExitCode::Win32(exit),
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    }
}
