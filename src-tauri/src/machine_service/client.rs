//! The tray side of machine-wide synchronization. When the machine is set up
//! for it, the tray never synchronizes: its `AppState` mirrors the service,
//! forwarded commands go over the pipe, and nothing falls back to running in
//! this process when the service is unreachable.
use super::ipc::{
    Access, ClientMessage, FORWARDED, MAX_SERVER_FRAME, PROTOCOL, ServerMessage, access, pipe_name,
    read_frame, win32, write_frame,
};
use crate::{
    config::AppConfiguration,
    host::SERVICE_UNAVAILABLE,
    night_schedule::ScheduleStatus,
    runtime::{SpeakerSetting, SpeakerSettings},
    state::{AppState, UiSnapshot, UiStatus},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, Manager, Runtime,
    ipc::{Invoke, InvokeBody, InvokeError},
};
use tokio::sync::{Notify, mpsc, oneshot, watch};

/// `HKLM\SOFTWARE\<identifier>`, value `MachineSync` (DWORD, non-zero): set by
/// whoever installs machine-wide synchronization, readable by every account.
pub(super) const MACHINE_SYNC_VALUE: &str = "MachineSync";
const RECONNECT: Duration = Duration::from_secs(2);
/// Speaker requests can take several Sonos round trips (resolve, SOAP); the
/// service gives up on a read sooner (`server::READ_DEADLINE`). Counted from
/// the moment a request is handed over, so a queue that stopped moving also
/// ends in time.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Commands whose result is the service's snapshot, to be mirrored here.
const SNAPSHOT_RESULTS: [&str; 6] = [
    "save_configuration",
    "reset_configuration",
    "save_night_schedule",
    "enable_night_schedule",
    "set_schedule_notifications",
    "set_disable_loudness_during_night_schedule",
];

pub fn machine_sync_enabled(identifier: &str) -> bool {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    // Development only: try client mode without touching HKLM.
    if cfg!(debug_assertions) && std::env::var_os("OAS_MACHINE_SYNC").is_some_and(|v| v == "1") {
        return true;
    }
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!(r"SOFTWARE\{identifier}"))
        .and_then(|key| key.get_value::<u32, _>(MACHINE_SYNC_VALUE))
        .is_ok_and(|value| value != 0)
}

pub struct Client {
    outgoing: mpsc::Sender<Outgoing>,
    connected: AtomicBool,
    revision: AtomicU64,
    /// Per account: kept in this account's own settings, never the machine's.
    start_at_login: AtomicBool,
    notifications_permitted: AtomicBool,
    /// Woken when a request got no answer in time: the connection is started
    /// over, since the service answers every request well within that time.
    stalled: Notify,
    /// Whether requests have been timing out, so a stall is logged once.
    timing_out: AtomicBool,
}

struct Outgoing {
    op: String,
    args: Value,
    base_revision: Option<u64>,
    reply: oneshot::Sender<Result<Reply, String>>,
}

/// A service result, with the configuration revision it reflects when it
/// changed the configuration.
struct Reply {
    value: Value,
    revision: Option<u64>,
}

impl Client {
    pub async fn request(&self, op: &str, args: Value) -> Result<Value, String> {
        self.request_with(op, args, None)
            .await
            .map(|reply| reply.value)
    }

    /// `base_revision` overrides this tray's own: the settings window sends
    /// the revision of the configuration it shows.
    async fn request_with(
        &self,
        op: &str,
        args: Value,
        base_revision: Option<u64>,
    ) -> Result<Reply, String> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(SERVICE_UNAVAILABLE.into());
        }
        let base_revision = (access(op) == Some(Access::Configure))
            .then(|| base_revision.unwrap_or_else(|| self.revision.load(Ordering::SeqCst)));
        let (reply, response) = oneshot::channel();
        let request = async {
            self.outgoing
                .send(Outgoing {
                    op: op.to_owned(),
                    args,
                    base_revision,
                    reply,
                })
                .await
                .map_err(|_| SERVICE_UNAVAILABLE.to_owned())?;
            response.await.map_err(|_| SERVICE_UNAVAILABLE.to_owned())?
        };
        if let Ok(result) = tokio::time::timeout(REQUEST_TIMEOUT, request).await {
            // Only an answer from the service counts, not the failure this
            // tray reports itself when the connection ends.
            let answered = result.as_ref().err().map(String::as_str) != Some(SERVICE_UNAVAILABLE);
            if answered && self.timing_out.swap(false, Ordering::SeqCst) {
                tracing::info!("the service answers requests again");
            }
            return result;
        }
        if self.timing_out.swap(true, Ordering::SeqCst) {
            tracing::debug!(op, "a request to the service got no answer in time");
        } else {
            tracing::warn!(
                op,
                "a request to the service got no answer in time; connecting again"
            );
        }
        self.stalled.notify_waiters();
        Err(SERVICE_UNAVAILABLE.into())
    }
}

/// Starts client mode when the machine is set up for it. Returns false when
/// this tray should synchronize itself, as usual.
pub fn start(app: &AppHandle) -> bool {
    let identifier = app.config().identifier.clone();
    if !machine_sync_enabled(&identifier) {
        return false;
    }
    let Some(state) = app.try_state::<AppState>() else {
        return false;
    };
    let start_at_login = state
        .configuration
        .lock()
        .is_ok_and(|configuration| configuration.start_at_login);
    let (outgoing, requests) = mpsc::channel(32);
    app.manage(Client {
        outgoing,
        connected: AtomicBool::new(false),
        revision: AtomicU64::new(0),
        start_at_login: AtomicBool::new(start_at_login),
        notifications_permitted: AtomicBool::new(false),
        stalled: Notify::new(),
        timing_out: AtomicBool::new(false),
    });
    tracing::info!("machine-wide synchronization owns the speaker; this tray is a client");
    disconnected(app);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move { refresh_permission(&handle).await });
    tauri::async_runtime::spawn(run(app.clone(), identifier, requests));
    true
}

pub fn active<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Client>().is_some()
}

async fn run<R: Runtime>(
    app: AppHandle<R>,
    identifier: String,
    mut requests: mpsc::Receiver<Outgoing>,
) {
    let name = pipe_name(&identifier);
    // Retries every 2 s; log each kind of failure once, not every attempt.
    let mut last_problem = None;
    loop {
        let problem = match win32::connect(&name).await {
            Ok(pipe) => session(&app, &identifier, pipe, &mut requests)
                .await
                .err()
                .map(|error| format!("service connection ended: {error}")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Some("machine-wide synchronization is not running".to_owned())
            }
            Err(error) => Some(format!("service not reachable: {error}")),
        };
        if app
            .try_state::<Client>()
            .is_some_and(|client| client.connected.load(Ordering::SeqCst))
        {
            tracing::warn!("lost the connection to machine-wide synchronization");
            last_problem = None;
        }
        if let Some(problem) = problem
            && last_problem.as_ref() != Some(&problem)
        {
            tracing::warn!("{problem}");
            last_problem = Some(problem);
        }
        disconnected(&app);
        let retry = tokio::time::sleep(RECONNECT);
        tokio::pin!(retry);
        loop {
            tokio::select! {
                () = &mut retry => break,
                Some(request) = requests.recv() => {
                    let _ = request.reply.send(Err(SERVICE_UNAVAILABLE.into()));
                }
            }
        }
    }
}

async fn session<R: Runtime>(
    app: &AppHandle<R>,
    identifier: &str,
    pipe: tokio::net::windows::named_pipe::NamedPipeClient,
    requests: &mut mpsc::Receiver<Outgoing>,
) -> io::Result<()> {
    // Debug builds allow an interactive `--console`.
    if !cfg!(debug_assertions) {
        verify_server(identifier, &pipe)?;
    }
    let (mut reader, mut writer) = tokio::io::split(pipe);
    write_frame(&mut writer, &ClientMessage::Hello { protocol: PROTOCOL }).await?;
    let client = app.state::<Client>();
    let pending: Mutex<HashMap<u64, oneshot::Sender<Result<Reply, String>>>> = Mutex::default();
    let (welcomed, mut welcome_seen) = watch::channel(false);
    // Reading and writing run side by side: a request that waits for room in
    // the pipe must never stop this tray from reading what the service sends,
    // or each side ends up waiting for the other to read.
    let incoming = async {
        loop {
            let Some(message) =
                read_frame::<_, ServerMessage>(&mut reader, MAX_SERVER_FRAME).await?
            else {
                return Ok(());
            };
            match message {
                ServerMessage::Welcome {
                    protocol,
                    revision,
                    snapshot,
                    schedule,
                } => {
                    if protocol != PROTOCOL {
                        return Err(io::Error::other("incompatible service"));
                    }
                    welcome(app, revision, snapshot, schedule);
                    welcomed.send_replace(true);
                }
                ServerMessage::Incompatible { protocol } => {
                    tracing::warn!(protocol, "service speaks another protocol version");
                    return Ok(());
                }
                ServerMessage::Response {
                    id,
                    ok,
                    error,
                    revision,
                } => {
                    let reply = pending
                        .lock()
                        .ok()
                        .and_then(|mut pending| pending.remove(&id));
                    if let Some(reply) = reply {
                        let _ = reply.send(error.map_or_else(
                            || {
                                Ok(Reply {
                                    value: ok.unwrap_or(Value::Null),
                                    revision,
                                })
                            },
                            Err,
                        ));
                    }
                }
                ServerMessage::Event { name, payload } => relay(app, &name, payload),
                ServerMessage::Configuration {
                    revision,
                    configuration,
                } => apply_configuration(app, revision, configuration),
                ServerMessage::Notify { title, body } => toast(app, title, body),
                ServerMessage::Stopping => return Ok(()),
            }
        }
    };
    let outgoing = async {
        // Requests wait for the state they act on.
        if welcome_seen.wait_for(|welcomed| *welcomed).await.is_err() {
            return Ok(());
        }
        let mut next_id = 0_u64;
        while let Some(request) = requests.recv().await {
            next_id += 1;
            if let Ok(mut pending) = pending.lock() {
                // Requests whose caller gave up wait for no answer.
                pending.retain(|_, reply| !reply.is_closed());
                pending.insert(next_id, request.reply);
            }
            let message = ClientMessage::Request {
                id: next_id,
                op: request.op,
                args: request.args,
                base_revision: request.base_revision,
            };
            write_frame(&mut writer, &message).await?;
        }
        Ok(())
    };
    let result = tokio::select! {
        result = incoming => result,
        result = outgoing => result,
        () = client.stalled.notified() => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the service stopped answering",
        )),
    };
    for reply in pending.into_inner().unwrap_or_default().into_values() {
        let _ = reply.send(Err(SERVICE_UNAVAILABLE.into()));
    }
    result
}

/// Anyone could create a pipe of the same name while the service is not
/// running. With the service installed, only its own process may serve the
/// pipe. Without it (a `--console` scheduled task), the server must run in
/// session 0 and its pipe belong to a service account or the administrators,
/// which a standard user's process cannot achieve.
fn verify_server(
    identifier: &str,
    pipe: &tokio::net::windows::named_pipe::NamedPipeClient,
) -> io::Result<()> {
    let trusted = match super::scm::installed(identifier)? {
        super::scm::Installed::Running { process_id } => {
            win32::server_process_id(pipe)? == process_id
        }
        super::scm::Installed::NotRunning => false,
        super::scm::Installed::No => {
            win32::server_session(pipe)? == 0 && win32::server_owned_by_system(pipe)?
        }
    };
    if trusted {
        Ok(())
    } else {
        Err(io::Error::other("the pipe is not served by the service"))
    }
}

fn overlay(client: &Client, configuration: &mut AppConfiguration) {
    configuration.start_at_login = client.start_at_login.load(Ordering::SeqCst);
}

/// A mirrored snapshot for the settings window, with the revision of its
/// configuration, which the window sends back when it saves. Read the
/// revision before the snapshot: configurations are stored before their
/// revision, so a newer revision always comes with its configuration.
fn snapshot_value(snapshot: &UiSnapshot, revision: u64) -> Value {
    let mut value = serde_json::to_value(snapshot).unwrap_or(Value::Null);
    if let Some(fields) = value.as_object_mut() {
        fields.insert("configurationRevision".into(), revision.into());
    }
    value
}

fn disconnected<R: Runtime>(app: &AppHandle<R>) {
    let (Some(state), Some(client)) = (app.try_state::<AppState>(), app.try_state::<Client>())
    else {
        return;
    };
    client.connected.store(false, Ordering::SeqCst);
    let revision = client.revision.load(Ordering::SeqCst);
    let snapshot = state.snapshot.lock().ok().map(|mut snapshot| {
        snapshot.status = UiStatus::ServiceUnavailable;
        snapshot.sonos_volume = None;
        snapshot.local_volume = None;
        snapshot.muted = None;
        snapshot_value(&snapshot, revision)
    });
    if let Some(snapshot) = snapshot {
        let _ = app.emit("runtime-status-changed", snapshot);
    }
    crate::tray::refresh(app);
}

fn welcome<R: Runtime>(
    app: &AppHandle<R>,
    revision: u64,
    snapshot: UiSnapshot,
    schedule: ScheduleStatus,
) {
    let Some(client) = app.try_state::<Client>() else {
        return;
    };
    apply_snapshot(app, snapshot, true);
    client.revision.store(revision, Ordering::SeqCst);
    apply_schedule(app, schedule);
    if !client.connected.swap(true, Ordering::SeqCst) {
        tracing::info!("connected to machine-wide synchronization");
    }
    let _ = app.emit("configuration-changed", revision);
    let _ = app.emit("speaker-settings-changed", ());
    crate::tray::refresh_speaker_controls(app);
    // Permission may have changed in Windows Settings since the last check.
    // Not in tests: asking registers this app for toasts in the account.
    #[cfg(not(test))]
    {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move { refresh_permission(&handle).await });
    }
}

async fn refresh_permission<R: Runtime>(app: &AppHandle<R>) {
    let permitted = crate::schedule_notifications::permitted(app, false).await;
    let Some(client) = app.try_state::<Client>() else {
        return;
    };
    if client
        .notifications_permitted
        .swap(permitted, Ordering::SeqCst)
        != permitted
    {
        reapply_schedule(app);
    }
}

fn reapply_schedule<R: Runtime>(app: &AppHandle<R>) {
    let schedule = app.try_state::<AppState>().and_then(|state| {
        state
            .schedule_status
            .lock()
            .ok()
            .map(|status| status.clone())
    });
    if let Some(schedule) = schedule {
        apply_schedule(app, schedule);
    }
}

/// Mirrors the status in a service snapshot. Its configuration is taken only
/// from `Welcome`: later configurations arrive with their revision, and a
/// snapshot may have been taken before the newest one.
fn apply_snapshot<R: Runtime>(
    app: &AppHandle<R>,
    mut snapshot: UiSnapshot,
    with_configuration: bool,
) {
    let (Some(state), Some(client)) = (app.try_state::<AppState>(), app.try_state::<Client>())
    else {
        return;
    };
    if with_configuration {
        overlay(&client, &mut snapshot.configuration);
        if let Ok(mut configuration) = state.configuration.lock() {
            *configuration = snapshot.configuration.clone();
        }
    }
    let revision = client.revision.load(Ordering::SeqCst);
    let mirrored = state.snapshot.lock().ok().map(|mut current| {
        if with_configuration {
            current.configuration = snapshot.configuration;
        }
        current.status = snapshot.status;
        current.sonos_name = snapshot.sonos_name;
        current.sonos_volume = snapshot.sonos_volume;
        current.local_volume = snapshot.local_volume;
        current.muted = snapshot.muted;
        snapshot_value(&current, revision)
    });
    if let Some(mirrored) = mirrored {
        let _ = app.emit("runtime-status-changed", mirrored);
    }
    crate::tray::refresh(app);
}

/// Whether toasts are blocked is this account's own answer, not the
/// service's.
fn apply_schedule<R: Runtime>(app: &AppHandle<R>, mut status: ScheduleStatus) {
    let (Some(state), Some(client)) = (app.try_state::<AppState>(), app.try_state::<Client>())
    else {
        return;
    };
    let enabled = state.configuration.lock().is_ok_and(|configuration| {
        configuration
            .notify_night_mode_schedule_transitions
            .enabled()
    });
    status.notifications_blocked =
        enabled && !client.notifications_permitted.load(Ordering::SeqCst);
    if let Ok(mut current) = state.schedule_status.lock() {
        *current = status.clone();
    }
    let _ = app.emit("night-schedule-changed", status);
}

fn apply_configuration<R: Runtime>(
    app: &AppHandle<R>,
    revision: u64,
    mut configuration: AppConfiguration,
) {
    let (Some(state), Some(client)) = (app.try_state::<AppState>(), app.try_state::<Client>())
    else {
        return;
    };
    overlay(&client, &mut configuration);
    if let Ok(mut current) = state.configuration.lock() {
        *current = configuration.clone();
    }
    if let Ok(mut snapshot) = state.snapshot.lock() {
        snapshot.configuration = configuration;
    }
    client.revision.store(revision, Ordering::SeqCst);
    let schedule = state
        .schedule_status
        .lock()
        .ok()
        .map(|status| status.clone());
    if let Some(schedule) = schedule {
        apply_schedule(app, schedule);
    }
    let _ = app.emit("configuration-changed", revision);
    crate::tray::refresh_speaker_controls(app);
}

fn relay<R: Runtime>(app: &AppHandle<R>, name: &str, payload: Value) {
    match name {
        "runtime-status-changed" => {
            if let Ok(snapshot) = serde_json::from_value(payload) {
                apply_snapshot(app, snapshot, false);
            }
        }
        "night-schedule-changed" => {
            if let Ok(status) = serde_json::from_value(payload) {
                apply_schedule(app, status);
            }
        }
        "speaker-settings-changed" => {
            let _ = app.emit("speaker-settings-changed", ());
            crate::tray::refresh_speaker_controls(app);
        }
        _ => {}
    }
}

fn toast<R: Runtime>(app: &AppHandle<R>, title: String, body: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Asked each time: permission can change in Windows Settings.
        refresh_permission(&app).await;
        let permitted = app
            .try_state::<Client>()
            .is_some_and(|client| client.notifications_permitted.load(Ordering::SeqCst));
        if permitted {
            crate::schedule_notifications::send(&app, &title, &body).await;
        }
    });
}

/// Takes over a forwarded command; hands any other back to the usual handler.
pub fn intercept(invoke: Invoke<tauri::Wry>) -> Option<Invoke<tauri::Wry>> {
    let command = invoke.message.command();
    let mirrored = command == "get_snapshot";
    if !mirrored && !FORWARDED.contains(&command) {
        return Some(invoke);
    }
    let app = invoke.message.webview_ref().app_handle().clone();
    let (Some(state), Some(client)) = (app.try_state::<AppState>(), app.try_state::<Client>())
    else {
        return Some(invoke);
    };
    if mirrored {
        let revision = client.revision.load(Ordering::SeqCst);
        match state.snapshot.lock() {
            Ok(snapshot) => invoke.resolver.resolve(snapshot_value(&snapshot, revision)),
            Err(_) => invoke.resolver.reject("application state is unavailable"),
        }
        return None;
    }
    let op = invoke.message.command().to_owned();
    let InvokeBody::Json(args) = invoke.message.payload().clone() else {
        invoke.resolver.reject("Unsupported request.");
        return None;
    };
    invoke
        .resolver
        .respond_async(async move { forward(&app, &op, args).await.map_err(InvokeError::from) });
    None
}

async fn forward(app: &AppHandle, op: &str, args: Value) -> Result<Value, String> {
    if op == "save_configuration" {
        return save_configuration(app, args).await;
    }
    let client = app.state::<Client>();
    let reply = match client.request_with(op, args.clone(), None).await {
        Ok(reply) => reply,
        Err(error) => {
            // The service's answers name no device or account.
            tracing::debug!(op, %error, "a forwarded request failed");
            return offline(app, op, error);
        }
    };
    if op == "set_schedule_notifications" {
        let enabled = args
            .get("mode")
            .cloned()
            .and_then(|mode| {
                serde_json::from_value::<crate::config::ScheduleNotifications>(mode).ok()
            })
            .is_some_and(crate::config::ScheduleNotifications::enabled);
        if enabled {
            let permitted = crate::schedule_notifications::permitted(app, true).await;
            client
                .notifications_permitted
                .store(permitted, Ordering::SeqCst);
            reapply_schedule(app);
        }
    }
    Ok(as_seen_here(app, op, reply.value, reply.revision))
}

/// What the desktop commands answer even without a speaker, answered here
/// when the service cannot be reached, so the settings window still loads.
fn offline(app: &AppHandle, op: &str, error: String) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let report = || {
        state
            .snapshot
            .lock()
            .map(|snapshot| crate::commands::build_diagnostics(false, &snapshot))
            .map_err(|_| error.clone())
    };
    match op {
        "get_speaker_settings" => {
            serde_json::to_value(SpeakerSettings::default()).map_err(|e| e.to_string())
        }
        "diagnostics" => serde_json::to_value(report()?).map_err(|e| e.to_string()),
        "export_diagnostics" => serde_json::to_string_pretty(&report()?)
            .map(Value::String)
            .map_err(|e| e.to_string()),
        _ => Err(error),
    }
}

/// A snapshot result as this account sees it, with the revision it reflects.
/// The mirror is not updated from it: the events and configuration the
/// request caused do that, in order.
fn as_seen_here<R: Runtime>(
    app: &AppHandle<R>,
    op: &str,
    response: Value,
    revision: Option<u64>,
) -> Value {
    if !SNAPSHOT_RESULTS.contains(&op) {
        return response;
    }
    let (Some(client), Ok(mut snapshot)) = (
        app.try_state::<Client>(),
        serde_json::from_value::<UiSnapshot>(response.clone()),
    ) else {
        return response;
    };
    overlay(&client, &mut snapshot.configuration);
    let revision = revision.unwrap_or_else(|| client.revision.load(Ordering::SeqCst));
    snapshot_value(&snapshot, revision)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveArguments {
    configuration: AppConfiguration,
    /// The revision of the configuration the settings form shows.
    #[serde(default)]
    base_revision: Option<u64>,
}

/// Starting at sign-in stays with this account; everything else goes to the
/// service, and only when it actually changed, so an account that is not at
/// the console can still change its own sign-in setting.
async fn save_configuration(app: &AppHandle, args: Value) -> Result<Value, String> {
    let SaveArguments {
        configuration,
        base_revision,
    } = serde_json::from_value(args).map_err(|error| format!("Invalid request: {error}"))?;
    let client = app.state::<Client>();
    let state = app.state::<AppState>();
    let wanted = configuration.start_at_login;
    let mirror = state
        .configuration
        .lock()
        .map_err(|_| "application configuration is unavailable".to_owned())?
        .clone();
    // The form does not carry the log level; keep the machine's.
    let machine = AppConfiguration {
        start_at_login: mirror.start_at_login,
        log_level: mirror.log_level,
        ..configuration
    };
    let response = if machine_settings_differ(&machine, &mirror) {
        Some(
            client
                .request_with(
                    "save_configuration",
                    json!({ "configuration": machine }),
                    base_revision,
                )
                .await?,
        )
    } else {
        None
    };
    if wanted != client.start_at_login.load(Ordering::SeqCst) {
        crate::autostart::update(app, wanted)?;
        let mut own = state
            .store
            .load_or_default()
            .map_err(|error| error.to_string())?;
        own.start_at_login = wanted;
        state.store.save(&own).map_err(|error| error.to_string())?;
        client.start_at_login.store(wanted, Ordering::SeqCst);
        if let Ok(mut configuration) = state.configuration.lock() {
            configuration.start_at_login = wanted;
        }
        if let Ok(mut snapshot) = state.snapshot.lock() {
            snapshot.configuration.start_at_login = wanted;
        }
    }
    if let Some(reply) = response {
        return Ok(as_seen_here(
            app,
            "save_configuration",
            reply.value,
            reply.revision,
        ));
    }
    let revision = client.revision.load(Ordering::SeqCst);
    state
        .snapshot
        .lock()
        .map(|snapshot| snapshot_value(&snapshot, revision))
        .map_err(|_| "application state is unavailable".to_owned())
}

/// The settings form sends the schedule fields too; the service keeps its
/// own, so they do not count as a change.
fn machine_settings_differ(requested: &AppConfiguration, mirror: &AppConfiguration) -> bool {
    // The speaker address counts as the service would save it (ADR 0905).
    let mut requested = requested.clone();
    crate::runtime::address::keep_learned(&mut requested, mirror);
    let requested = AppConfiguration {
        night_mode_schedule: mirror.night_mode_schedule.clone(),
        notify_night_mode_schedule_transitions: mirror.notify_night_mode_schedule_transitions,
        disable_loudness_during_night_schedule: mirror.disable_loudness_during_night_schedule,
        night_schedule_loudness_restore_speaker_id: mirror
            .night_schedule_loudness_restore_speaker_id
            .clone(),
        log_level: mirror.log_level,
        ..requested.clone()
    };
    serde_json::to_value(&requested).ok() != serde_json::to_value(mirror).ok()
}

pub async fn enable_night_schedule<R: Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> Result<UiSnapshot, String> {
    let client = app.state::<Client>();
    let reply = client
        .request_with("enable_night_schedule", json!({ "enabled": enabled }), None)
        .await?;
    serde_json::from_value(as_seen_here(
        app,
        "enable_night_schedule",
        reply.value,
        reply.revision,
    ))
    .map_err(|error| error.to_string())
}

pub async fn set_speaker_setting<R: Runtime>(
    app: &AppHandle<R>,
    setting: SpeakerSetting,
    enabled: bool,
) -> Result<(), String> {
    app.state::<Client>()
        .request(
            "set_speaker_setting",
            json!({ "setting": setting, "enabled": enabled }),
        )
        .await
        .map(|_| ())
}

pub async fn speaker_settings<R: Runtime>(app: &AppHandle<R>) -> SpeakerSettings {
    let response = app
        .state::<Client>()
        .request("get_speaker_settings", json!({}))
        .await;
    response
        .ok()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command list the desktop app registers, read from its source so a
    /// command added upstream cannot slip through unclassified.
    fn registered_commands() -> Vec<String> {
        let source = include_str!("../lib.rs");
        let start = source.find("generate_handler![").unwrap() + "generate_handler![".len();
        let end = start + source[start..].find(']').unwrap();
        source[start..end]
            .split(',')
            .map(|name| name.trim().trim_start_matches("commands::").to_owned())
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// Answered by this tray: per-account or window concerns, and two reads
    /// served from the mirror.
    const LOCAL: [&str; 18] = [
        "ui_demo_enabled",
        "ui_demo_platform",
        "get_snapshot",
        "get_schedule_status",
        "take_pending_settings_navigation",
        "acknowledge_settings_navigation",
        "get_system_hour12",
        "get_system_locale",
        "get_update_status",
        "set_update_policy",
        "check_for_updates",
        "set_automatic_update_checks",
        "dismiss_update",
        "set_update_notifications",
        "open_update_page",
        "open_update_download",
        "open_update_store",
        "open_project_repository",
    ];

    #[test]
    fn every_registered_command_is_classified_once() {
        let registered = registered_commands();
        assert_eq!(registered.len(), 33, "{registered:?}");
        for command in &registered {
            let forwarded = FORWARDED.contains(&command.as_str());
            let local = LOCAL.contains(&command.as_str());
            assert!(
                forwarded ^ local,
                "{command} must be forwarded or local, not both"
            );
        }
        for command in FORWARDED.iter().chain(LOCAL.iter()) {
            assert!(
                registered.iter().any(|name| name == command),
                "{command} is not registered"
            );
        }
    }

    #[test]
    fn snapshot_results_are_configuration_requests() {
        for op in SNAPSHOT_RESULTS {
            assert_eq!(access(op), Some(Access::Configure), "{op}");
        }
    }

    #[test]
    fn schedule_fields_from_the_form_are_not_a_change() {
        let mirror = AppConfiguration::default();
        let mut requested = mirror.clone();
        requested.disable_loudness_during_night_schedule = true;
        requested.night_mode_schedule.enabled = true;
        assert!(!machine_settings_differ(&requested, &mirror));
        // The form never sends the log level, so it arrives as the default.
        let mirror = AppConfiguration {
            log_level: crate::config::LogLevel::Debug,
            ..mirror
        };
        assert!(!machine_settings_differ(&requested, &mirror));
        requested.synchronize_mute = !mirror.synchronize_mute;
        assert!(machine_settings_differ(&requested, &mirror));
    }

    #[test]
    fn an_address_found_before_the_speaker_moved_is_not_a_change() {
        let mirror = AppConfiguration {
            selected_sonos_id: Some("uuid:RINCON_A".into()),
            last_known_sonos_address: Some("http://192.168.1.20:1400/xml".into()),
            ..AppConfiguration::default()
        };
        // The window still holds the address its last search found. The
        // service keeps the one it learned, so only the per-account setting
        // changes here, and an account away from the screen may change it.
        let requested = AppConfiguration {
            last_known_sonos_address: Some("http://192.168.1.10:1400/xml".into()),
            ..mirror.clone()
        };
        assert!(!machine_settings_differ(&requested, &mirror));
        let other_speaker = AppConfiguration {
            selected_sonos_id: Some("uuid:RINCON_B".into()),
            ..requested
        };
        assert!(machine_settings_differ(&other_speaker, &mirror));
    }

    use crate::config::ConfigStore;
    use tauri::test::MockRuntime;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};

    fn app_with_client() -> (tauri::App<MockRuntime>, mpsc::Receiver<Outgoing>) {
        let app = tauri::test::mock_app();
        let (_, guard) = tracing_appender::non_blocking(std::io::sink());
        app.manage(AppState::new(
            ConfigStore::new(std::env::temp_dir().join("unused-client-test-config.json")),
            AppConfiguration::default(),
            guard,
        ));
        let (outgoing, requests) = mpsc::channel(32);
        app.manage(Client {
            outgoing,
            connected: AtomicBool::new(false),
            revision: AtomicU64::new(0),
            start_at_login: AtomicBool::new(false),
            notifications_permitted: AtomicBool::new(false),
            stalled: Notify::new(),
            timing_out: AtomicBool::new(false),
        });
        (app, requests)
    }

    fn snapshot(sonos_volume: Option<u8>) -> UiSnapshot {
        UiSnapshot {
            runtime_generation: 0,
            configuration: AppConfiguration::default(),
            status: UiStatus::Synchronized,
            sonos_name: None,
            sonos_volume,
            local_volume: sonos_volume,
            muted: Some(false),
        }
    }

    /// A stand-in service on a pipe of its own, with a session connected to
    /// it and welcomed.
    struct Service {
        reader: tokio::io::ReadHalf<NamedPipeServer>,
        writer: tokio::io::WriteHalf<NamedPipeServer>,
        session: tokio::task::JoinHandle<io::Result<()>>,
    }

    async fn connected(
        app: &tauri::App<MockRuntime>,
        mut requests: mpsc::Receiver<Outgoing>,
        test: &str,
    ) -> Service {
        let name = pipe_name(&format!("svb-client-test-{}-{test}", std::process::id()));
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .in_buffer_size(1024)
            .out_buffer_size(1024)
            .create(&name)
            .unwrap();
        let pipe = ClientOptions::new().open(&name).unwrap();
        server.connect().await.unwrap();
        let (mut reader, mut writer) = tokio::io::split(server);
        let handle = app.handle().clone();
        let session =
            tokio::spawn(async move { session(&handle, "test", pipe, &mut requests).await });
        assert!(matches!(
            read_frame::<_, ClientMessage>(&mut reader, super::super::ipc::MAX_CLIENT_FRAME)
                .await
                .unwrap(),
            Some(ClientMessage::Hello { .. })
        ));
        let welcome = ServerMessage::Welcome {
            protocol: PROTOCOL,
            revision: 1,
            snapshot: snapshot(Some(20)),
            schedule: ScheduleStatus::default(),
        };
        write_frame(&mut writer, &welcome).await.unwrap();
        let client = app.state::<Client>();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !client.connected.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the session was never welcomed");
        Service {
            reader,
            writer,
            session,
        }
    }

    #[tokio::test]
    async fn a_request_waiting_for_room_in_the_pipe_does_not_stop_the_mirror() {
        let (app, requests) = app_with_client();
        let mut service = connected(&app, requests, "blocked-write").await;
        // The service is busy and reads nothing. The pipe takes the first
        // large request into its write buffer; the second must wait for it.
        let requests: Vec<_> = (0..2)
            .map(|_| {
                let handle = app.handle().clone();
                tokio::spawn(async move {
                    handle
                        .state::<Client>()
                        .request("diagnostics", json!({ "padding": "x".repeat(512 << 10) }))
                        .await
                })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(requests.iter().all(|request| !request.is_finished()));

        // What the service sends meanwhile still reaches the mirror.
        let changed = ServerMessage::Event {
            name: "runtime-status-changed".into(),
            payload: serde_json::to_value(snapshot(Some(33))).unwrap(),
        };
        write_frame(&mut service.writer, &changed).await.unwrap();
        let state = app.state::<AppState>();
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.snapshot.lock().unwrap().sonos_volume != Some(33) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the mirror stopped following the service");
        drop(service.reader);
        for request in requests {
            request.abort();
        }
        service.session.abort();
    }

    #[tokio::test]
    async fn a_request_without_an_answer_starts_the_connection_over() {
        let (app, requests) = app_with_client();
        let service = connected(&app, requests, "no-answer").await;
        let client = app.state::<Client>();
        // The service takes two requests and answers neither.
        tokio::time::pause();
        let (answer, later) = tokio::join!(client.request("diagnostics", json!({})), async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            client.request("list_audio_outputs", json!({})).await
        });
        tokio::time::resume();
        assert_eq!(answer.unwrap_err(), SERVICE_UNAVAILABLE);
        // The later one fails when the connection ends. That is no answer
        // from the service, so the stall is not reported as over.
        assert_eq!(later.unwrap_err(), SERVICE_UNAVAILABLE);
        assert!(client.timing_out.load(Ordering::SeqCst));
        let ended = tokio::time::timeout(Duration::from_secs(5), service.session)
            .await
            .expect("the connection stayed open")
            .unwrap();
        assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(service.writer);
    }
}
