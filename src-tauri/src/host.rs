//! What the synchronization runtime and the Night Mode worker need from the
//! process that hosts them. The desktop shell implements it for its Tauri app
//! handle; a host without Tauri can drive the same workers.
use crate::state::AppState;
use async_trait::async_trait;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

#[async_trait]
pub trait SyncHost: Clone + Send + Sync + 'static {
    /// Publishes a frontend event such as `runtime-status-changed`.
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()>;
    fn app_state(&self) -> &AppState;
    /// Mirrors the runtime snapshot into the tray, when the host has one.
    fn refresh_tray(&self);
    /// Re-reads the speaker settings shown in the tray, when the host has one.
    fn refresh_speaker_controls(&self);
    /// True while another Windows session owns the console (ADR 0901).
    fn session_paused(&self) -> bool;
    async fn notifications_permitted(&self, request: bool) -> bool;
    async fn notify(&self, title: &str, body: &str);
    /// A test host's stand-in for the platform output of each session.
    #[cfg(test)]
    fn local_audio_override(
        &self,
        _configuration: &crate::config::AppConfiguration,
    ) -> Option<
        Result<
            std::sync::Arc<dyn speaker_volume_bridge_platform_audio::SystemAudioController>,
            speaker_volume_bridge_platform_audio::PlatformAudioError,
        >,
    > {
        None
    }
}

/// Fork: shown when a tray client cannot reach machine-wide synchronization.
pub const SERVICE_UNAVAILABLE: &str = "Synchronization service unavailable";

/// Fork: ends `worker` once the host stops for good, even in the middle of a
/// speaker call, so a service stop does not wait for a slow speaker. The
/// worker checks the stop flag only between passes.
pub fn abort_on_stop<H: SyncHost>(app: H, mut worker: tauri::async_runtime::JoinHandle<()>) {
    tauri::async_runtime::spawn(async move {
        let stopped = async {
            let state = app.app_state();
            loop {
                // Created before the check, so a stop in between still wakes it.
                let stopping = state.stopping.notified();
                if state
                    .schedule_stopped
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    return;
                }
                stopping.await;
            }
        };
        tokio::select! {
            _ = &mut worker => {}
            () = stopped => worker.abort(),
        }
    });
}

/// Starts synchronization in this process, unless machine-wide
/// synchronization owns the speaker; the tray is then its client instead.
pub fn start_sync_workers(app: &AppHandle) {
    #[cfg(all(windows, feature = "machine-service"))]
    if crate::machine_service::client::start(app) {
        return;
    }
    #[cfg(windows)]
    crate::session_gate::install(app);
    app.app_state().start_runtime(app.clone());
    crate::night_schedule::start(app.clone());
}

fn client_mode<R: Runtime>(app: &AppHandle<R>) -> bool {
    #[cfg(all(windows, feature = "machine-service"))]
    return crate::machine_service::client::active(app);
    #[cfg(not(all(windows, feature = "machine-service")))]
    {
        let _ = app;
        false
    }
}

/// Wraps the generated command handler so a tray client forwards the
/// commands the service runs.
pub fn route<F>(generated: F) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static
where
    F: Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
{
    move |invoke| {
        #[cfg(all(windows, feature = "machine-service"))]
        let Some(invoke) = crate::machine_service::client::intercept(invoke) else {
            return true;
        };
        generated(invoke)
    }
}

/// The tray's Night schedule toggle.
pub async fn enable_night_schedule<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> Result<crate::state::UiSnapshot, String> {
    #[cfg(all(windows, feature = "machine-service"))]
    if client_mode(app) {
        return crate::machine_service::client::enable_night_schedule(app, enabled).await;
    }
    crate::commands::enable_night_schedule_on(app, enabled).await
}

/// The tray's speaker switches, after its own lock checks.
pub async fn set_speaker_setting<R: Runtime>(
    app: &AppHandle<R>,
    current: crate::config::AppConfiguration,
    setting: crate::runtime::SpeakerSetting,
    enabled: bool,
) -> Result<(), String> {
    #[cfg(all(windows, feature = "machine-service"))]
    if client_mode(app) {
        return crate::machine_service::client::set_speaker_setting(app, setting, enabled).await;
    }
    let _ = app;
    crate::runtime::set_speaker_setting(current, setting, enabled).await
}

/// The speaker settings the tray menu shows.
pub async fn speaker_settings<R: Runtime>(
    app: &AppHandle<R>,
    configuration: crate::config::AppConfiguration,
) -> crate::runtime::SpeakerSettings {
    #[cfg(all(windows, feature = "machine-service"))]
    if client_mode(app) {
        return crate::machine_service::client::speaker_settings(app).await;
    }
    let _ = app;
    crate::runtime::speaker_settings(configuration).await
}

#[async_trait]
impl<R: Runtime> SyncHost for AppHandle<R> {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()> {
        Emitter::emit(self, event, payload)
    }

    fn app_state(&self) -> &AppState {
        self.state::<AppState>().inner()
    }

    fn refresh_tray(&self) {
        crate::tray::refresh(self);
    }

    fn refresh_speaker_controls(&self) {
        crate::tray::refresh_speaker_controls(self);
    }

    fn session_paused(&self) -> bool {
        // A tray client never runs a runtime of its own.
        crate::session_gate::paused(self) || client_mode(self)
    }

    async fn notifications_permitted(&self, request: bool) -> bool {
        crate::schedule_notifications::permitted(self, request).await
    }

    async fn notify(&self, title: &str, body: &str) {
        crate::schedule_notifications::send(self, title, body).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{AppConfiguration, ConfigStore},
        state::UiStatus,
    };
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        time::Duration,
    };

    /// A host with no Tauri app, as a machine-wide service would be.
    #[derive(Clone)]
    struct HeadlessHost(Arc<Inner>);

    struct Inner {
        state: AppState,
        events: Mutex<Vec<(String, serde_json::Value)>>,
        tray_refreshes: AtomicU64,
        paused: AtomicBool,
    }

    impl HeadlessHost {
        fn new(configuration: AppConfiguration) -> Self {
            let (_, guard) = tracing_appender::non_blocking(std::io::sink());
            Self(Arc::new(Inner {
                state: AppState::new(
                    ConfigStore::new(std::env::temp_dir().join("unused-host-test-config.json")),
                    configuration,
                    guard,
                ),
                events: Mutex::default(),
                tray_refreshes: AtomicU64::new(0),
                paused: AtomicBool::new(false),
            }))
        }

        fn events(&self, name: &str) -> Vec<serde_json::Value> {
            self.0
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(event, _)| event == name)
                .map(|(_, payload)| payload.clone())
                .collect()
        }

        async fn wait_for(&self, name: &str) -> Vec<serde_json::Value> {
            eventually(|| !self.events(name).is_empty()).await;
            self.events(name)
        }
    }

    /// Polls for up to 5 s; the workers run on the shared Tauri runtime.
    async fn eventually(check: impl Fn() -> bool) {
        for _ in 0..50 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(check(), "condition not reached");
    }

    #[async_trait]
    impl SyncHost for HeadlessHost {
        fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()> {
            let payload = serde_json::to_value(payload)?;
            self.0
                .events
                .lock()
                .unwrap()
                .push((event.to_owned(), payload));
            Ok(())
        }

        fn app_state(&self) -> &AppState {
            &self.0.state
        }

        fn refresh_tray(&self) {
            self.0.tray_refreshes.fetch_add(1, Ordering::SeqCst);
        }

        fn refresh_speaker_controls(&self) {}

        fn session_paused(&self) -> bool {
            self.0.paused.load(Ordering::SeqCst)
        }

        async fn notifications_permitted(&self, _: bool) -> bool {
            false
        }

        async fn notify(&self, _: &str, _: &str) {}
    }

    #[tokio::test]
    async fn a_headless_host_runs_the_runtime_supervisor() {
        let host = HeadlessHost::new(AppConfiguration::default());
        host.app_state().start_runtime(host.clone());
        let published = host.wait_for("runtime-status-changed").await;
        assert_eq!(published[0]["status"], "configurationRequired");
        let snapshot = host.app_state().snapshot.lock().unwrap().clone();
        assert_eq!(snapshot.runtime_generation, 1);
        assert!(matches!(snapshot.status, UiStatus::ConfigurationRequired));
        // The tray refresh follows the event, possibly on another thread.
        eventually(|| host.0.tray_refreshes.load(Ordering::SeqCst) >= 1).await;
        host.app_state().stop_runtime();
    }

    #[test]
    fn a_paused_headless_host_does_not_start_a_generation() {
        let host = HeadlessHost::new(AppConfiguration::default());
        host.0.paused.store(true, Ordering::SeqCst);
        host.app_state().start_runtime(host.clone());
        assert_eq!(
            host.app_state().snapshot.lock().unwrap().runtime_generation,
            0
        );
        assert_eq!(host.events("runtime-status-changed").len(), 0);
    }

    #[tokio::test]
    async fn a_headless_host_runs_the_night_mode_worker() {
        let host = HeadlessHost::new(AppConfiguration::default());
        crate::night_schedule::start(host.clone());
        let published = host.wait_for("night-schedule-changed").await;
        // Neither message needs a speaker; the second one appears where the
        // system time zone cannot be resolved.
        let message = published[0]["message"].as_str().unwrap().to_owned();
        assert!(
            [
                "Select a compatible speaker.",
                "Computer time zone unavailable. Scheduling paused."
            ]
            .contains(&message.as_str()),
            "{message}"
        );
        assert_eq!(
            host.app_state().schedule_status.lock().unwrap().message,
            message
        );
        host.app_state().stop_runtime();
    }

    #[cfg(not(feature = "ui-demo"))]
    #[tokio::test]
    async fn a_stop_ends_the_night_mode_worker_in_the_middle_of_a_speaker_call() {
        if jiff::tz::TimeZone::try_system().is_err() {
            return; // The worker pauses before it reaches the speaker.
        }
        // A speaker that accepts the connection and never answers.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = silent.local_addr().unwrap();
        let accepted = Arc::new(tokio::sync::Notify::new());
        let reached = Arc::clone(&accepted);
        let held = tokio::spawn(async move {
            let mut connections = Vec::new();
            while let Ok((connection, _)) = silent.accept().await {
                connections.push(connection);
                reached.notify_one();
            }
        });
        let mut configuration = AppConfiguration {
            selected_sonos_id: Some("uuid:RINCON_TEST01400".into()),
            last_known_sonos_address: Some(format!("http://{address}/xml/device_description.xml")),
            ..AppConfiguration::default()
        };
        configuration.night_mode_schedule.enabled = true;
        let host = HeadlessHost::new(configuration);
        crate::night_schedule::start(host.clone());
        tokio::time::timeout(Duration::from_secs(5), accepted.notified())
            .await
            .expect("the worker never asked the speaker");

        host.app_state().stop_runtime();
        // The request would otherwise wait out its 3 s timeout, then discovery.
        let released = tokio::time::timeout(Duration::from_secs(1), async {
            while Arc::strong_count(&host.0) > 1 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        held.abort();
        assert!(released.is_ok(), "the worker still holds the host");
    }
}
