//! `--install-service`, `--stop-service` and `--uninstall-service`: what the
//! per-machine installer runs, elevated, to manage the service.
use super::{
    EXIT_FAILURE, EXIT_OK, import,
    paths::{ServicePaths, user_config},
    scm::{into_io, service_name},
    setup,
};
use std::{
    ffi::OsString,
    io,
    path::Path,
    time::{Duration, Instant},
};
use windows_service::{
    service::{
        Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceDependency,
        ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceInfo, ServiceStartType, ServiceState, ServiceType,
    },
    service_manager::{ServiceManager, ServiceManagerAccess},
};

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SERVICE_ALREADY_RUNNING: i32 = 1056;
const ERROR_SERVICE_CANNOT_ACCEPT_CTRL: i32 = 1061;
const ERROR_SERVICE_NOT_ACTIVE: i32 = 1062;
const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
const ERROR_SERVICE_MARKED_FOR_DELETE: i32 = 1072;
const ERROR_SERVICE_EXISTS: i32 = 1073;
const WAIT: Duration = Duration::from_secs(30);
const ACCOUNT: &str = r"NT AUTHORITY\LocalService";
const DESCRIPTION: &str =
    "Keeps the Sonos speaker volume in sync with this computer's audio output for every account.";

/// Installs or updates the service, then starts it and waits until it runs.
pub fn install(identifier: &str, product_name: &str) -> i32 {
    match install_and_start(identifier, product_name) {
        Ok(()) => {
            println!("{} is running.", service_name(identifier));
            EXIT_OK
        }
        Err(error) => report(&error),
    }
}

pub fn stop(identifier: &str) -> i32 {
    match open(
        identifier,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP,
    ) {
        Ok(Some(service)) => match stop_and_wait(&service) {
            Ok(()) => EXIT_OK,
            Err(error) => report(&error),
        },
        Ok(None) => EXIT_OK,
        Err(error) => report(&error),
    }
}

/// Removes the service, its firewall rule and the client-mode switch. The
/// machine configuration and logs stay.
pub fn uninstall(identifier: &str, product_name: &str) -> i32 {
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE;
    let result = open(identifier, access).and_then(|service| {
        let Some(service) = service else {
            return Ok(());
        };
        // Delete even if the stop failed: a leftover automatic service would
        // start an executable that is about to be removed.
        let stopped = stop_and_wait(&service);
        match service.delete() {
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error() == Some(ERROR_SERVICE_MARKED_FOR_DELETE) => {}
            other => other.map_err(into_io)?,
        }
        stopped
    });
    setup::remove_firewall_rule(product_name);
    let result = result.and(setup::set_machine_sync(identifier, false));
    match result {
        Ok(()) => EXIT_OK,
        Err(error) => report(&error),
    }
}

fn report(error: &io::Error) -> i32 {
    if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
        eprintln!("Managing the service needs an elevated (administrator) prompt.");
    } else {
        eprintln!("{error}");
    }
    EXIT_FAILURE
}

fn manager(access: ServiceManagerAccess) -> io::Result<ServiceManager> {
    ServiceManager::local_computer(None::<&str>, access).map_err(into_io)
}

fn open(identifier: &str, access: ServiceAccess) -> io::Result<Option<Service>> {
    match manager(ServiceManagerAccess::CONNECT)?.open_service(service_name(identifier), access) {
        Ok(service) => Ok(Some(service)),
        Err(windows_service::Error::Winapi(error))
            if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST) =>
        {
            Ok(None)
        }
        Err(error) => Err(into_io(error)),
    }
}

fn install_and_start(identifier: &str, product_name: &str) -> io::Result<()> {
    // The path the service manager runs, with links resolved, so the check
    // below applies to the same path.
    let executable = dunce::canonicalize(std::env::current_exe()?)?;
    // The service account runs whatever is at this path; only Program Files
    // keeps standard users from replacing it.
    if !cfg!(debug_assertions) && !under_program_files(&executable) {
        return Err(io::Error::other(format!(
            "The service can only run from Program Files, not {}.",
            executable.display()
        )));
    }
    let paths = ServicePaths::for_identifier(identifier).map_err(io::Error::other)?;
    setup::prepare_data_folder(&paths)?;
    import_desktop_settings(identifier, &paths);
    let info = ServiceInfo {
        name: OsString::from(service_name(identifier)),
        display_name: OsString::from(product_name),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: executable.clone(),
        launch_arguments: vec![OsString::from("--service")],
        // Audiosrv depends on AudioEndpointBuilder itself.
        dependencies: vec![ServiceDependency::Service(OsString::from("Audiosrv"))],
        account_name: Some(OsString::from(ACCOUNT)),
        account_password: None,
    };
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::CHANGE_CONFIG;
    let service = create_or_update(&info, access)?;
    service.set_description(DESCRIPTION).map_err(into_io)?;
    // Only a crash restarts it: a configuration it refuses would otherwise
    // restart in a loop.
    service
        .update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_hours(24)),
            reboot_msg: None,
            command: None,
            actions: Some(
                [5, 30, 60]
                    .into_iter()
                    .map(|seconds| ServiceAction {
                        action_type: ServiceActionType::Restart,
                        delay: Duration::from_secs(seconds),
                    })
                    .collect(),
            ),
        })
        .map_err(into_io)?;
    service
        .set_preshutdown_timeout(Duration::from_secs(15))
        .map_err(into_io)?;
    // Without the rule the 5 s polling still synchronizes; say so, go on.
    if let Err(error) = setup::allow_through_firewall(&executable, product_name) {
        eprintln!("Warning: {error}");
    }
    if let Err(error) = start_and_wait(&service) {
        // Trays fall back to synchronizing on their own rather than waiting
        // for a service that does not run.
        let _ = setup::set_machine_sync(identifier, false);
        return Err(error);
    }
    // Only now can trays rely on the service.
    setup::set_machine_sync(identifier, true)
}

/// Starts from the installing account's desktop settings when there is no
/// machine configuration yet; without them the service starts unconfigured.
fn import_desktop_settings(identifier: &str, paths: &ServicePaths) {
    if paths.config().exists() {
        return;
    }
    let Some(source) = user_config(identifier).filter(|source| source.exists()) else {
        return;
    };
    match import(&source, paths, false) {
        Ok(()) => println!("Imported this account's desktop settings."),
        Err(error) => println!("Not importing this account's desktop settings: {error}"),
    }
}

fn create_or_update(info: &ServiceInfo, access: ServiceAccess) -> io::Result<Service> {
    let manager = manager(ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE)?;
    let deadline = Instant::now() + WAIT;
    loop {
        match manager.create_service(info, access) {
            Ok(service) => return Ok(service),
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error() == Some(ERROR_SERVICE_EXISTS) =>
            {
                let service = manager.open_service(&info.name, access).map_err(into_io)?;
                service.change_config(info).map_err(into_io)?;
                return Ok(service);
            }
            // A previous uninstall is still releasing the old entry.
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error() == Some(ERROR_SERVICE_MARKED_FOR_DELETE)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(error) => return Err(into_io(error)),
        }
    }
}

fn start_and_wait(service: &Service) -> io::Result<()> {
    if service.query_status().map_err(into_io)?.current_state != ServiceState::Running {
        match service.start::<OsString>(&[]) {
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error() == Some(ERROR_SERVICE_ALREADY_RUNNING) => {}
            other => other.map_err(into_io)?,
        }
    }
    let deadline = Instant::now() + WAIT;
    loop {
        let status = service.query_status().map_err(into_io)?;
        match status.current_state {
            ServiceState::Running => return Ok(()),
            ServiceState::Stopped => {
                let code = match status.exit_code {
                    ServiceExitCode::ServiceSpecific(code) | ServiceExitCode::Win32(code) => code,
                };
                return Err(io::Error::other(format!(
                    "The service stopped while starting (exit code {code}); see its log under ProgramData."
                )));
            }
            _ if Instant::now() >= deadline => {
                return Err(io::Error::other("The service did not start in time."));
            }
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// Stops the service and waits for it. One that is still starting refuses a
/// stop until it runs, and one already stopping only needs waiting for.
fn stop_and_wait(service: &Service) -> io::Result<()> {
    let deadline = Instant::now() + WAIT;
    loop {
        match service.query_status().map_err(into_io)?.current_state {
            ServiceState::Stopped => return Ok(()),
            ServiceState::Running | ServiceState::Paused => match service.stop() {
                Err(windows_service::Error::Winapi(error))
                    if matches!(
                        error.raw_os_error(),
                        Some(ERROR_SERVICE_NOT_ACTIVE | ERROR_SERVICE_CANNOT_ACCEPT_CTRL)
                    ) => {}
                other => {
                    other.map_err(into_io)?;
                }
            },
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("The service did not stop in time."));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Whether `path` is inside Program Files, compared without regard to case
/// and after resolving `..` and links.
fn under_program_files(path: &Path) -> bool {
    ["ProgramFiles", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .filter_map(|root| dunce::canonicalize(root).ok())
        .any(|root| is_inside(path, &root))
}

fn is_inside(path: &Path, root: &Path) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    let root = root.to_string_lossy().to_lowercase();
    let root = root.trim_end_matches('\\');
    path.strip_prefix(root)
        .is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_folder_count() {
        let root = Path::new(r"C:\Program Files");
        assert!(is_inside(
            Path::new(r"C:\Program Files\OAS Volume Bridge\a.exe"),
            root
        ));
        assert!(is_inside(
            Path::new(r"c:\program files\x\a.exe"),
            Path::new(r"C:\Program Files\")
        ));
        assert!(!is_inside(Path::new(r"C:\Program Files Evil\a.exe"), root));
        assert!(!is_inside(
            Path::new(r"C:\Users\a\AppData\Local\a.exe"),
            root
        ));
        assert!(!is_inside(root, root));
    }

    #[test]
    fn a_missing_service_needs_nothing_to_stop() {
        assert!(
            open(
                "io.github.faquino.oasvolumebridge.not-installed",
                ServiceAccess::QUERY_STATUS
            )
            .unwrap()
            .is_none()
        );
    }
}
