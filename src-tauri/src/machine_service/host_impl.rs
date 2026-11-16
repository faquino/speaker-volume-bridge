use super::ipc::ServerMessage;
use crate::{host::SyncHost, runtime::SpeakerSettings, state::AppState};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;
use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{broadcast, watch};

/// The machine-wide host: no tray of its own and no session gate, since
/// synchronizing for every account is the point. Events and toasts go to the
/// connected tray clients instead.
#[derive(Clone)]
pub struct ServiceHost(Arc<Inner>);

struct Inner {
    state: AppState,
    last_status: Mutex<Option<String>>,
    events: broadcast::Sender<Arc<ServerMessage>>,
    /// Raised whenever the configuration clients see changes, from any path
    /// (a client request or the Night Mode worker).
    revision: AtomicU64,
    published_configuration: Mutex<Option<Value>>,
    published_schedule: Mutex<Option<Value>>,
    /// Serializes configuration requests, so the revision a request was
    /// checked against is still current when it applies. Taken before
    /// `speaker_gate`, never inside it. The one exception is the speaker
    /// address the runtime saves (`runtime::address`): it raises the revision
    /// without this lock, and a save keeps that address instead of the form's
    /// (ADR 0905).
    writes: tokio::sync::Mutex<()>,
    shutdown: watch::Sender<bool>,
    /// Raised by every `speaker-settings-changed` and every change a client
    /// makes; a reading taken at the current value is still good.
    settings_generation: AtomicU64,
    /// One reading of the speaker's settings, shared by every client that
    /// asks for it after the same change, instead of one Sonos round trip
    /// batch per tray and per settings window.
    speaker_settings: tokio::sync::Mutex<Option<(u64, SpeakerSettings)>>,
}

/// Revisions keep rising across service restarts, so a settings window that
/// compares the revision it shows with a newer one never mistakes a restarted
/// service's configuration for an older one (ADR 0905). Each process starts
/// at its start time in milliseconds; a change adds one.
fn first_revision() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
        .max(1)
}

impl ServiceHost {
    pub fn new(state: AppState) -> Self {
        let (events, _) = broadcast::channel(256);
        let (shutdown, _) = watch::channel(false);
        let host = Self(Arc::new(Inner {
            state,
            last_status: Mutex::default(),
            events,
            revision: AtomicU64::new(first_revision()),
            published_configuration: Mutex::default(),
            published_schedule: Mutex::default(),
            writes: tokio::sync::Mutex::new(()),
            shutdown,
            settings_generation: AtomicU64::new(0),
            speaker_settings: tokio::sync::Mutex::new(None),
        }));
        host.publish_configuration();
        host
    }

    /// Waits until every other holder of this host (the runtime supervisor,
    /// the Night Mode worker and the pipe server) has returned.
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

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<ServerMessage>> {
        self.0.events.subscribe()
    }

    pub fn revision(&self) -> u64 {
        self.0.revision.load(Ordering::SeqCst)
    }

    pub fn writes(&self) -> &tokio::sync::Mutex<()> {
        &self.0.writes
    }

    pub fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.0.shutdown.subscribe()
    }

    /// Tells connected clients the service is going away and stops the pipe.
    pub fn begin_shutdown(&self) {
        self.broadcast(ServerMessage::Stopping);
        // Stored even before the pipe server has subscribed.
        self.0.shutdown.send_replace(true);
    }

    fn broadcast(&self, message: ServerMessage) {
        // No receivers just means no client is connected.
        let _ = self.0.events.send(Arc::new(message));
    }

    /// Raises the revision and tells clients when the configuration differs
    /// from what they were last sent.
    pub fn publish_configuration(&self) {
        // One critical section from reading to sending, so concurrent callers
        // cannot publish an older configuration under a newer revision.
        let Ok(mut published) = self.0.published_configuration.lock() else {
            return;
        };
        let Ok(configuration) = self.0.state.configuration.lock().map(|c| c.clone()) else {
            return;
        };
        let Ok(value) = serde_json::to_value(&configuration) else {
            return;
        };
        if published.as_ref() == Some(&value) {
            return;
        }
        let first = published.is_none();
        *published = Some(value);
        if first {
            return;
        }
        let revision = self.0.revision.fetch_add(1, Ordering::SeqCst) + 1;
        self.broadcast(ServerMessage::Configuration {
            revision,
            configuration,
        });
    }

    /// The speaker's settings, read at most once per change: requests that
    /// arrive together wait for the same reading. A reading that started
    /// after a request arrived answers it, even when a change notice came in
    /// while it ran; otherwise notices that come faster than a reading takes
    /// would queue one reading per request, each waiting for all before it.
    pub async fn speaker_settings<F, R>(&self, read: F) -> SpeakerSettings
    where
        F: FnOnce() -> R,
        R: Future<Output = SpeakerSettings>,
    {
        let wanted = self.0.settings_generation.load(Ordering::SeqCst);
        let mut cached = self.0.speaker_settings.lock().await;
        if let Some((started, settings)) = *cached
            && started >= wanted
        {
            return settings;
        }
        let started = self.0.settings_generation.load(Ordering::SeqCst);
        let settings = read().await;
        *cached = Some((started, settings));
        settings
    }

    /// After a client acted on the speaker, the next request reads it again.
    pub fn speaker_settings_changed(&self) {
        self.0.settings_generation.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn settings_generation(&self) -> u64 {
        self.0.settings_generation.load(Ordering::SeqCst)
    }

    /// Holds the speaker reading, as a reading that never ends would.
    #[cfg(test)]
    pub async fn hold_speaker_settings(
        &self,
    ) -> tokio::sync::MutexGuard<'_, Option<(u64, SpeakerSettings)>> {
        self.0.speaker_settings.lock().await
    }

    /// The state a newly connected client starts from.
    pub fn welcome(&self) -> Option<ServerMessage> {
        let snapshot = self.0.state.snapshot.lock().ok()?.clone();
        let schedule = self.0.state.schedule_status.lock().ok()?.clone();
        Some(ServerMessage::Welcome {
            protocol: super::ipc::PROTOCOL,
            revision: self.revision(),
            snapshot,
            schedule,
        })
    }

    /// Logs stable status transitions only. The snapshot also carries the
    /// configuration (device and speaker identifiers), which stays out of logs.
    /// The brief wait for speaker confirmation after every key press, and the
    /// attempt that starts after every failure, are too frequent to be useful
    /// there; an outage then logs its status once, not once per attempt.
    fn record_status(&self, payload: &Value) {
        let Some(status) = payload.get("status").and_then(Value::as_str) else {
            return;
        };
        if matches!(status, "waitingForSonosConfirmation" | "connecting") {
            tracing::debug!(status, "synchronization status changed");
            return;
        }
        let Ok(mut last) = self.0.last_status.lock() else {
            return;
        };
        if last.as_deref() != Some(status) {
            tracing::info!(status, "synchronization status changed");
            *last = Some(status.to_owned());
        }
    }

    /// The Night Mode worker republishes an unchanged status every second
    /// while idle; clients only need changes.
    fn schedule_changed(&self, payload: &Value) -> bool {
        let Ok(mut published) = self.0.published_schedule.lock() else {
            return true;
        };
        if published.as_ref() == Some(payload) {
            return false;
        }
        *published = Some(payload.clone());
        true
    }
}

#[async_trait]
impl SyncHost for ServiceHost {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()> {
        let payload = serde_json::to_value(payload)?;
        match event {
            "runtime-status-changed" => self.record_status(&payload),
            "night-schedule-changed" if !self.schedule_changed(&payload) => return Ok(()),
            "speaker-settings-changed" => self.speaker_settings_changed(),
            // A configuration write of the service's own, such as a saved
            // speaker address: clients get it with its revision instead.
            "configuration-changed" => {
                self.publish_configuration();
                return Ok(());
            }
            _ => {}
        }
        self.broadcast(ServerMessage::Event {
            name: event.to_owned(),
            payload,
        });
        // Catches configuration writes that publish no event of their own,
        // such as the Night Mode worker's Loudness bookkeeping.
        self.publish_configuration();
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

    /// Permission is per account; the console session's client checks its own
    /// before it shows a relayed toast, and reports blocked toasts itself.
    async fn notifications_permitted(&self, _: bool) -> bool {
        true
    }

    async fn notify(&self, title: &str, body: &str) {
        self.broadcast(ServerMessage::Notify {
            title: title.to_owned(),
            body: body.to_owned(),
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{
        config::{AppConfiguration, ConfigStore},
        night_schedule,
    };

    pub fn host_with_store(configuration: AppConfiguration, store: ConfigStore) -> ServiceHost {
        let (_, guard) = tracing_appender::non_blocking(std::io::sink());
        ServiceHost::new(AppState::new(store, configuration, guard))
    }

    fn host(configuration: AppConfiguration) -> ServiceHost {
        host_with_store(
            configuration,
            ConfigStore::new(std::env::temp_dir().join("unused-service-host-config.json")),
        )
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
    fn only_stable_status_transitions_are_recorded() {
        let host = host(AppConfiguration::default());
        let connecting = serde_json::json!({ "status": "connecting", "configuration": {} });
        host.record_status(&serde_json::json!({ "status": "sonosUnavailable" }));
        // Each retry of an outage does not log the outage again.
        for _ in 0..3 {
            host.record_status(&connecting);
            assert_eq!(
                host.0.last_status.lock().unwrap().as_deref(),
                Some("sonosUnavailable")
            );
            host.record_status(&serde_json::json!({ "status": "sonosUnavailable" }));
        }
        host.record_status(&serde_json::json!({ "status": "synchronized" }));
        host.record_status(&serde_json::json!({ "status": "waitingForSonosConfirmation" }));
        assert_eq!(
            host.0.last_status.lock().unwrap().as_deref(),
            Some("synchronized")
        );
    }

    #[tokio::test]
    async fn configuration_changes_raise_the_revision_once() {
        let host = host(AppConfiguration::default());
        let mut events = host.subscribe();
        let first = host.revision();
        host.publish_configuration();
        assert_eq!(host.revision(), first, "unchanged configuration");

        host.app_state()
            .configuration
            .lock()
            .unwrap()
            .disable_loudness_during_night_schedule = true;
        // Any event notices the change, as for a Night Mode worker write.
        host.emit("speaker-settings-changed", ()).unwrap();
        host.emit("speaker-settings-changed", ()).unwrap();

        assert_eq!(host.revision(), first + 1);
        let mut configuration_messages = 0;
        while let Ok(message) = events.try_recv() {
            if let ServerMessage::Configuration { revision, .. } = message.as_ref() {
                assert_eq!(*revision, first + 1);
                configuration_messages += 1;
            }
        }
        assert_eq!(configuration_messages, 1);
    }

    #[tokio::test]
    async fn a_restarted_service_continues_above_the_earlier_revisions() {
        let earlier = host(AppConfiguration::default());
        for enabled in [true, false, true] {
            earlier
                .app_state()
                .configuration
                .lock()
                .unwrap()
                .disable_loudness_during_night_schedule = enabled;
            earlier.publish_configuration();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        let restarted = host(AppConfiguration::default());
        assert!(
            restarted.revision() > earlier.revision(),
            "{} after {}",
            restarted.revision(),
            earlier.revision()
        );
    }

    #[tokio::test]
    async fn an_unchanged_schedule_status_is_not_relayed() {
        let host = host(AppConfiguration::default());
        let mut events = host.subscribe();
        let status = night_schedule::ScheduleStatus {
            message: "Schedule disabled".into(),
            ..Default::default()
        };
        host.emit("night-schedule-changed", status.clone()).unwrap();
        host.emit("night-schedule-changed", status).unwrap();
        let mut relayed = 0;
        while let Ok(message) = events.try_recv() {
            if matches!(message.as_ref(), ServerMessage::Event { name, .. } if name == "night-schedule-changed")
            {
                relayed += 1;
            }
        }
        assert_eq!(relayed, 1);
    }

    #[tokio::test]
    async fn speaker_settings_are_read_once_per_change() {
        let host = host(AppConfiguration::default());
        let reads = std::sync::atomic::AtomicU32::new(0);
        let read = || async {
            reads.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            SpeakerSettings {
                loudness: Some(true),
                ..SpeakerSettings::default()
            }
        };
        // Two trays asking after the same change share one reading.
        let (first, second) =
            tokio::join!(host.speaker_settings(read), host.speaker_settings(read));
        assert_eq!(first.loudness, Some(true));
        assert_eq!(second, first);
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        host.emit("speaker-settings-changed", ()).unwrap();
        host.speaker_settings(read).await;
        assert_eq!(reads.load(Ordering::SeqCst), 2);

        host.speaker_settings_changed();
        host.speaker_settings(read).await;
        host.speaker_settings(read).await;
        assert_eq!(reads.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn change_notices_faster_than_a_reading_do_not_queue_readings() {
        let host = host(AppConfiguration::default());
        let reads = std::sync::atomic::AtomicU32::new(0);
        // Each reading takes 5 s, like one that first waits for a speaker
        // address that no longer answers.
        let read = || async {
            reads.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(5)).await;
            SpeakerSettings::default()
        };
        // A notice every 5 s, for as long as the windows keep asking.
        let notices = async {
            tokio::time::sleep(Duration::from_millis(2500)).await;
            loop {
                host.emit("speaker-settings-changed", ()).unwrap();
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        };
        // Two settings windows ask again after each answer.
        let requests = async {
            let mut answered = Vec::new();
            for _ in 0..12 {
                let started = tokio::time::Instant::now();
                tokio::join!(host.speaker_settings(read), host.speaker_settings(read));
                answered.push(started.elapsed());
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            answered
        };
        let answered = tokio::select! {
            answered = requests => answered,
            _ = notices => unreachable!("notices never end"),
        };
        // One reading answers both windows: they never wait for each other's.
        assert_eq!(reads.load(Ordering::SeqCst), 12);
        assert!(
            answered.iter().all(|wait| *wait <= Duration::from_secs(5)),
            "{answered:?}"
        );
    }

    #[tokio::test]
    async fn a_service_configuration_write_reaches_clients_with_a_revision() {
        let host = host(AppConfiguration::default());
        let mut events = host.subscribe();
        let first = host.revision();
        host.app_state()
            .configuration
            .lock()
            .unwrap()
            .last_known_sonos_address = Some("http://speaker.invalid/xml".into());
        host.emit("configuration-changed", ()).unwrap();

        assert_eq!(host.revision(), first + 1);
        let messages: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert!(matches!(
            messages.as_slice(),
            [message] if matches!(message.as_ref(), ServerMessage::Configuration { configuration, .. }
                if configuration.last_known_sonos_address.as_deref() == Some("http://speaker.invalid/xml"))
        ));
    }

    #[tokio::test]
    async fn toasts_go_to_clients() {
        let host = host(AppConfiguration::default());
        let mut events = host.subscribe();
        assert!(host.notifications_permitted(false).await);
        host.notify("Night Mode schedule started", "Living Room")
            .await;
        assert!(matches!(
            events.try_recv().unwrap().as_ref(),
            ServerMessage::Notify { title, .. } if title == "Night Mode schedule started"
        ));
    }
}
