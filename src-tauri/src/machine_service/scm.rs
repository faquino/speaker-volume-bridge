//! Machine-wide synchronization as a Windows service: `--service` hands the
//! process to the Service Control Manager, which runs the same core as
//! `--console` and stops it on STOP or PRESHUTDOWN.
use super::{EXIT_FAILURE, EXIT_OK, Lifecycle, run_core};
use std::{
    ffi::OsString,
    io,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::sync::{Notify, watch};
use windows_service::{
    define_windows_service,
    service::{
        PowerEventParam, ServiceAccess, ServiceControl, ServiceControlAccept, ServiceExitCode,
        ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

/// A panic anywhere in the service: the process ends without reporting a
/// stop, so the Service Control Manager restarts it.
const EXIT_PANIC: i32 = 70;
const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
/// Covers stopping the pipe (up to 2 s) and the workers (up to 4 s).
const STOP_HINT: Duration = Duration::from_secs(10);

static IDENTIFIER: OnceLock<String> = OnceLock::new();

/// One service per build identity, like the pipe: debug builds never replace
/// or talk to a release service.
pub fn service_name(identifier: &str) -> String {
    if cfg!(debug_assertions) {
        format!("{identifier}-dev")
    } else {
        identifier.to_owned()
    }
}

/// Blocks until the service stops. Fails at once when the Service Control
/// Manager did not start this process.
pub fn run(identifier: &str) -> i32 {
    let _ = IDENTIFIER.set(identifier.to_owned());
    match service_dispatcher::start(service_name(identifier), ffi_service_main) {
        Ok(()) => EXIT_OK,
        Err(error) => {
            // Started from a shell by mistake: say so there.
            super::console::attach_parent();
            eprintln!("--service only runs under the Service Control Manager ({error:?}).");
            EXIT_FAILURE
        }
    }
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_arguments: Vec<OsString>) {
    let Some(identifier) = IDENTIFIER.get() else {
        return;
    };
    // The log writer is asynchronous and `exit` does not wait for it, so the
    // panic is also written to its own file before the process ends.
    let panic_log = super::paths::ServicePaths::for_identifier(identifier)
        .ok()
        .map(|paths| paths.logs().join("panic.log"));
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "machine-wide synchronization panicked");
        if let Some(path) = &panic_log {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(file, "{} {info}", jiff::Timestamp::now());
            }
        }
        std::process::exit(EXIT_PANIC);
    }));
    let (stop, mut stopped) = watch::channel(false);
    let resume = Arc::new(Notify::new());
    let status: Arc<OnceLock<ServiceStatusHandle>> = Arc::default();
    let handler = {
        let status = Arc::clone(&status);
        let resume = Arc::clone(&resume);
        move |control| match control {
            ServiceControl::Stop | ServiceControl::Preshutdown => {
                // windows-service frees this handler once it returns from a
                // stop, so refuse any further control before returning.
                if let Some(handle) = status.get() {
                    let _ = handle.set_service_status(stop_pending(1));
                }
                stop.send_replace(true);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::PowerEvent(
                PowerEventParam::ResumeAutomatic | PowerEventParam::ResumeSuspend,
            ) => {
                resume.notify_one();
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::PowerEvent(_) | ServiceControl::Interrogate => {
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };
    let Ok(handle) = service_control_handler::register(service_name(identifier), handler) else {
        return;
    };
    let _ = status.set(handle);
    let _ = handle.set_service_status(service_status(
        ServiceState::StartPending,
        ServiceControlAccept::empty(),
        1,
        Duration::from_secs(10),
        ServiceExitCode::default(),
    ));
    let lifecycle = Lifecycle {
        service: true,
        running: Box::new(move || {
            let _ = handle.set_service_status(service_status(
                ServiceState::Running,
                ServiceControlAccept::STOP
                    | ServiceControlAccept::PRESHUTDOWN
                    | ServiceControlAccept::POWER_EVENT,
                0,
                Duration::ZERO,
                ServiceExitCode::default(),
            ));
        }),
        stopping: Box::new(move || {
            let _ = handle.set_service_status(stop_pending(2));
        }),
        resume: Some(resume),
    };
    let stop = async move {
        let _ = stopped.wait_for(|stop| *stop).await;
    };
    let code = tauri::async_runtime::block_on(run_core(identifier, stop, lifecycle));
    let exit_code = u32::try_from(code)
        .ok()
        .filter(|code| *code != 0)
        .map_or_else(ServiceExitCode::default, ServiceExitCode::ServiceSpecific);
    let _ = handle.set_service_status(service_status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        0,
        Duration::ZERO,
        exit_code,
    ));
}

fn stop_pending(checkpoint: u32) -> ServiceStatus {
    service_status(
        ServiceState::StopPending,
        ServiceControlAccept::empty(),
        checkpoint,
        STOP_HINT,
        ServiceExitCode::default(),
    )
}

fn service_status(
    current_state: ServiceState,
    controls_accepted: ServiceControlAccept,
    checkpoint: u32,
    wait_hint: Duration,
    exit_code: ServiceExitCode,
) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted,
        exit_code,
        checkpoint,
        wait_hint,
        process_id: None,
    }
}

/// What a tray client needs to know to trust the pipe it connected to.
#[derive(Debug, PartialEq, Eq)]
pub enum Installed {
    /// No service is installed: synchronization, if any, runs as `--console`.
    No,
    /// The service is installed but not running, so nothing it trusts serves
    /// the pipe.
    NotRunning,
    Running {
        process_id: u32,
    },
}

/// Reads the service's state with the rights every interactive user has.
pub fn installed(identifier: &str) -> io::Result<Installed> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(into_io)?;
    let service = match manager.open_service(service_name(identifier), ServiceAccess::QUERY_STATUS)
    {
        Ok(service) => service,
        Err(windows_service::Error::Winapi(error))
            if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST) =>
        {
            return Ok(Installed::No);
        }
        Err(error) => return Err(into_io(error)),
    };
    let status = service.query_status().map_err(into_io)?;
    Ok(match (status.current_state, status.process_id) {
        (ServiceState::Running, Some(process_id)) => Installed::Running { process_id },
        _ => Installed::NotRunning,
    })
}

pub fn into_io(error: windows_service::Error) -> io::Error {
    match error {
        windows_service::Error::Winapi(error) => error,
        other => io::Error::other(format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_builds_use_their_own_service() {
        assert_eq!(service_name("example.app"), "example.app-dev");
    }

    #[test]
    fn a_service_that_does_not_exist_is_reported_as_not_installed() {
        assert_eq!(
            installed("io.github.faquino.oasvolumebridge.not-installed").unwrap(),
            Installed::No
        );
    }

    #[test]
    fn stop_pending_accepts_no_further_controls() {
        let status = stop_pending(1);
        assert_eq!(status.current_state, ServiceState::StopPending);
        assert!(status.controls_accepted.is_empty());
        assert!(status.wait_hint >= Duration::from_secs(6));
    }
}
