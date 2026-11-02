//! Fork (ADR 0901): runs the in-process runtime only while this process's
//! Windows session owns the console. Fast user switching leaves background
//! sessions alive, and their instances must not drive the shared speaker.
use crate::state::{AppState, UiStatus};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// `WTSGetActiveConsoleSessionId` result while no session is attached to the console.
pub const NO_CONSOLE_SESSION: u32 = 0xFFFF_FFFF;
pub const PAUSED_MESSAGE: &str = "Paused: another user session is active";
#[cfg(windows)]
const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub const fn should_run(own_session: u32, console_session: u32) -> bool {
    console_session != NO_CONSOLE_SESSION && own_session == console_session
}

/// Process-wide pause flag. Never managed off Windows, so nothing pauses there.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Default)]
pub struct SessionGate {
    paused: AtomicBool,
}

/// Read by `start_runtime` and the Night Mode worker before touching the speaker.
pub fn paused<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<SessionGate>()
        .is_some_and(|gate| gate.paused.load(Ordering::SeqCst))
}

/// The shell side of the gate; `start` is `AppState::start_runtime` in production.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub struct Shell<R: Runtime> {
    app: AppHandle<R>,
    start: fn(&AppHandle<R>),
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl<R: Runtime> Shell<R> {
    fn quitting(&self) -> bool {
        self.app
            .try_state::<AppState>()
            .is_none_or(|state| state.schedule_stopped.load(Ordering::Relaxed))
    }

    /// Only edges stop or start the runtime. A repeated background observation
    /// re-asserts the pause in case a configuration save raced the transition.
    fn observe(&self, run: bool) {
        let (Some(gate), Some(state)) = (
            self.app.try_state::<SessionGate>(),
            self.app.try_state::<AppState>(),
        ) else {
            return;
        };
        let was_paused = gate.paused.swap(!run, Ordering::SeqCst);
        match (was_paused, run) {
            (false, false) => {
                tracing::info!("another session owns the console; pausing synchronization");
                self.suspend(&state);
            }
            (true, true) => {
                tracing::info!("this session owns the console again; resuming synchronization");
                state.schedule_reconcile.store(true, Ordering::Relaxed);
                (self.start)(&self.app);
            }
            (true, false)
                if state.snapshot.lock().is_ok_and(|snapshot| {
                    snapshot.runtime_generation != 0
                        || !matches!(snapshot.status, UiStatus::SessionPaused)
                }) =>
            {
                self.suspend(&state);
            }
            _ => {}
        }
    }

    fn suspend(&self, state: &AppState) {
        state.pause_runtime();
        let updated = state.snapshot.lock().ok().map(|mut snapshot| {
            // Generation 0 rejects late writes from the stopped generation (ADR 0007).
            snapshot.runtime_generation = 0;
            snapshot.status = UiStatus::SessionPaused;
            snapshot.sonos_volume = None;
            snapshot.local_volume = None;
            snapshot.muted = None;
            snapshot.clone()
        });
        if let Some(updated) = updated {
            let _ = self.app.emit("runtime-status-changed", updated);
        }
        crate::tray::refresh(&self.app);
    }
}

/// Applies the first observation before returning, so a launch inside a
/// background session never starts a runtime, then polls until the app quits.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn supervise<R: Runtime>(
    shell: Shell<R>,
    probe: impl Fn() -> Option<bool> + Send + 'static,
    interval: Duration,
) -> impl Future<Output = ()> + Send + 'static {
    if let Some(run) = probe() {
        shell.observe(run);
    }
    async move {
        loop {
            tokio::time::sleep(interval).await;
            if shell.quitting() {
                return;
            }
            if let Some(run) = probe() {
                shell.observe(run);
            }
        }
    }
}

/// Call before the first `start_runtime` and `night_schedule::start`.
#[cfg(windows)]
pub fn install(app: &AppHandle) {
    app.manage(SessionGate::default());
    let shell = Shell {
        app: app.clone(),
        start: |app| app.state::<AppState>().start_runtime(app.clone()),
    };
    tauri::async_runtime::spawn(supervise(shell, console_owned, POLL_INTERVAL));
}

#[cfg(windows)]
#[allow(unsafe_code)] // Read-only Win32 session queries.
fn console_owned() -> Option<bool> {
    use windows::Win32::System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
        Threading::GetCurrentProcessId,
    };
    let mut own = 0_u32;
    // SAFETY: `own` is a live, writable u32 for the duration of the call; the
    // other two functions take no arguments and only return identifiers.
    let (found, console) = unsafe {
        (
            ProcessIdToSessionId(GetCurrentProcessId(), &raw mut own),
            WTSGetActiveConsoleSessionId(),
        )
    };
    found.ok().map(|()| should_run(own, console))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfiguration, ConfigStore};
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex, atomic::AtomicU64},
    };
    use tauri::{Listener, test::MockRuntime};

    #[derive(Default)]
    struct Starts(AtomicU64);

    /// Mirrors `AppState::start_runtime` and `RuntimeManager::restart`, which
    /// need the Wry runtime: honour the stop and session guards, then publish
    /// a fresh generation.
    fn start(app: &AppHandle<MockRuntime>) {
        let state = app.state::<AppState>();
        if state.schedule_stopped.load(Ordering::Relaxed) || paused(app) {
            return;
        }
        let generation = app.state::<Starts>().0.fetch_add(1, Ordering::SeqCst) + 1;
        let mut snapshot = state.snapshot.lock().unwrap();
        snapshot.runtime_generation = generation;
        snapshot.status = UiStatus::Connecting;
    }

    fn app() -> tauri::App<MockRuntime> {
        let (_, guard) = tracing_appender::non_blocking(std::io::sink());
        tauri::test::mock_builder()
            .manage(AppState::new(
                ConfigStore::new(std::env::temp_dir().join("unused-session-gate-test-config.json")),
                AppConfiguration::default(),
                guard,
            ))
            .manage(SessionGate::default())
            .manage(Starts::default())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }

    fn shell(app: &AppHandle<MockRuntime>) -> Shell<MockRuntime> {
        Shell {
            app: app.clone(),
            start,
        }
    }

    fn generation(app: &AppHandle<MockRuntime>) -> u64 {
        app.state::<AppState>()
            .snapshot
            .lock()
            .unwrap()
            .runtime_generation
    }

    type Trace = Arc<Mutex<Vec<(bool, u64)>>>;

    /// Feeds session observations to the supervisor and records the gate and
    /// runtime generation seen before each one. The app quits when they run out.
    fn probe(
        app: &AppHandle<MockRuntime>,
        observations: impl IntoIterator<Item = Option<bool>>,
    ) -> (impl Fn() -> Option<bool> + Send + 'static, Trace) {
        let queue = Mutex::new(observations.into_iter().collect::<VecDeque<_>>());
        let trace = Trace::default();
        let seen = Arc::clone(&trace);
        let app = app.clone();
        let probe = move || {
            seen.lock().unwrap().push((paused(&app), generation(&app)));
            let next = queue.lock().unwrap().pop_front();
            if next.is_none() {
                app.state::<AppState>()
                    .schedule_stopped
                    .store(true, Ordering::Relaxed);
            }
            next.flatten()
        };
        (probe, trace)
    }

    fn paused_events(app: &AppHandle<MockRuntime>) -> Arc<AtomicU64> {
        let count = Arc::new(AtomicU64::new(0));
        let seen = Arc::clone(&count);
        app.listen("runtime-status-changed", move |event| {
            if event.payload().contains("\"sessionPaused\"") {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        });
        count
    }

    #[test]
    fn only_the_active_console_session_runs() {
        for (own, console, expected) in [
            (1, 1, true),
            (2, 2, true),
            (2, 1, false),
            (1, 2, false),
            (0, 1, false),
            (1, NO_CONSOLE_SESSION, false),
            (NO_CONSOLE_SESSION, NO_CONSOLE_SESSION, false),
        ] {
            assert_eq!(should_run(own, console), expected, "{own} vs {console}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn switching_users_stops_and_restarts_the_runtime_exactly_once() {
        let app = app();
        let handle = app.handle().clone();
        let events = paused_events(&handle);
        let state = app.state::<AppState>();
        state.schedule_reconcile.store(false, Ordering::Relaxed);
        // Launch on the console, switch away (with a failed probe in between),
        // then switch back. Repeated observations must not restart anything.
        let (probe, trace) = probe(
            &handle,
            [
                Some(true),
                Some(true),
                Some(false),
                Some(false),
                None,
                Some(false),
                Some(true),
                Some(true),
            ],
        );
        let watcher = supervise(shell(&handle), probe, Duration::from_secs(2));
        start(&handle); // lib.rs starts the runtime after installing the gate.
        assert_eq!(generation(&handle), 1);
        watcher.await;
        assert_eq!(
            *trace.lock().unwrap(),
            [
                (false, 0),
                (false, 1),
                (false, 1),
                (true, 0),
                (true, 0),
                (true, 0),
                (true, 0),
                (false, 2),
                (false, 2),
            ]
        );
        assert_eq!(app.state::<Starts>().0.load(Ordering::SeqCst), 2);
        assert_eq!(events.load(Ordering::SeqCst), 1);
        assert!(state.schedule_reconcile.load(Ordering::Relaxed));
        assert!(!paused(&handle));
    }

    #[tokio::test(start_paused = true)]
    async fn launching_in_a_background_session_waits_for_the_console() {
        let app = app();
        let handle = app.handle().clone();
        let events = paused_events(&handle);
        let (probe, _) = probe(&handle, [Some(false), Some(false), Some(true)]);
        let watcher = supervise(shell(&handle), probe, Duration::from_secs(2));
        start(&handle);
        assert!(paused(&handle));
        assert_eq!(app.state::<Starts>().0.load(Ordering::SeqCst), 0);
        assert!(matches!(
            app.state::<AppState>().snapshot.lock().unwrap().status,
            UiStatus::SessionPaused
        ));
        watcher.await;
        assert_eq!(app.state::<Starts>().0.load(Ordering::SeqCst), 1);
        assert_eq!(generation(&handle), 1);
        assert_eq!(events.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_save_while_paused_cannot_restart_the_runtime() {
        let app = app();
        let handle = app.handle().clone();
        let shell = shell(&handle);
        shell.observe(false);
        let state = app.state::<AppState>();
        // Same sequence as commands::save_configuration.
        state.replace_configuration(AppConfiguration::default());
        start(&handle);
        shell.observe(false);
        assert_eq!(app.state::<Starts>().0.load(Ordering::SeqCst), 0);
        assert_eq!(generation(&handle), 0);
        assert!(matches!(
            state.snapshot.lock().unwrap().status,
            UiStatus::SessionPaused
        ));
    }

    #[tokio::test]
    async fn night_mode_worker_idles_while_another_session_owns_the_console() {
        let app = app();
        let state = app.state::<AppState>();
        let message = || state.schedule_status.lock().unwrap().message.clone();
        app.state::<SessionGate>()
            .paused
            .store(true, Ordering::SeqCst);
        crate::night_schedule::start(app.handle().clone());
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(message(), "", "a paused worker publishes nothing");
        app.state::<SessionGate>()
            .paused
            .store(false, Ordering::SeqCst);
        for _ in 0..50 {
            if !message().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(message(), "Select a compatible speaker.");
        state.stop_runtime();
    }
}
