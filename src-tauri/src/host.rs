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
        crate::session_gate::paused(self)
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
        assert!(host.events("runtime-status-changed").is_empty());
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
}
