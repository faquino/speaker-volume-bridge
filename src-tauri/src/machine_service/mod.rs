//! Machine-wide synchronization for Windows: the same executable runs without
//! a window or tray, reads one configuration under `%ProgramData%`, and owns
//! the speaker for every account on the computer. Fork-owned; see
//! `docs/fork/windows-machine-service.md`.
pub mod client;
mod config;
mod console;
mod dispatch;
mod host_impl;
mod ipc;
mod lock;
mod paths;
mod server;

use crate::{
    config::{AppConfiguration, ConfigStore},
    host::SyncHost,
    logging, night_schedule,
    state::AppState,
};
use config::ServiceConfigError;
use host_impl::ServiceHost;
use lock::{LockError, OwnerLock};
use paths::ServicePaths;
use std::{ffi::OsString, path::PathBuf, time::Duration};

const EXIT_OK: i32 = 0;
const EXIT_FAILURE: i32 = 1;
const EXIT_USAGE: i32 = 2;
const EXIT_CONFIGURATION: i32 = 3;
const EXIT_BUSY: i32 = 4;

/// Leaves room for an in-flight Night Mode request (3 s Sonos timeout) and
/// stays inside the roughly 5 s Windows allows after a console close event.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(4);

const USAGE: &str = "usage: --console | --import-config [--from <config.json>] [--force]";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Console,
    ImportConfig { from: Option<PathBuf>, force: bool },
}

/// Runs a machine-service command when the arguments ask for one, and returns
/// its exit code. `None` means the desktop app should start as usual.
pub fn run_from_args(identifier: &str) -> Option<i32> {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let command = parse(&arguments)?;
    console::attach_parent();
    Some(match command {
        Ok(Command::Console) => run_console(identifier),
        Ok(Command::ImportConfig { from, force }) => import_config(identifier, from, force),
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            EXIT_USAGE
        }
    })
}

fn parse(arguments: &[OsString]) -> Option<Result<Command, String>> {
    let (first, rest) = arguments.split_first()?;
    match first.to_str()? {
        "--console" => Some(if rest.is_empty() {
            Ok(Command::Console)
        } else {
            Err("--console takes no arguments".into())
        }),
        "--import-config" => Some(parse_import(rest)),
        _ => None,
    }
}

fn parse_import(arguments: &[OsString]) -> Result<Command, String> {
    let mut from = None;
    let mut force = false;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--force") => force = true,
            Some("--from") if from.is_none() => {
                let path = arguments.next().ok_or("--from needs a path")?;
                from = Some(PathBuf::from(path));
            }
            _ => {
                return Err(format!(
                    "unexpected argument {}",
                    argument.to_string_lossy()
                ));
            }
        }
    }
    Ok(Command::ImportConfig { from, force })
}

fn run_console(identifier: &str) -> i32 {
    tauri::async_runtime::block_on(console_main(identifier))
}

async fn console_main(identifier: &str) -> i32 {
    // Listen first: an early Ctrl+C is then held until startup finishes, and
    // a second one during the stop wait does not end the process.
    let mut signals = console::Signals::listen();
    let paths = match ServicePaths::for_identifier(identifier) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_FAILURE;
        }
    };
    let owned = take_ownership(&paths);
    let level = owned.as_ref().map_or_else(
        |_| crate::config::LogLevel::default(),
        |owned| owned.configuration.log_level,
    );
    // Log before reporting a failure, so a run without a console leaves a trace.
    let guard = match logging::initialize(&paths.logs(), level) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!(
                "Unable to open the log folder {}: {error}",
                paths.logs().display()
            );
            return EXIT_FAILURE;
        }
    };
    let Owned {
        lock,
        configuration,
    } = match owned {
        Ok(owned) => owned,
        Err(error) => {
            tracing::error!(%error, "machine-wide synchronization not started");
            eprintln!("{error}");
            return match error {
                StartError::Busy => EXIT_BUSY,
                StartError::Configuration(_) => EXIT_CONFIGURATION,
                StartError::Lock(_) => EXIT_FAILURE,
            };
        }
    };
    tracing::info!("machine-wide synchronization starting in console mode");
    if !config::fixed_output_present(&configuration) {
        tracing::warn!("fixed output is not connected; synchronization retries until it is");
    }
    // This function keeps the real log guard, so it is flushed even if a
    // worker outlives the stop wait and keeps the host alive.
    let (_, unused_guard) = tracing_appender::non_blocking(std::io::sink());
    let host = ServiceHost::new(AppState::new(
        ConfigStore::new(paths.config()),
        configuration,
        unused_guard,
    ));
    // Claim the pipe before synchronizing: without it no tray could follow.
    let listener = match server::Listener::bind(ipc::pipe_name(identifier)) {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!(%error, "unable to open the tray pipe");
            eprintln!("Unable to open the tray pipe: {error}");
            return EXIT_FAILURE;
        }
    };
    let serving =
        tauri::async_runtime::spawn(listener.serve(host.clone(), ipc::win32::console_session));
    host.app_state().start_runtime(host.clone());
    night_schedule::start(host.clone());
    eprintln!(
        "Synchronizing. Logs: {}. Press Ctrl+C to stop.",
        paths.logs().display()
    );
    signals.first().await;
    tracing::info!("stopping machine-wide synchronization");
    host.begin_shutdown();
    let mut serving = serving;
    if tokio::time::timeout(Duration::from_secs(2), &mut serving)
        .await
        .is_err()
    {
        serving.abort();
    }
    host.app_state().stop_runtime();
    if !host.stopped(SHUTDOWN_TIMEOUT).await {
        tracing::warn!("synchronization workers did not stop in time");
    }
    tracing::info!("machine-wide synchronization stopped");
    drop(host);
    // Flush the log while this process still owns the configuration.
    drop(guard);
    drop(lock);
    drop(signals);
    EXIT_OK
}

struct Owned {
    lock: OwnerLock,
    configuration: AppConfiguration,
}

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("{}", LockError::Busy)]
    Busy,
    #[error("Unable to open the owner lock: {0}")]
    Lock(std::io::Error),
    #[error("{0}")]
    Configuration(#[from] ServiceConfigError),
}

/// Takes the owner lock, then reads the configuration under it, so an import
/// cannot land between the read and the start.
fn take_ownership(paths: &ServicePaths) -> Result<Owned, StartError> {
    let lock = OwnerLock::acquire(&paths.lock()).map_err(|error| match error {
        LockError::Busy => StartError::Busy,
        LockError::Io(error) => StartError::Lock(error),
    })?;
    let configuration = config::load(&paths.config())?;
    Ok(Owned {
        lock,
        configuration,
    })
}

fn import_config(identifier: &str, from: Option<PathBuf>, force: bool) -> i32 {
    let Some(source) = from.or_else(|| paths::user_config(identifier)) else {
        eprintln!("Unable to find this account's configuration; pass --from <config.json>.");
        return EXIT_USAGE;
    };
    let paths = match ServicePaths::for_identifier(identifier) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("{message}");
            return EXIT_FAILURE;
        }
    };
    match import(&source, &paths, force) {
        Ok(()) => {
            println!(
                "Imported {} into {}",
                source.display(),
                paths.config().display()
            );
            EXIT_OK
        }
        Err(error) => {
            eprintln!("{error}");
            match error {
                ImportError::Busy => EXIT_BUSY,
                ImportError::Source(_) | ImportError::NoSource(_) | ImportError::Exists(_) => {
                    EXIT_CONFIGURATION
                }
                ImportError::Write(_) => EXIT_FAILURE,
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum ImportError {
    #[error("{0}")]
    Source(#[from] ServiceConfigError),
    #[error(
        "No desktop settings for this account at {}. Choose a speaker and a fixed output in Settings, or pass --from <config.json>.",
        .0.display()
    )]
    NoSource(PathBuf),
    #[error("Stop machine-wide synchronization before importing a configuration.")]
    Busy,
    #[error("{} already exists; pass --force to replace it.", .0.display())]
    Exists(PathBuf),
    #[error("Unable to write the machine-wide configuration: {0}")]
    Write(String),
}

fn import(source: &std::path::Path, paths: &ServicePaths, force: bool) -> Result<(), ImportError> {
    let mut configuration = config::load(source).map_err(|error| match error {
        ServiceConfigError::Missing(_) => ImportError::NoSource(source.to_path_buf()),
        error => error.into(),
    })?;
    // Signing in is per account; the machine-wide copy never starts a tray.
    configuration.start_at_login = false;
    // A Loudness restore owed by the desktop app stays with the desktop copy;
    // the machine copy claims its own on its next scheduled window.
    configuration.night_schedule_loudness_restore_speaker_id = None;
    let _lock = OwnerLock::acquire(&paths.lock()).map_err(|error| match error {
        LockError::Busy => ImportError::Busy,
        LockError::Io(error) => ImportError::Write(error.to_string()),
    })?;
    let destination = paths.config();
    if destination.exists() && !force {
        return Err(ImportError::Exists(destination));
    }
    ConfigStore::new(destination)
        .save(&configuration)
        .map_err(|error| ImportError::Write(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    pub(super) fn service_configuration() -> AppConfiguration {
        AppConfiguration {
            selected_sonos_id: Some("uuid:RINCON_TEST01400".into()),
            follow_default_audio_device: false,
            fixed_audio_device_id: Some("{0.0.0.00000000}.{test}".into()),
            ..AppConfiguration::default()
        }
    }

    #[test]
    fn only_machine_service_arguments_are_claimed() {
        assert_eq!(parse(&args(&[])), None);
        assert_eq!(parse(&args(&["--autostart"])), None);
        assert_eq!(parse(&args(&["--console"])), Some(Ok(Command::Console)));
        assert!(matches!(parse(&args(&["--console", "x"])), Some(Err(_))));
    }

    #[test]
    fn import_arguments_are_parsed() {
        assert_eq!(
            parse(&args(&["--import-config"])),
            Some(Ok(Command::ImportConfig {
                from: None,
                force: false
            }))
        );
        assert_eq!(
            parse(&args(&["--import-config", "--force", "--from", "c.json"])),
            Some(Ok(Command::ImportConfig {
                from: Some("c.json".into()),
                force: true
            }))
        );
        for bad in [
            &["--import-config", "--from"][..],
            &["--import-config", "--from", "a", "--from", "b"],
            &["--import-config", "--unknown"],
        ] {
            assert!(matches!(parse(&args(bad)), Some(Err(_))), "{bad:?}");
        }
    }

    #[test]
    fn import_copies_a_fixed_output_configuration_without_login_start() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("user.json");
        let mut configuration = service_configuration();
        configuration.start_at_login = true;
        configuration.night_schedule_loudness_restore_speaker_id =
            configuration.selected_sonos_id.clone();
        ConfigStore::new(source.clone())
            .save(&configuration)
            .unwrap();
        let paths = ServicePaths::new(directory.path().join("machine"));

        import(&source, &paths, false).unwrap();

        let imported = config::load(&paths.config()).unwrap();
        assert!(!imported.start_at_login);
        assert_eq!(imported.night_schedule_loudness_restore_speaker_id, None);
        assert_eq!(
            imported.fixed_audio_device_id,
            configuration.fixed_audio_device_id
        );
        assert!(matches!(
            import(&source, &paths, false),
            Err(ImportError::Exists(_))
        ));
        import(&source, &paths, true).unwrap();
    }

    #[test]
    fn import_rejects_a_follow_default_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("user.json");
        ConfigStore::new(source.clone())
            .save(&AppConfiguration {
                selected_sonos_id: Some("uuid:RINCON_TEST01400".into()),
                ..AppConfiguration::default()
            })
            .unwrap();
        let paths = ServicePaths::new(directory.path().join("machine"));

        assert!(matches!(
            import(&source, &paths, false),
            Err(ImportError::Source(ServiceConfigError::NoFixedOutput))
        ));
        assert!(!paths.config().exists());
    }

    #[test]
    fn a_missing_source_points_at_settings_not_at_import() {
        let directory = tempfile::tempdir().unwrap();
        let paths = ServicePaths::new(directory.path().join("machine"));
        let error = import(&directory.path().join("absent.json"), &paths, false).unwrap_err();
        assert!(matches!(error, ImportError::NoSource(_)));
        assert!(!error.to_string().contains("--import-config"));
    }

    #[test]
    fn ownership_is_taken_before_the_configuration_is_read() {
        let directory = tempfile::tempdir().unwrap();
        let paths = ServicePaths::new(directory.path().to_path_buf());
        let other = OwnerLock::acquire(&paths.lock()).unwrap();
        // No configuration exists yet: a read before the lock would report it
        // missing instead of busy.
        assert!(matches!(take_ownership(&paths), Err(StartError::Busy)));
        drop(other);

        ConfigStore::new(paths.config())
            .save(&service_configuration())
            .unwrap();
        let owned = take_ownership(&paths).unwrap();
        assert!(matches!(
            OwnerLock::acquire(&paths.lock()),
            Err(LockError::Busy)
        ));
        drop(owned);
    }

    #[test]
    fn import_waits_for_a_running_owner() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("user.json");
        ConfigStore::new(source.clone())
            .save(&service_configuration())
            .unwrap();
        let paths = ServicePaths::new(directory.path().join("machine"));
        let _owner = OwnerLock::acquire(&paths.lock()).unwrap();

        assert!(matches!(
            import(&source, &paths, false),
            Err(ImportError::Busy)
        ));
    }
}
