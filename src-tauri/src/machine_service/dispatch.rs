//! Runs a forwarded command in the service, after deciding whether the
//! client's session may make it. The command bodies are the desktop app's own
//! (`commands::*_on`), so the two cannot drift apart.
use super::{
    config::check,
    host_impl::ServiceHost,
    ipc::{Access, access, win32::NO_CONSOLE_SESSION},
};
use crate::{
    commands,
    config::{AppConfiguration, ScheduleNotifications},
    host::SyncHost,
    runtime::{self, SpeakerSetting},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

pub const READ_ONLY: &str =
    "Only the account using this computer's screen can change speaker settings.";
pub const STALE: &str = "Settings were changed from another account. Review them and try again.";

/// The Windows sessions a decision depends on.
#[derive(Clone, Copy, Debug)]
pub struct Caller {
    pub session: u32,
    pub console: u32,
}

impl Caller {
    fn at_console(self) -> bool {
        self.console != NO_CONSOLE_SESSION && self.session == self.console
    }
}

/// A request's result and, for a configuration change, the revision the
/// result reflects, so a client can send it back with its next change.
#[derive(Debug)]
pub struct Answer {
    pub value: Value,
    pub revision: Option<u64>,
}

pub async fn dispatch(
    host: &ServiceHost,
    caller: Caller,
    op: &str,
    args: Value,
    base_revision: Option<u64>,
) -> Result<Answer, String> {
    let Some(level) = access(op) else {
        return Err(format!("Unknown request {op}."));
    };
    if level != Access::Read && !caller.at_console() {
        return Err(READ_ONLY.into());
    }
    if level == Access::Read {
        return run(host, op, args).await.map(|value| Answer {
            value,
            revision: None,
        });
    }
    if level == Access::Act {
        let changed = SettingsChanged(host);
        let result = run(host, op, args).await;
        drop(changed);
        return result.map(|value| Answer {
            value,
            revision: None,
        });
    }
    let writes = host.writes().lock().await;
    if base_revision != Some(host.revision()) {
        return Err(STALE.into());
    }
    let changed = SettingsChanged(host);
    let result = run(host, op, args).await;
    drop(changed);
    host.publish_configuration();
    let revision = host.revision();
    drop(writes);
    result.map(|value| Answer {
        value,
        revision: Some(revision),
    })
}

/// Marks the cached speaker reading stale once a request that may have
/// changed the speaker ends, also when it is aborted part way, for example
/// because its client disconnected (ADR 0905).
struct SettingsChanged<'a>(&'a ServiceHost);

impl Drop for SettingsChanged<'_> {
    fn drop(&mut self) {
        self.0.speaker_settings_changed();
    }
}

fn arguments<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|error| format!("Invalid request: {error}"))
}

fn value(result: Result<impl serde::Serialize, String>) -> Result<Value, String> {
    result.and_then(|value| serde_json::to_value(value).map_err(|error| error.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Configuration {
    configuration: AppConfiguration,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Blocks {
    blocks: Vec<Vec<bool>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Enabled {
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Mode {
    mode: ScheduleNotifications,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Toggle {
    setting: SpeakerSetting,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Level {
    setting: SpeakerSetting,
    value: i8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

async fn run(host: &ServiceHost, op: &str, args: Value) -> Result<Value, String> {
    let state = host.app_state();
    match op {
        "save_configuration" => {
            let Configuration { configuration } = arguments(args)?;
            value(save_configuration(host, configuration).await)
        }
        "reset_configuration" => {
            arguments::<Nothing>(args)?;
            value(reset_configuration(host).await)
        }
        "save_night_schedule" => {
            let Blocks { blocks } = arguments(args)?;
            value(commands::save_night_schedule_on(host, blocks).await)
        }
        "enable_night_schedule" => {
            let Enabled { enabled } = arguments(args)?;
            value(commands::enable_night_schedule_on(host, enabled).await)
        }
        "set_schedule_notifications" => {
            let Mode { mode } = arguments(args)?;
            value(commands::set_schedule_notifications_on(host, mode).await)
        }
        "set_disable_loudness_during_night_schedule" => {
            let Enabled { enabled } = arguments(args)?;
            value(commands::set_disable_loudness_on(state, enabled).await)
        }
        "diagnostics" => {
            arguments::<Nothing>(args)?;
            value(commands::diagnostics_of(state).await)
        }
        "export_diagnostics" => {
            arguments::<Nothing>(args)?;
            value(commands::diagnostics_of(state).await.and_then(|report| {
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
            }))
        }
        "discover_sonos" => {
            arguments::<Nothing>(args)?;
            value(runtime::discover_available().await)
        }
        "list_audio_outputs" => {
            arguments::<Nothing>(args)?;
            value(runtime::available_audio_outputs())
        }
        "test_volume" => {
            arguments::<Nothing>(args)?;
            value(commands::test_volume_on(state).await)
        }
        "get_speaker_settings" => {
            arguments::<Nothing>(args)?;
            value(Ok::<_, String>(
                host.speaker_settings(|| commands::speaker_settings_of(state))
                    .await,
            ))
        }
        "set_speaker_setting" => {
            let Toggle { setting, enabled } = arguments(args)?;
            value(commands::set_speaker_setting_on(state, setting, enabled).await)
        }
        "set_speaker_level" => {
            let Level {
                setting,
                value: level,
            } = arguments(args)?;
            value(commands::set_speaker_level_on(state, setting, level).await)
        }
        "use_tv_audio" => {
            arguments::<Nothing>(args)?;
            value(commands::use_tv_audio_on(state).await)
        }
        _ => Err(format!("Unknown request {op}.")),
    }
}

/// The desktop save, with the machine rules on top: a speaker and a fixed
/// output stay mandatory, and starting at sign-in stays a per-account choice
/// the tray applies itself.
async fn save_configuration(
    host: &ServiceHost,
    mut configuration: AppConfiguration,
) -> Result<crate::state::UiSnapshot, String> {
    let current_start = host
        .app_state()
        .configuration
        .lock()
        .map_err(|_| "application configuration is unavailable".to_owned())?
        .start_at_login;
    configuration.start_at_login = current_start;
    check(&configuration).map_err(|error| error.to_string())?;
    let saved = commands::save_configuration_on(host, configuration, |_| Ok(())).await;
    if saved.is_ok() {
        tracing::info!("settings saved from a tray; synchronization restarted");
    }
    saved
}

/// Resetting keeps the speaker and the fixed output: without them the service
/// would not start again.
async fn reset_configuration(host: &ServiceHost) -> Result<crate::state::UiSnapshot, String> {
    let state = host.app_state();
    let gate = state.speaker_gate.lock().await;
    let current = state
        .configuration
        .lock()
        .map_err(|_| "application configuration is unavailable".to_owned())?
        .clone();
    crate::night_schedule::restore_owned_loudness(&current).await?;
    let configuration = AppConfiguration {
        selected_sonos_id: current.selected_sonos_id,
        last_known_sonos_address: current.last_known_sonos_address,
        follow_default_audio_device: false,
        fixed_audio_device_id: current.fixed_audio_device_id,
        ..AppConfiguration::default()
    };
    state
        .store
        .save(&configuration)
        .map_err(|error| error.to_string())?;
    state.replace_configuration(configuration);
    tracing::info!("settings reset; restarting synchronization");
    state.start_runtime(host.clone());
    drop(gate);
    commands::snapshot_of(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ConfigStore, machine_service::host_impl::tests::host_with_store};

    const CONSOLE: Caller = Caller {
        session: 1,
        console: 1,
    };

    fn service() -> (tempfile::TempDir, ServiceHost) {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let configuration = crate::machine_service::tests::service_configuration();
        store.save(&configuration).unwrap();
        (directory, host_with_store(configuration, store))
    }

    #[tokio::test]
    async fn background_sessions_may_read_but_not_act() {
        let (_directory, host) = service();
        let background = Caller {
            session: 2,
            console: 1,
        };
        let revision = host.revision();
        for (op, args) in [
            (
                "set_disable_loudness_during_night_schedule",
                serde_json::json!({ "enabled": true }),
            ),
            ("test_volume", serde_json::json!({})),
        ] {
            let error = dispatch(&host, background, op, args, Some(revision))
                .await
                .unwrap_err();
            assert_eq!(error, READ_ONLY, "{op}");
        }
        let no_console = Caller {
            session: 1,
            console: NO_CONSOLE_SESSION,
        };
        assert_eq!(
            dispatch(
                &host,
                no_console,
                "test_volume",
                serde_json::json!({}),
                None
            )
            .await
            .unwrap_err(),
            READ_ONLY
        );
        dispatch(
            &host,
            background,
            "list_audio_outputs",
            serde_json::json!({}),
            None,
        )
        .await
        .ok();
    }

    #[tokio::test]
    async fn a_configuration_change_needs_the_current_revision() {
        let (_directory, host) = service();
        let revision = host.revision();
        let args = serde_json::json!({ "enabled": true });
        let op = "set_disable_loudness_during_night_schedule";

        assert_eq!(
            dispatch(&host, CONSOLE, op, args.clone(), None)
                .await
                .unwrap_err(),
            STALE
        );
        assert_eq!(
            dispatch(&host, CONSOLE, op, args.clone(), Some(revision - 1))
                .await
                .unwrap_err(),
            STALE
        );
        dispatch(&host, CONSOLE, op, args.clone(), Some(revision))
            .await
            .unwrap();
        assert_eq!(host.revision(), revision + 1);
        // The same request again was made against the old revision.
        assert_eq!(
            dispatch(&host, CONSOLE, op, args, Some(revision))
                .await
                .unwrap_err(),
            STALE
        );
        assert!(
            host.app_state()
                .store
                .load_or_default()
                .unwrap()
                .disable_loudness_during_night_schedule
        );
    }

    #[tokio::test]
    async fn a_save_must_keep_a_fixed_output_and_never_starts_at_sign_in() {
        let (_directory, host) = service();
        let mut configuration = crate::machine_service::tests::service_configuration();
        configuration.follow_default_audio_device = true;
        let error = dispatch(
            &host,
            CONSOLE,
            "save_configuration",
            serde_json::json!({ "configuration": configuration }),
            Some(host.revision()),
        )
        .await
        .unwrap_err();
        assert!(error.contains("fixed output"), "{error}");

        let mut configuration = crate::machine_service::tests::service_configuration();
        configuration.start_at_login = true;
        configuration.synchronize_mute = false;
        dispatch(
            &host,
            CONSOLE,
            "save_configuration",
            serde_json::json!({ "configuration": configuration }),
            Some(host.revision()),
        )
        .await
        .unwrap();
        let saved = host.app_state().store.load_or_default().unwrap();
        assert!(!saved.synchronize_mute);
        assert!(!saved.start_at_login);
        host.app_state().stop_runtime();
    }

    #[tokio::test]
    async fn an_aborted_speaker_change_still_marks_the_reading_stale() {
        let (_directory, host) = service();
        let before = host.settings_generation();
        // The change waits for the speaker gate, held here, and its client
        // goes away meanwhile.
        let gate = host.app_state().speaker_gate.lock().await;
        let request = tokio::spawn({
            let host = host.clone();
            async move {
                dispatch(
                    &host,
                    CONSOLE,
                    "set_speaker_setting",
                    serde_json::json!({ "setting": "statusLight", "enabled": false }),
                    None,
                )
                .await
            }
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        drop(gate);
        assert!(host.settings_generation() > before);
    }

    #[tokio::test]
    async fn a_save_keeps_the_address_the_service_learned() {
        let (_directory, host) = service();
        let form = crate::machine_service::tests::service_configuration();
        // Since the form was drawn, the service found the speaker elsewhere.
        let learned = Some("http://192.168.1.77:1400/xml/device_description.xml".to_owned());
        host.app_state()
            .configuration
            .lock()
            .unwrap()
            .last_known_sonos_address
            .clone_from(&learned);
        let changed = AppConfiguration {
            synchronize_mute: !form.synchronize_mute,
            last_known_sonos_address: Some(
                "http://192.168.1.10:1400/xml/device_description.xml".into(),
            ),
            ..form
        };
        dispatch(
            &host,
            CONSOLE,
            "save_configuration",
            serde_json::json!({ "configuration": changed }),
            Some(host.revision()),
        )
        .await
        .unwrap();
        let saved = host.app_state().store.load_or_default().unwrap();
        assert_eq!(saved.synchronize_mute, changed.synchronize_mute);
        assert_eq!(saved.last_known_sonos_address, learned);
        host.app_state().stop_runtime();
    }

    #[tokio::test]
    async fn malformed_and_unknown_requests_are_refused() {
        let (_directory, host) = service();
        let current = host.revision();
        let revision = Some(current);
        for (op, args) in [
            (
                "set_disable_loudness_during_night_schedule",
                serde_json::json!({ "enabled": "yes" }),
            ),
            (
                "set_disable_loudness_during_night_schedule",
                serde_json::json!({ "enabled": true, "x": 1 }),
            ),
            ("get_update_status", serde_json::json!({})),
        ] {
            assert!(
                dispatch(&host, CONSOLE, op, args, revision).await.is_err(),
                "{op}"
            );
        }
        assert_eq!(host.revision(), current);
    }
}
