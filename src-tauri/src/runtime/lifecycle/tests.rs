//! The production supervisor, driven against a loopback speaker that records
//! every request and a scripted local output.
//!
//! In `ui-demo` builds every session resolves the process-wide demo speaker
//! instead, so only the test that needs no speaker runs there.
#![cfg_attr(feature = "ui-demo", allow(dead_code))]
use super::super::run_supervisor;
use crate::{
    config::{AppConfiguration, ConfigStore},
    host::SyncHost,
    state::AppState,
};
use async_trait::async_trait;
use serde::Serialize;
use speaker_volume_bridge_domain::{
    LocalAudioState, LocalOrigin, MuteState, NormalizedVolume, SonosVolume, VolumeMapping,
};
use speaker_volume_bridge_platform_audio::{
    PlatformAudioError, SystemAudioController, SystemAudioEvent,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, Semaphore, broadcast, mpsc, watch},
    task::JoinHandle,
    time::Instant,
};

const SPEAKER_ID: &str = "uuid:RINCON_LIFECYCLE01400";
const WAIT: Duration = Duration::from_secs(10);

type Output = Result<Arc<dyn SystemAudioController>, PlatformAudioError>;

/// What the loopback speaker answers with. Tests change it while a session runs.
struct Persona {
    udn: String,
    volume: u8,
    /// The subscription length granted, in seconds.
    granted: u64,
    /// The next renewals are refused with 412, as by a speaker that does not
    /// know them.
    refuse_renewals: usize,
    /// The next description requests get no answer.
    refuse_gets: usize,
    // Fork (ADR 0908): the speaker's mute, and where its events go.
    muted: bool,
    callback: Option<String>,
    sid: Option<String>,
    /// The last event sequence number sent for the current subscription.
    seq: u32,
}

/// A speaker that answers just what a session needs, and records the requests.
struct RecordingSpeaker {
    location: String,
    persona: Arc<Mutex<Persona>>,
    log: Arc<Mutex<Vec<String>>>,
    held_replies: Option<Arc<Semaphore>>,
    task: JoinHandle<()>,
}

impl Drop for RecordingSpeaker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl RecordingSpeaker {
    async fn start(volume: u8) -> Self {
        Self::start_with(volume, None).await
    }

    /// Records each new SUBSCRIBE, creating the subscription, but holds its
    /// reply until `send_subscribe_reply`.
    async fn holding_subscribe_replies(volume: u8) -> Self {
        Self::start_with(volume, Some(Arc::new(Semaphore::new(0)))).await
    }

    async fn start_with(volume: u8, held_replies: Option<Arc<Semaphore>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let location = format!("http://{}/device.xml", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&log);
        let persona = Arc::new(Mutex::new(Persona {
            udn: SPEAKER_ID.to_owned(),
            volume,
            granted: 300,
            refuse_renewals: 0,
            refuse_gets: 0,
            muted: false,
            callback: None,
            sid: None,
            seq: 0,
        }));
        let answering = Arc::clone(&persona);
        let held = held_replies.clone();
        let task = tokio::spawn(async move {
            let subscriptions = Arc::new(AtomicUsize::new(0));
            while let Ok((stream, _)) = listener.accept().await {
                let log = Arc::clone(&recorded);
                let persona = Arc::clone(&answering);
                let subscriptions = Arc::clone(&subscriptions);
                let held = held.clone();
                tokio::spawn(async move {
                    let _ = answer(stream, &persona, &log, &subscriptions, held.as_deref()).await;
                });
            }
        });
        Self {
            location,
            persona,
            log,
            held_replies,
            task,
        }
    }

    /// From now on another speaker answers at this address, as after the
    /// router gave the selected speaker's address to another one.
    fn become_another_speaker(&self, volume: u8) {
        let mut persona = self.persona.lock().unwrap();
        persona.udn = "uuid:RINCON_IMPOSTOR001400".to_owned();
        persona.volume = volume;
    }

    fn change(&self, change: impl FnOnce(&mut Persona)) {
        change(&mut self.persona.lock().unwrap());
    }

    fn send_subscribe_reply(&self) {
        if let Some(held) = &self.held_replies {
            held.add_permits(1);
        }
    }

    fn configuration(&self) -> AppConfiguration {
        AppConfiguration {
            selected_sonos_id: Some(SPEAKER_ID.into()),
            last_known_sonos_address: Some(self.location.clone()),
            follow_default_audio_device: false,
            fixed_audio_device_id: Some("scripted".into()),
            two_way_synchronization: true,
            // No periodic reads: the only timers a session has are its own deadlines.
            fallback_polling: false,
            maximum_sonos_volume: SonosVolume::MAX,
            mapping: VolumeMapping::Linear,
            ..AppConfiguration::default()
        }
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn position(&self, entry: &str) -> usize {
        let log = self.log();
        log.iter()
            .position(|recorded| recorded == entry)
            .unwrap_or_else(|| panic!("{entry} is not in {log:?}"))
    }

    /// The index of the first description request after `index`.
    fn next_get(&self, index: usize) -> usize {
        let log = self.log();
        log.iter()
            .skip(index)
            .position(|recorded| recorded == "GET")
            .map_or_else(
                || panic!("no GET after {index} in {log:?}"),
                |at| at + index,
            )
    }

    async fn wait_for(&self, entry: &str) {
        for _ in 0..100 {
            if self.log().iter().any(|recorded| recorded == entry) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{entry} never reached the speaker: {:?}", self.log());
    }

    /// The speaker's (volume, muted).
    fn state(&self) -> (u8, bool) {
        let persona = self.persona.lock().unwrap();
        (persona.volume, persona.muted)
    }

    /// The mute values written to the speaker, in order.
    fn mute_writes(&self) -> Vec<String> {
        self.log()
            .into_iter()
            .filter(|entry| entry.starts_with("POST SetMute"))
            .collect()
    }

    /// Sends the speaker's volume and mute to the subscribed session, as a
    /// Sonos speaker does after each change.
    async fn notify(&self) {
        let (callback, sid, seq, volume, muted) = {
            let mut persona = self.persona.lock().unwrap();
            persona.seq += 1;
            (
                persona.callback.clone().expect("nothing is subscribed"),
                persona.sid.clone().expect("nothing is subscribed"),
                persona.seq,
                persona.volume,
                u8::from(persona.muted),
            )
        };
        let callback = url::Url::parse(&callback).unwrap();
        let address = callback.socket_addrs(|| None).unwrap()[0];
        let body = format!(
            "<LastChange>&lt;Event&gt;&lt;InstanceID val=\"0\"&gt;&lt;Volume channel=\"Master\" val=\"{volume}\"/&gt;&lt;Mute channel=\"Master\" val=\"{muted}\"/&gt;&lt;/InstanceID&gt;&lt;/Event&gt;</LastChange>"
        );
        let request = format!(
            "NOTIFY {} HTTP/1.1\r\nHOST: {address}\r\nCONTENT-TYPE: text/xml\r\nNT: upnp:event\r\nNTS: upnp:propchange\r\nSID: {sid}\r\nSEQ: {seq}\r\nContent-Length: {}\r\n\r\n{body}",
            callback.path(),
            body.len()
        );
        let mut stream = TcpStream::connect(address).await.unwrap();
        // The listener takes a notification from a single read.
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    /// One touch of volume up, as measured on a Sonos Ray: muted, it unmutes
    /// and jumps to 15; otherwise it steps up by 2.
    async fn tap_up(&self) {
        self.change(|persona| {
            persona.volume = if persona.muted {
                15
            } else {
                (persona.volume + 2).min(100)
            };
            persona.muted = false;
        });
        self.notify().await;
    }

    /// One touch of volume down: the speaker unmutes and steps down by 2.
    async fn tap_down(&self) {
        self.change(|persona| {
            persona.volume = persona.volume.saturating_sub(2);
            persona.muted = false;
        });
        self.notify().await;
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

async fn answer(
    mut stream: TcpStream,
    persona: &Mutex<Persona>,
    log: &Mutex<Vec<String>>,
    subscriptions: &AtomicUsize,
    held_replies: Option<&Semaphore>,
) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    let request = loop {
        let mut chunk = [0; 4096];
        let size = stream.read(&mut chunk).await?;
        if size == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..size]);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = header(head, "Content-Length").map_or(0, |v| v.parse().unwrap_or(0));
            if body.len() >= length {
                break text;
            }
        }
    };
    let head = request.split("\r\n\r\n").next().unwrap_or_default();
    let method = head.split_whitespace().next().unwrap_or_default();
    let mut headers = String::new();
    let mut status = "200 OK";
    let (udn, volume, muted, granted) = {
        let mut persona = persona.lock().unwrap();
        if method == "GET" && persona.refuse_gets > 0 {
            // The connection closes with no answer, as when the speaker is
            // briefly out of reach.
            persona.refuse_gets -= 1;
            drop(persona);
            log.lock().unwrap().push("GET".to_owned());
            return Ok(());
        }
        if method == "SUBSCRIBE"
            && header(head, "CALLBACK").is_none()
            && persona.refuse_renewals > 0
        {
            persona.refuse_renewals -= 1;
            status = "412 Precondition Failed";
        }
        (
            persona.udn.clone(),
            persona.volume,
            persona.muted,
            persona.granted,
        )
    };
    let (entry, body) = match method {
        "GET" => ("GET".to_owned(), description(&udn)),
        "POST" => soap(&request, persona, volume, muted),
        "SUBSCRIBE" => {
            let entry = if let Some(callback) = header(head, "CALLBACK") {
                let sid = format!(
                    "uuid:sub-{}",
                    subscriptions.fetch_add(1, Ordering::SeqCst) + 1
                );
                {
                    let mut persona = persona.lock().unwrap();
                    persona.callback = Some(callback.trim_matches(['<', '>']).to_owned());
                    persona.sid = Some(sid.clone());
                    persona.seq = 0;
                }
                headers = format!("SID: {sid}\r\nTIMEOUT: Second-{granted}\r\n");
                format!("SUBSCRIBE {sid}")
            } else {
                let sid = header(head, "SID").unwrap_or_default();
                if status.starts_with("200") {
                    headers = format!("SID: {sid}\r\nTIMEOUT: Second-{granted}\r\n");
                }
                format!("RENEW {sid}")
            };
            (entry, String::new())
        }
        "UNSUBSCRIBE" => (
            format!("UNSUBSCRIBE {}", header(head, "SID").unwrap_or_default()),
            String::new(),
        ),
        other => (other.to_owned(), String::new()),
    };
    let new_subscription = entry.starts_with("SUBSCRIBE ");
    log.lock().unwrap().push(entry);
    if new_subscription && let Some(held) = held_replies {
        held.acquire().await.unwrap().forget();
    }
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

/// Answers a SOAP action, and returns its log entry and response body. A
/// volume or mute write takes effect, and the log shows its value.
fn soap(request: &str, persona: &Mutex<Persona>, volume: u8, muted: bool) -> (String, String) {
    let head = request.split("\r\n\r\n").next().unwrap_or_default();
    let action = header(head, "SOAPACTION")
        .and_then(|value| value.split_once('#'))
        .map_or("", |(_, action)| action.trim_end_matches('"'));
    let body = match action {
        "GetVolume" => format!("<Response><CurrentVolume>{volume}</CurrentVolume></Response>"),
        "GetMute" => format!(
            "<Response><CurrentMute>{}</CurrentMute></Response>",
            u8::from(muted)
        ),
        _ => "<Response/>".to_owned(),
    };
    let desired = |element: &str| {
        request
            .split_once(&format!("<{element}>"))
            .and_then(|(_, rest)| rest.split_once(&format!("</{element}>")))
            .and_then(|(value, _)| value.trim().parse::<u8>().ok())
    };
    match (action, desired("DesiredVolume"), desired("DesiredMute")) {
        ("SetVolume", Some(value), _) => {
            persona.lock().unwrap().volume = value;
            (format!("POST SetVolume {value}"), body)
        }
        ("SetMute", _, Some(value)) => {
            persona.lock().unwrap().muted = value == 1;
            (format!("POST SetMute {value}"), body)
        }
        _ => (format!("POST {action}"), body),
    }
}

fn description(udn: &str) -> String {
    format!(
        r"<root><device><friendlyName>Lifecycle test</friendlyName>
<UDN>{udn}</UDN><modelName>Sonos Ray</modelName><modelNumber>S36</modelNumber><serviceList>
<service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/control</controlURL><eventSubURL>/events</eventSubURL></service>
<service><serviceType>urn:schemas-upnp-org:service:DeviceProperties:1</serviceType><controlURL>/properties</controlURL></service>
</serviceList></device></root>"
    )
}

/// A local output whose state only the session changes.
struct ScriptedAudio {
    state: Mutex<LocalAudioState>,
    writes: AtomicUsize,
    events: broadcast::Sender<SystemAudioEvent>,
    closed: bool,
    gate: Option<(Notify, Semaphore)>,
    echo: AtomicBool,
}

impl ScriptedAudio {
    fn with(volume: u8, closed: bool, gated: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(LocalAudioState {
                volume: NormalizedVolume::new(volume).unwrap(),
                muted: MuteState(false),
            }),
            writes: AtomicUsize::new(0),
            events: broadcast::channel(8).0,
            closed,
            gate: gated.then(|| (Notify::new(), Semaphore::new(0))),
            echo: AtomicBool::new(false),
        })
    }

    fn new(volume: u8) -> Arc<Self> {
        Self::with(volume, false, false)
    }

    fn at(volume: u8, muted: bool) -> Arc<Self> {
        let audio = Self::new(volume);
        audio.state.lock().unwrap().muted = MuteState(muted);
        audio
    }

    fn state(&self) -> LocalAudioState {
        *self.state.lock().unwrap()
    }

    /// The user changes this output, and Windows reports volume and mute
    /// in one callback, as when it mutes itself at 0.
    fn user_sets(&self, volume: u8, muted: bool) {
        let state = LocalAudioState {
            volume: NormalizedVolume::new(volume).unwrap(),
            muted: MuteState(muted),
        };
        *self.state.lock().unwrap() = state;
        let _ = self.events.send(SystemAudioEvent::StateChanged {
            state,
            origin: LocalOrigin::User,
        });
    }

    /// Report the session's own writes back as application events, as the
    /// native adapters do.
    fn echo_writes(&self) {
        self.echo.store(true, Ordering::SeqCst);
    }

    fn echo(&self) {
        if self.echo.load(Ordering::SeqCst) {
            let state = *self.state.lock().unwrap();
            let _ = self.events.send(SystemAudioEvent::StateChanged {
                state,
                origin: LocalOrigin::Application,
            });
        }
    }

    /// Wait until the session has taken every event this output sent.
    async fn drained(&self) {
        tokio::time::timeout(WAIT, async {
            while !self.events.is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the session never took the output's events");
    }

    /// Its event stream is already closed, so its session ends at once.
    fn closed(volume: u8) -> Arc<Self> {
        Self::with(volume, true, false)
    }

    /// The first read waits until `open` is called.
    fn gated(volume: u8) -> Arc<Self> {
        Self::with(volume, false, true)
    }

    fn unplug(&self) {
        let _ = self
            .events
            .send(SystemAudioEvent::DeviceUnavailable { device_id: None });
    }

    async fn entered(&self) {
        if let Some((entered, _)) = &self.gate {
            tokio::time::timeout(WAIT, entered.notified())
                .await
                .expect("the session never read the output");
        }
    }

    fn open(&self) {
        if let Some((_, gate)) = &self.gate {
            gate.add_permits(1);
        }
    }

    fn writes(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }

    /// The user sets this output's volume with a key.
    fn volume_by_key(&self, volume: u8) {
        let state = {
            let mut state = self.state.lock().unwrap();
            state.volume = NormalizedVolume::new(volume).unwrap();
            *state
        };
        let _ = self.events.send(SystemAudioEvent::StateChanged {
            state,
            origin: LocalOrigin::User,
        });
    }

    /// The user mutes this output with a key.
    fn mute_by_key(&self) {
        let state = {
            let mut state = self.state.lock().unwrap();
            state.muted = MuteState(true);
            *state
        };
        let _ = self.events.send(SystemAudioEvent::StateChanged {
            state,
            origin: LocalOrigin::User,
        });
    }
}

#[async_trait]
impl SystemAudioController for ScriptedAudio {
    async fn current_state(&self) -> Result<LocalAudioState, PlatformAudioError> {
        if let Some((entered, gate)) = &self.gate {
            entered.notify_one();
            let _permit = gate.acquire().await;
        }
        Ok(*self.state.lock().unwrap())
    }

    async fn set_volume(
        &self,
        volume: NormalizedVolume,
        _: LocalOrigin,
    ) -> Result<(), PlatformAudioError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.state.lock().unwrap().volume = volume;
        self.echo();
        Ok(())
    }

    async fn set_muted(&self, muted: bool, _: LocalOrigin) -> Result<(), PlatformAudioError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.state.lock().unwrap().muted = MuteState(muted);
        self.echo();
        Ok(())
    }

    fn subscribe(&self) -> broadcast::Receiver<SystemAudioEvent> {
        if self.closed {
            broadcast::channel(1).1
        } else {
            self.events.subscribe()
        }
    }
}

/// A host that reports each status with the (possibly paused) clock's time,
/// and hands each session the next scripted output.
#[derive(Clone)]
struct TestHost(Arc<HostInner>);

struct HostInner {
    state: AppState,
    statuses: mpsc::UnboundedSender<(String, Instant)>,
    outputs: Mutex<VecDeque<Output>>,
}

type Statuses = mpsc::UnboundedReceiver<(String, Instant)>;

impl TestHost {
    fn new(configuration: AppConfiguration) -> (Self, Statuses) {
        Self::with_store(
            configuration,
            ConfigStore::new(std::env::temp_dir().join("unused-lifecycle-test-config.json")),
        )
    }

    fn with_store(configuration: AppConfiguration, store: ConfigStore) -> (Self, Statuses) {
        let (_, guard) = tracing_appender::non_blocking(std::io::sink());
        let (statuses, received) = mpsc::unbounded_channel();
        let host = Self(Arc::new(HostInner {
            state: AppState::new(store, configuration, guard),
            statuses,
            outputs: Mutex::default(),
        }));
        (host, received)
    }

    fn queue(&self, output: Output) {
        self.0.outputs.lock().unwrap().push_back(output);
    }

    fn queue_audio(&self, audio: &Arc<ScriptedAudio>) {
        let audio: Arc<dyn SystemAudioController> = audio.clone();
        self.queue(Ok(audio));
    }

    /// Runs one generation directly on the test runtime.
    fn supervise(&self, configuration: AppConfiguration) -> (watch::Sender<bool>, JoinHandle<()>) {
        let (stop, shutdown) = watch::channel(false);
        let snapshot = Arc::clone(&self.app_state().snapshot);
        let generation = snapshot.lock().unwrap().runtime_generation;
        let task = tokio::spawn(run_supervisor(
            configuration,
            snapshot,
            self.clone(),
            generation,
            shutdown,
        ));
        (stop, task)
    }
}

#[async_trait]
impl SyncHost for TestHost {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> tauri::Result<()> {
        if event == "runtime-status-changed"
            && let Some(status) = serde_json::to_value(payload)?["status"].as_str()
        {
            let _ = self.0.statuses.send((status.to_owned(), Instant::now()));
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

    fn local_audio_override(&self, _: &AppConfiguration) -> Option<Output> {
        Some(
            self.0
                .outputs
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err(PlatformAudioError::DeviceUnavailable)),
        )
    }
}

fn is_failure(status: &str) -> bool {
    !matches!(
        status,
        "connecting" | "synchronized" | "subscriptionDegraded" | "waitingForSonosConfirmation"
    )
}

/// The next status matching `wanted`, in real time.
async fn next_status(statuses: &mut Statuses, wanted: impl Fn(&str) -> bool) -> Instant {
    tokio::time::timeout(WAIT, async {
        loop {
            let (status, at) = statuses.recv().await.expect("the supervisor ended");
            if wanted(&status) {
                return at;
            }
        }
    })
    .await
    .expect("status not reached")
}

/// Waits for the next failure, then lets the clock jump through the
/// supervisor's wait, and returns that wait. Network requests run in real
/// time: a paused clock would fire their timeouts.
async fn timed_retry(statuses: &mut Statuses) -> Duration {
    let failed = next_status(statuses, is_failure).await;
    tokio::time::pause();
    let retried = loop {
        // While paused, the supervisor's wait is the only pending timer.
        let (status, at) = statuses.recv().await.expect("the supervisor ended");
        if status == "connecting" {
            break at;
        }
    };
    tokio::time::resume();
    retried - failed
}

fn assert_waits(waits: &[Duration], expected: &[u32]) {
    let seconds: Vec<f64> = waits.iter().map(Duration::as_secs_f64).collect();
    assert_eq!(seconds.len(), expected.len(), "{seconds:?}");
    for (wait, expected) in seconds.iter().zip(expected) {
        assert!(
            (wait - f64::from(*expected)).abs() < 0.1,
            "waits {seconds:?}, expected {expected:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn failed_attempts_retry_every_two_seconds_for_the_first_minute() {
    // A blank speaker id fails at once without any I/O, in every build.
    let configuration = AppConfiguration {
        selected_sonos_id: Some(" ".into()),
        ..AppConfiguration::default()
    };
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let (stop, supervisor) = host.supervise(configuration);
    let mut attempts = Vec::new();
    while attempts.len() < 38 {
        let (status, at) = statuses.recv().await.unwrap();
        if status == "connecting" {
            attempts.push(at);
        }
    }
    stop.send(true).unwrap();
    supervisor.await.unwrap();

    let gaps: Vec<u64> = attempts
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_secs())
        .collect();
    // At a computer start the network comes up within the first minute.
    assert_eq!(gaps[..30], [2; 30]);
    // Afterwards the usual bounded doubling takes over.
    assert_eq!(gaps[30..], [1, 2, 4, 8, 16, 30, 30]);
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_stable_session_resets_the_delay_and_every_session_releases_its_subscription() {
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    for _ in 0..6 {
        host.queue(Err(PlatformAudioError::DeviceUnavailable));
    }
    let stable = ScriptedAudio::new(25);
    host.queue_audio(&stable);
    host.queue_audio(&ScriptedAudio::closed(25));
    let (stop, supervisor) = host.supervise(configuration);

    // Step out of the first minute's fast retries; five failures then raise
    // the delay to its 30 s ceiling, as an earlier sleep did in the field.
    next_status(&mut statuses, is_failure).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(61)).await;
    tokio::time::resume();
    let mut waits = Vec::new();
    for _ in 0..5 {
        waits.push(timed_retry(&mut statuses).await);
    }

    // A session that runs for a while, then loses its output (a USB unplug).
    next_status(&mut statuses, |status| status == "synchronized").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    stable.unplug();
    waits.push(timed_retry(&mut statuses).await);
    // A session that ends right after connecting keeps doubling.
    waits.push(timed_retry(&mut statuses).await);

    next_status(&mut statuses, is_failure).await;
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();

    assert_waits(&waits, &[1, 2, 4, 8, 16, 1, 2]);
    // Each subscription is released before the next attempt starts.
    for sid in ["uuid:sub-1", "uuid:sub-2"] {
        let subscribed = speaker.position(&format!("SUBSCRIBE {sid}"));
        assert!(
            speaker.position(&format!("UNSUBSCRIBE {sid}")) < speaker.next_get(subscribed),
            "{:?}",
            speaker.log()
        );
    }
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_stopped_session_releases_its_subscription() {
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();

    assert!(
        speaker.log().contains(&"UNSUBSCRIBE uuid:sub-1".to_owned()),
        "{:?}",
        speaker.log()
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_stop_while_a_subscribe_waits_for_its_reply_still_releases_it() {
    let speaker = RecordingSpeaker::holding_subscribe_replies(25).await;
    let configuration = speaker.configuration();
    let (host, _statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    // The speaker has created the subscription; its reply is still on the way.
    speaker.wait_for("SUBSCRIBE uuid:sub-1").await;
    stop.send(true).unwrap();
    speaker.send_subscribe_reply();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();

    assert!(
        speaker.log().contains(&"UNSUBSCRIBE uuid:sub-1".to_owned()),
        "{:?}",
        speaker.log()
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_generation_stopped_during_setup_never_touches_local_audio() {
    // In two-way mode the speaker's 40 would be applied to the local 20.
    let speaker = RecordingSpeaker::start(40).await;
    let configuration = speaker.configuration();
    let (host, _statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::gated(20);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);

    output.entered().await;
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();
    output.open();
    tokio::task::yield_now().await;

    assert_eq!(output.writes(), 0);
    assert!(
        !speaker
            .log()
            .iter()
            .any(|entry| entry.starts_with("SUBSCRIBE")),
        "{:?}",
        speaker.log()
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_restart_releases_the_previous_generations_subscription() {
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration);
    host.queue_audio(&ScriptedAudio::new(25));
    host.queue_audio(&ScriptedAudio::new(25));

    // The production entry point, as a settings save restarts it.
    host.app_state().start_runtime(host.clone());
    next_status(&mut statuses, |status| status == "synchronized").await;
    host.app_state().start_runtime(host.clone());
    next_status(&mut statuses, |status| status == "synchronized").await;
    speaker.wait_for("UNSUBSCRIBE uuid:sub-1").await;
    assert!(!speaker.log().contains(&"UNSUBSCRIBE uuid:sub-2".to_owned()));

    host.app_state().stop_runtime();
    speaker.wait_for("UNSUBSCRIBE uuid:sub-2").await;
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_speaker_answering_from_this_computer_is_used_but_not_saved() {
    use super::super::address;
    // As a release build does: the loopback test speaker counts as an
    // address of this computer, which another account could serve.
    address::tests::checks_addresses();
    let speaker = RecordingSpeaker::start(25).await;
    let stale = abandoned_address().await;
    let configuration = AppConfiguration {
        last_known_sonos_address: Some(stale.clone()),
        ..speaker.configuration()
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.json");
    ConfigStore::new(path.clone()).save(&configuration).unwrap();
    let (host, mut statuses) =
        TestHost::with_store(configuration.clone(), ConfigStore::new(path.clone()));
    address::tests::discovers(vec![url::Url::parse(&speaker.location).unwrap()]);
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // A save would have been done by now.
    tokio::time::sleep(Duration::from_millis(300)).await;
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();
    let stored = ConfigStore::new(path).load_or_default().unwrap();
    assert_eq!(stored.last_known_sonos_address, Some(stale.clone()));
    assert_eq!(
        host.app_state()
            .configuration
            .lock()
            .unwrap()
            .last_known_sonos_address,
        Some(stale)
    );
}

/// A speaker address nothing answers at any more.
#[cfg(not(feature = "ui-demo"))]
async fn abandoned_address() -> String {
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    format!("http://{}/device.xml", gone.local_addr().unwrap())
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_speaker_found_at_a_new_address_is_saved_without_a_restart() {
    use super::super::address;
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = AppConfiguration {
        last_known_sonos_address: Some(abandoned_address().await),
        ..speaker.configuration()
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.json");
    let store = ConfigStore::new(path.clone());
    store.save(&configuration).unwrap();
    let (host, mut statuses) = TestHost::with_store(configuration.clone(), ConfigStore::new(path));
    let generation = host.app_state().snapshot.lock().unwrap().runtime_generation;
    // As after the router gave the speaker a new address.
    address::tests::discovers(vec![url::Url::parse(&speaker.location).unwrap()]);
    let first = ScriptedAudio::new(25);
    host.queue_audio(&first);
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    let saved = Some(speaker.location.clone());
    tokio::time::timeout(WAIT, async {
        while store.load_or_default().unwrap().last_known_sonos_address != saved {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the new address was never saved");
    let state = host.app_state();
    assert_eq!(
        state.configuration.lock().unwrap().last_known_sonos_address,
        saved
    );
    assert_eq!(
        state
            .snapshot
            .lock()
            .unwrap()
            .configuration
            .last_known_sonos_address,
        saved
    );

    // The same generation's next session goes straight to the saved address:
    // discovery finds nothing now.
    address::tests::discovers(Vec::new());
    first.unplug();
    timed_retry(&mut statuses).await;
    next_status(&mut statuses, |status| status == "synchronized").await;
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();
    // Saving the address restarted nothing.
    assert_eq!(
        state.snapshot.lock().unwrap().runtime_generation,
        generation
    );
    assert_eq!(
        state
            .snapshot
            .lock()
            .unwrap()
            .configuration
            .selected_sonos_id,
        Some(SPEAKER_ID.into())
    );
}

// Fork (ADR 0907): the session checks who answers at the speaker's address,
// and that the speaker's events can still reach this computer.

/// The statuses received so far, without waiting.
fn drain(statuses: &mut Statuses) -> Vec<String> {
    let mut seen = Vec::new();
    while let Ok((status, _)) = statuses.try_recv() {
        seen.push(status);
    }
    seen
}

/// The session ends with `expected`, not some other failure first.
async fn first_failure_is(statuses: &mut Statuses, expected: &str) {
    let failure = tokio::time::timeout(WAIT, async {
        loop {
            let (status, _) = statuses.recv().await.expect("the supervisor ended");
            if is_failure(&status) {
                return status;
            }
        }
    })
    .await
    .expect("the session never ended");
    assert_eq!(failure, expected);
}

/// Requests the speaker received from `entry` on.
fn after(speaker: &RecordingSpeaker, entry: &str) -> Vec<String> {
    speaker.log()[speaker.position(entry)..].to_vec()
}

async fn stop_supervisor(stop: &watch::Sender<bool>, supervisor: JoinHandle<()>) {
    stop.send(true).unwrap();
    tokio::time::timeout(WAIT, supervisor)
        .await
        .unwrap()
        .unwrap();
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn after_a_sleep_the_first_read_asks_who_answers_at_the_address() {
    use super::super::{address, session_check};
    // The selected speaker is nowhere else to be found.
    address::tests::discovers(Vec::new());
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = AppConfiguration {
        fallback_polling: true,
        ..speaker.configuration()
    };
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // Another speaker took the address while the computer slept, and happens
    // to play at the same volume.
    speaker.become_another_speaker(25);
    session_check::tests::as_after_a_sleep();
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    stop_supervisor(&stop, supervisor).await;

    // The 5 s read asked first, and nothing was read from the other speaker.
    let since = after(&speaker, "SUBSCRIBE uuid:sub-1");
    assert!(since.contains(&"GET".to_owned()), "{since:?}");
    assert!(!since.contains(&"POST GetVolume".to_owned()), "{since:?}");
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn another_speakers_volume_is_never_applied_to_this_computer() {
    use super::super::address;
    address::tests::discovers(Vec::new());
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = AppConfiguration {
        fallback_polling: true,
        ..speaker.configuration()
    };
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(25);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // No check is due: the read itself shows a change.
    speaker.become_another_speaker(80);
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    stop_supervisor(&stop, supervisor).await;

    assert_eq!(output.writes(), 0);
    assert_eq!(output.current_state().await.unwrap().volume.get(), 25);
    let since = after(&speaker, "SUBSCRIBE uuid:sub-1");
    assert!(since.contains(&"POST GetVolume".to_owned()), "{since:?}");
    assert!(
        !since.contains(&"SUBSCRIBE uuid:sub-2".to_owned()),
        "{since:?}"
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_key_press_after_a_sleep_never_reaches_another_speaker() {
    use super::super::{address, session_check};
    address::tests::discovers(Vec::new());
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(25);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    speaker.become_another_speaker(25);
    session_check::tests::as_after_a_sleep();
    output.mute_by_key();
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    stop_supervisor(&stop, supervisor).await;

    let since = after(&speaker, "SUBSCRIBE uuid:sub-1");
    assert!(since.contains(&"GET".to_owned()), "{since:?}");
    assert!(
        !since.iter().any(|entry| entry.starts_with("POST Set")),
        "{since:?}"
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_quiet_session_without_polling_still_checks_the_speaker() {
    use super::super::{address, session_check};
    address::tests::discovers(Vec::new());
    session_check::tests::checks_every(Duration::from_millis(300));
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    speaker.become_another_speaker(25);
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    stop_supervisor(&stop, supervisor).await;
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_lost_subscription_is_not_taken_up_again_with_another_speaker() {
    use super::super::address;
    address::tests::discovers(Vec::new());
    let speaker = RecordingSpeaker::start(25).await;
    // Short subscriptions: the first renewal comes after 1.6 s.
    speaker.change(|persona| persona.granted = 2);
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // The other speaker does not know the subscription.
    speaker.change(|persona| persona.refuse_renewals = usize::MAX);
    speaker.become_another_speaker(25);
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    // Past the 5 s after which a lost subscription used to be taken up again.
    tokio::time::sleep(Duration::from_secs(6)).await;
    stop_supervisor(&stop, supervisor).await;

    let since = after(&speaker, "RENEW uuid:sub-1");
    assert!(since.contains(&"GET".to_owned()), "{since:?}");
    assert!(
        !since.contains(&"SUBSCRIBE uuid:sub-2".to_owned()),
        "{since:?}"
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_renewal_the_speaker_refuses_is_followed_by_a_new_subscription_at_once() {
    let speaker = RecordingSpeaker::start(25).await;
    speaker.change(|persona| persona.granted = 2);
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // As after the speaker restarted and forgot the subscription.
    speaker.change(|persona| persona.refuse_renewals = 1);
    speaker.wait_for("RENEW uuid:sub-1").await;
    let refused = Instant::now();
    speaker.wait_for("SUBSCRIBE uuid:sub-2").await;
    let resubscribed = refused.elapsed();
    stop_supervisor(&stop, supervisor).await;

    assert!(resubscribed < Duration::from_secs(2), "{resubscribed:?}");
    // The speaker was asked who it is first, and the session went on.
    let renewal = speaker.position("RENEW uuid:sub-1");
    assert!(
        speaker.next_get(renewal) < speaker.position("SUBSCRIBE uuid:sub-2"),
        "{:?}",
        speaker.log()
    );
    let seen = drain(&mut statuses);
    assert!(!seen.iter().any(|status| is_failure(status)), "{seen:?}");
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_listener_address_this_computer_lost_brings_a_new_subscription() {
    use super::super::session_check;
    session_check::tests::checks_every(Duration::from_millis(300));
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // The route toward the speaker now leaves from another address, and the
    // listener's address is no longer this computer's.
    let elsewhere = std::net::Ipv4Addr::new(127, 0, 0, 2).into();
    session_check::tests::routes_from(Some(elsewhere), Some(false));
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    // The next session binds its listener to the current address.
    session_check::tests::routes_from(None, None);
    next_status(&mut statuses, |status| status == "synchronized").await;
    // It keeps running through several checks.
    tokio::time::sleep(Duration::from_secs(1)).await;
    stop_supervisor(&stop, supervisor).await;

    let log = speaker.log();
    let released = speaker.position("UNSUBSCRIBE uuid:sub-1");
    assert!(
        released < speaker.position("SUBSCRIBE uuid:sub-2"),
        "{log:?}"
    );
    let replacement = after(&speaker, "SUBSCRIBE uuid:sub-2");
    assert!(
        replacement.iter().filter(|entry| *entry == "GET").count() >= 2,
        "{replacement:?}"
    );
    assert_eq!(
        replacement
            .iter()
            .filter(|entry| entry.starts_with("UNSUBSCRIBE"))
            .count(),
        1,
        "only the stop releases the replacement: {replacement:?}"
    );
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn another_preferred_route_alone_keeps_the_session() {
    use super::super::session_check;
    session_check::tests::checks_every(Duration::from_millis(300));
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // A second network connection is preferred now, but the listener's
    // address is still this computer's and still gets the speaker's events.
    let elsewhere = std::net::Ipv4Addr::new(127, 0, 0, 2).into();
    session_check::tests::routes_from(Some(elsewhere), Some(true));
    let gets = speaker.log().iter().filter(|entry| *entry == "GET").count();
    tokio::time::sleep(Duration::from_secs(1)).await;
    stop_supervisor(&stop, supervisor).await;

    let log = speaker.log();
    assert!(
        log.iter().filter(|entry| *entry == "GET").count() >= gets + 2,
        "{log:?}"
    );
    assert!(!log.contains(&"SUBSCRIBE uuid:sub-2".to_owned()), "{log:?}");
    let seen = drain(&mut statuses);
    assert!(!seen.iter().any(|status| is_failure(status)), "{seen:?}");
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_check_the_speaker_does_not_answer_keeps_the_session() {
    use super::super::session_check;
    session_check::tests::checks_every(Duration::from_secs(1));
    session_check::tests::retries_after(Duration::from_millis(200));
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    let gets = || speaker.log().iter().filter(|entry| *entry == "GET").count();
    let before = gets();
    // From now on the speaker's description gets no answer.
    speaker.change(|persona| persona.refuse_gets = usize::MAX);
    tokio::time::timeout(WAIT, async {
        while gets() == before {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the session never checked");
    let first = gets();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let retried = gets() - first;
    // The speaker answers again; the session goes on.
    speaker.change(|persona| persona.refuse_gets = 0);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    stop_supervisor(&stop, supervisor).await;

    // Retried every 200 ms: neither at once nor only at the 1 s interval.
    assert!((3..=12).contains(&retried), "{retried} retries in 1.5 s");
    let log = speaker.log();
    assert!(!log.contains(&"SUBSCRIBE uuid:sub-2".to_owned()), "{log:?}");
    let seen = drain(&mut statuses);
    assert!(!seen.iter().any(|status| is_failure(status)), "{seen:?}");
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_key_gesture_is_sent_before_a_lost_listener_address_ends_the_session() {
    use super::super::session_check;
    let speaker = RecordingSpeaker::start(25).await;
    // Short subscriptions: the first renewal comes after 1.6 s.
    speaker.change(|persona| persona.granted = 2);
    let configuration = speaker.configuration();
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(25);
    host.queue_audio(&output);
    host.queue_audio(&ScriptedAudio::new(50));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    // The listener's address is gone, and the next renewal is refused, while
    // the user holds a volume key for 2.5 s.
    let elsewhere = std::net::Ipv4Addr::new(127, 0, 0, 2).into();
    session_check::tests::routes_from(Some(elsewhere), Some(false));
    speaker.change(|persona| persona.refuse_renewals = 1);
    for volume in 26..=50 {
        output.volume_by_key(volume);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    first_failure_is(&mut statuses, "sonosUnavailable").await;
    session_check::tests::routes_from(None, None);
    stop_supervisor(&stop, supervisor).await;

    // The renewal was refused during the gesture, and the gesture's last
    // volume still reached the speaker before the session ended.
    let log = speaker.log();
    let refused = speaker.position("RENEW uuid:sub-1");
    let last = speaker.position("POST SetVolume 50");
    assert!(refused < last, "{log:?}");
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_read_after_a_sleep_goes_on_when_its_check_gets_no_answer() {
    use super::super::session_check;
    let speaker = RecordingSpeaker::start(25).await;
    let configuration = AppConfiguration {
        fallback_polling: true,
        ..speaker.configuration()
    };
    let (host, mut statuses) = TestHost::new(configuration.clone());
    host.queue_audio(&ScriptedAudio::new(25));
    let (stop, supervisor) = host.supervise(configuration);

    next_status(&mut statuses, |status| status == "synchronized").await;
    speaker.change(|persona| persona.refuse_gets = 1);
    session_check::tests::as_after_a_sleep();
    // The 5 s read checks first, gets no answer, and reads anyway.
    tokio::time::timeout(WAIT, async {
        while !after(&speaker, "SUBSCRIBE uuid:sub-1").contains(&"POST GetVolume".to_owned()) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the read never came");
    stop_supervisor(&stop, supervisor).await;

    let since = after(&speaker, "SUBSCRIBE uuid:sub-1");
    let checked = since.iter().position(|entry| entry == "GET");
    let read = since.iter().position(|entry| entry == "POST GetVolume");
    assert!(checked.is_some() && checked < read, "{since:?}");
    let seen = drain(&mut statuses);
    assert!(!seen.iter().any(|status| is_failure(status)), "{seen:?}");
}

// Fork (ADR 0908): a speaker at volume 0 is silent, so its mute is not
// exchanged there. Windows 11 mutes its output by itself when the level
// reaches 0, and a muted Sonos Ray jumps to 15 on one touch of volume up.

fn local(volume: u8, muted: bool) -> LocalAudioState {
    LocalAudioState {
        volume: NormalizedVolume::new(volume).unwrap(),
        muted: MuteState(muted),
    }
}

/// The settings measured on the target PC: the Balanced curve, both
/// directions, "Synchronize mute" on and "Mute speaker at zero volume" off.
fn measured_settings(speaker: &RecordingSpeaker) -> AppConfiguration {
    let defaults = AppConfiguration::default();
    AppConfiguration {
        mapping: defaults.mapping,
        maximum_sonos_volume: defaults.maximum_sonos_volume,
        synchronize_mute: true,
        mute_speaker_at_zero_volume: false,
        ..speaker.configuration()
    }
}

/// Waits until the session has sent a computer change and read the speaker back.
async fn settled(statuses: &mut Statuses) {
    next_status(statuses, |status| status == "waitingForSonosConfirmation").await;
    next_status(statuses, |status| status == "synchronized").await;
}

/// Waits until the session has taken the speaker's last event.
async fn taken(statuses: &mut Statuses) {
    next_status(statuses, |status| status == "synchronized").await;
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn windows_muting_itself_at_zero_leaves_the_speaker_unmuted() {
    let speaker = RecordingSpeaker::start(5).await;
    let configuration = measured_settings(&speaker);
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(20);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);
    next_status(&mut statuses, |status| status == "synchronized").await;

    // A volume key takes Windows to 0, and Windows mutes itself.
    output.user_sets(0, true);
    settled(&mut statuses).await;
    assert_eq!(speaker.state(), (0, false));
    assert_eq!(speaker.mute_writes(), ["POST SetMute 0"]);
    // The settle read leaves Windows' own mute alone, and Diagnostics shows
    // the speaker's.
    assert_eq!(output.state(), local(0, true));
    assert_eq!(output.writes(), 0);
    assert_eq!(host.app_state().snapshot.lock().unwrap().muted, Some(false));
    // So does the speaker's own event for the change.
    speaker.notify().await;
    taken(&mut statuses).await;
    stop_supervisor(&stop, supervisor).await;
    assert_eq!(output.state(), local(0, true));
    assert_eq!(output.writes(), 0);
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_start_and_a_settings_restart_at_zero_keep_windows_mute() {
    // (speaker muted, Windows muted), both at 0.
    for (speaker_muted, windows_muted) in [(false, true), (true, false)] {
        let speaker = RecordingSpeaker::start(0).await;
        speaker.change(|persona| persona.muted = speaker_muted);
        let (host, mut statuses) = TestHost::new(measured_settings(&speaker));
        let output = ScriptedAudio::at(0, windows_muted);
        host.queue_audio(&output);
        host.queue_audio(&output);

        host.app_state().start_runtime(host.clone());
        next_status(&mut statuses, |status| status == "synchronized").await;
        assert_eq!(output.state(), local(0, windows_muted));
        // A settings save starts a new generation, which reads the speaker again.
        host.app_state().start_runtime(host.clone());
        next_status(&mut statuses, |status| status == "synchronized").await;
        host.app_state().stop_runtime();

        assert_eq!(output.state(), local(0, windows_muted));
        assert_eq!(output.writes(), 0);
        assert_eq!(speaker.state(), (0, speaker_muted));
        assert!(speaker.mute_writes().is_empty(), "{:?}", speaker.log());
    }
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn a_start_above_speaker_zero_still_takes_the_speakers_mute() {
    let speaker = RecordingSpeaker::start(12).await;
    speaker.change(|persona| persona.muted = true);
    let configuration = measured_settings(&speaker);
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(40);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);
    next_status(&mut statuses, |status| status == "synchronized").await;
    stop_supervisor(&stop, supervisor).await;

    assert_eq!(output.state(), local(40, true));
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn one_way_start_at_windows_zero_sends_an_unmuted_zero() {
    let speaker = RecordingSpeaker::start(5).await;
    let configuration = AppConfiguration {
        two_way_synchronization: false,
        ..measured_settings(&speaker)
    };
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::at(0, true);
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);

    // The one-way start pushes the computer's state.
    next_status(&mut statuses, |status| status == "synchronized").await;
    assert_eq!(speaker.state(), (0, false));
    assert_eq!(speaker.mute_writes(), ["POST SetMute 0"]);
    // The speaker is not followed in one-way mode.
    speaker.tap_up().await;
    taken(&mut statuses).await;
    stop_supervisor(&stop, supervisor).await;

    assert_eq!(speaker.state(), (2, false));
    assert_eq!(output.state(), local(0, true));
    assert_eq!(output.writes(), 0);
}

#[cfg(not(feature = "ui-demo"))]
#[tokio::test]
async fn the_measured_ray_taps_at_zero_reach_windows() {
    let speaker = RecordingSpeaker::start(5).await;
    let configuration = measured_settings(&speaker);
    let (host, mut statuses) = TestHost::new(configuration.clone());
    let output = ScriptedAudio::new(20);
    output.echo_writes();
    host.queue_audio(&output);
    let (stop, supervisor) = host.supervise(configuration);
    next_status(&mut statuses, |status| status == "synchronized").await;

    // Windows to 0 with a key, then one touch of volume up on the Ray: its
    // usual step, not its jump to 15.
    output.user_sets(0, true);
    settled(&mut statuses).await;
    speaker.tap_up().await;
    taken(&mut statuses).await;
    assert_eq!(speaker.state(), (2, false));
    assert_eq!(output.state(), local(8, false));

    // Back to 0 with a key, after the session has seen its own write, so the
    // key arrives as a mute change; a touch of volume down keeps Windows muted.
    output.drained().await;
    output.user_sets(0, true);
    settled(&mut statuses).await;
    let writes = output.writes();
    speaker.tap_down().await;
    taken(&mut statuses).await;
    stop_supervisor(&stop, supervisor).await;

    assert_eq!(speaker.state(), (0, false));
    assert_eq!(output.state(), local(0, true));
    assert_eq!(output.writes(), writes);
}
