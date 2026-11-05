use crate::{host::SyncHost, state::AppState};
use async_trait::async_trait;
use serde::Serialize;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The machine-wide host: no tray, no toasts, no session gate. Synchronizing
/// for every account is the point, so it never pauses for a session switch.
#[derive(Clone)]
pub struct ServiceHost(Arc<Inner>);

struct Inner {
    state: AppState,
    last_status: Mutex<Option<String>>,
}

impl ServiceHost {
    pub fn new(state: AppState) -> Self {
        Self(Arc::new(Inner {
            state,
            last_status: Mutex::default(),
        }))
    }

    /// Waits until the runtime supervisor and the Night Mode worker, the only
    /// other holders of this host, have returned after `stop_runtime`.
    pub async fn stopped(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Arc::strong_count(&self.0) > 1 {
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }

    /// Logs status transitions only. The snapshot also carries the
    /// configuration (device and speaker identifiers), which stays out of logs.
    fn record_status(&self, payload: &serde_json::Value) {
        let Some(status) = payload.get("status").and_then(serde_json::Value::as_str) else {
            return;
        };
        let Ok(mut last) = self.0.last_status.lock() else {
            return;
        };
        if last.as_deref() != Some(status) {
            tracing::info!(status, "synchronization status changed");
            *last = Some(status.to_owned());
        }
    }
}

#[async_trait]
impl SyncHost for ServiceHost {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()> {
        if event == "runtime-status-changed" {
            self.record_status(&serde_json::to_value(payload)?);
        }
        Ok(())
    }

    fn app_state(&self) -> &AppState {
        &self.0.state
    }

    fn refresh_tray(&self) {}

    fn refresh_speaker_controls(&self) {}

    fn session_paused(&self) -> bool {
        false
    }

    async fn notifications_permitted(&self, _: bool) -> bool {
        false
    }

    async fn notify(&self, _: &str, _: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{AppConfiguration, ConfigStore},
        night_schedule,
    };

    fn host(configuration: AppConfiguration) -> ServiceHost {
        let (_, guard) = tracing_appender::non_blocking(std::io::sink());
        ServiceHost::new(AppState::new(
            ConfigStore::new(std::env::temp_dir().join("unused-service-host-config.json")),
            configuration,
            guard,
        ))
    }

    #[tokio::test]
    async fn stopping_waits_for_both_workers() {
        let host = host(AppConfiguration::default());
        host.app_state().start_runtime(host.clone());
        night_schedule::start(host.clone());
        assert!(Arc::strong_count(&host.0) > 1);

        host.app_state().stop_runtime();

        assert!(host.stopped(Duration::from_secs(4)).await);
        assert_eq!(Arc::strong_count(&host.0), 1);
    }

    #[tokio::test]
    async fn a_running_worker_is_not_reported_as_stopped() {
        let host = host(AppConfiguration::default());
        night_schedule::start(host.clone());
        assert!(!host.stopped(Duration::from_millis(200)).await);
        host.app_state().stop_runtime();
        assert!(host.stopped(Duration::from_secs(4)).await);
    }

    #[test]
    fn the_service_is_never_session_paused() {
        let host = host(AppConfiguration::default());
        assert!(!host.session_paused());
    }

    #[test]
    fn only_status_transitions_are_recorded() {
        let host = host(AppConfiguration::default());
        let connecting = serde_json::json!({ "status": "connecting", "configuration": {} });
        host.record_status(&connecting);
        host.record_status(&connecting);
        assert_eq!(
            host.0.last_status.lock().unwrap().as_deref(),
            Some("connecting")
        );
        host.record_status(&serde_json::json!({ "status": "synchronized" }));
        assert_eq!(
            host.0.last_status.lock().unwrap().as_deref(),
            Some("synchronized")
        );
    }
}
