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
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, Manager, Runtime,
    ipc::{Invoke, InvokeBody, InvokeError},
};
use tokio::sync::{mpsc, oneshot};

/// `HKLM\SOFTWARE\<identifier>`, value `MachineSync` (DWORD, non-zero): set by
/// whoever installs machine-wide synchronization, readable by every account.
pub(super) const MACHINE_SYNC_VALUE: &str = "MachineSync";
const RECONNECT: Duration = Duration::from_secs(2);
/// Speaker requests can take several Sonos round trips (resolve, SOAP).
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
        self.outgoing
            .send(Outgoing {
                op: op.to_owned(),
                args,
                base_revision,
                reply,
            })
            .await
            .map_err(|_| SERVICE_UNAVAILABLE.to_owned())?;
        match tokio::time::timeout(REQUEST_TIMEOUT, response).await {
            Ok(Ok(result)) => result,
            _ => Err(SERVICE_UNAVAILABLE.into()),
        }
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
    let (incoming_sender, mut incoming) = mpsc::channel::<ServerMessage>(64);
    let reader = tokio::spawn(async move {
        while let Ok(Some(message)) =
            read_frame::<_, ServerMessage>(&mut reader, MAX_SERVER_FRAME).await
        {
            if incoming_sender.send(message).await.is_err() {
                break;
            }
        }
    });
    let client = app.state::<Client>();
    let mut pending: HashMap<u64, oneshot::Sender<Result<Reply, String>>> = HashMap::new();
    let mut next_id = 0_u64;
    let result = loop {
        let welcomed = client.connected.load(Ordering::SeqCst);
        tokio::select! {
            message = incoming.recv() => {
                let Some(message) = message else { break Ok(()) };
                match message {
                    ServerMessage::Welcome { protocol, revision, snapshot, schedule } => {
                        if protocol != PROTOCOL {
                            break Err(io::Error::other("incompatible service"));
                        }
                        welcome(app, revision, snapshot, schedule);
                    }
                    ServerMessage::Incompatible { protocol } => {
                        tracing::warn!(protocol, "service speaks another protocol version");
                        break Ok(());
                    }
                    ServerMessage::Response { id, ok, error, revision } => {
                        if let Some(reply) = pending.remove(&id) {
                            let _ = reply.send(error.map_or_else(
                                || Ok(Reply { value: ok.unwrap_or(Value::Null), revision }),
                                Err,
                            ));
                        }
                    }
                    ServerMessage::Event { name, payload } => relay(app, &name, payload),
                    ServerMessage::Configuration { revision, configuration } => {
                        apply_configuration(app, revision, configuration);
                    }
                    ServerMessage::Notify { title, body } => toast(app, title, body),
                    ServerMessage::Stopping => break Ok(()),
                }
            }
            request = requests.recv(), if welcomed => {
                let Some(request) = request else { break Ok(()) };
                next_id += 1;
                let message = ClientMessage::Request {
                    id: next_id,
                    op: request.op,
                    args: request.args,
                    base_revision: request.base_revision,
                };
                pending.insert(next_id, request.reply);
                if let Err(error) = write_frame(&mut writer, &message).await {
                    break Err(error);
                }
            }
        }
    };
    reader.abort();
    for reply in pending.into_values() {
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
    let handle = app.clone();
    tauri::async_runtime::spawn(async move { refresh_permission(&handle).await });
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
        Err(error) => return offline(app, op, error),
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
}
