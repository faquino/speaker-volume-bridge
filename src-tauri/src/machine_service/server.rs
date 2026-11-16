//! Accepts tray clients on the service pipe. Each connection gets the full
//! state, then events, and may send requests that `dispatch` authorizes.
use super::{
    dispatch::{Caller, dispatch},
    host_impl::ServiceHost,
    ipc::{
        Access, ClientMessage, FORWARDED, MAX_CLIENT_FRAME, PROTOCOL, ServerMessage, access,
        read_frame, win32, write_frame,
    },
};
use std::{io, sync::Arc, time::Duration};
use tokio::{
    net::windows::named_pipe::NamedPipeServer,
    sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc},
    task::{JoinHandle, JoinSet},
};

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const REQUESTS_PER_CLIENT: usize = 8;
/// A tray reads everything the service sends as it arrives. One that has not
/// taken a message in this long has stopped, and its connection is closed; it
/// connects again and starts over from the current state.
const WRITE_TIMEOUT: Duration = if cfg!(test) {
    Duration::from_millis(500)
} else {
    Duration::from_secs(10)
};
pub const BUSY: &str = "The service is busy with this account's earlier requests. Try again.";
/// Well within the tray's `client::REQUEST_TIMEOUT` (30 s).
pub const READ_DEADLINE: Duration = Duration::from_secs(25);
pub const TOO_SLOW: &str = "The speaker took too long to answer. Try again.";
/// Far more trays than one computer has accounts; bounds what local clients
/// can make the service hold.
const MAX_CONNECTIONS: usize = 32;
const RETRY: Duration = Duration::from_secs(1);

/// The pipe, claimed before synchronization starts so a squatter is found at
/// once rather than after clients fail to connect.
pub struct Listener {
    name: String,
    security: win32::PipeSecurity,
    next: NamedPipeServer,
}

impl Listener {
    pub fn bind(name: String) -> io::Result<Self> {
        let mut security = win32::PipeSecurity::new()?;
        let next = security.create(&name, true)?;
        Ok(Self {
            name,
            security,
            next,
        })
    }

    /// Serves until `ServiceHost::begin_shutdown`, then waits briefly for the
    /// connections to send `Stopping` and close.
    pub async fn serve(mut self, host: ServiceHost, console: fn() -> u32) {
        let mut shutdown = host.shutdown_signal();
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let mut connections = JoinSet::new();
        while !*shutdown.borrow() {
            // Wait for a free slot before accepting, so extra clients queue
            // in the pipe instead of in this process.
            let slot = tokio::select! {
                slot = Arc::clone(&slots).acquire_owned() => match slot {
                    Ok(slot) => slot,
                    Err(_) => break,
                },
                _ = shutdown.changed() => break,
                Some(_) = connections.join_next(), if !connections.is_empty() => continue,
            };
            let connected = tokio::select! {
                connected = self.next.connect() => connected,
                _ = shutdown.changed() => break,
            };
            // Keep an instance listening before handing this one over; if
            // Windows refuses for now, retry rather than give up the name.
            let next = loop {
                match self.security.create(&self.name, false) {
                    Ok(next) => break Some(next),
                    Err(error) => {
                        tracing::warn!(%error, "unable to open another pipe instance; retrying");
                        tokio::select! {
                            () = tokio::time::sleep(RETRY) => {}
                            _ = shutdown.changed() => break None,
                        }
                    }
                }
            };
            let Some(next) = next else { break };
            let pipe = std::mem::replace(&mut self.next, next);
            if connected.is_ok() {
                connections.spawn(connection(pipe, host.clone(), console, slot));
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            while connections.join_next().await.is_some() {}
        })
        .await;
        connections.abort_all();
    }
}

/// Aborts the task when the connection that owns it ends or is dropped.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn connection(
    pipe: NamedPipeServer,
    host: ServiceHost,
    console: fn() -> u32,
    _slot: OwnedSemaphorePermit,
) {
    let Ok(session) = win32::client_session(&pipe) else {
        return;
    };
    let (mut reader, mut writer) = tokio::io::split(pipe);
    let Ok(Ok(Some(ClientMessage::Hello { protocol }))) =
        tokio::time::timeout(HELLO_TIMEOUT, read_frame(&mut reader, MAX_CLIENT_FRAME)).await
    else {
        return;
    };
    if protocol != PROTOCOL {
        let _ = write_frame(
            &mut writer,
            &ServerMessage::Incompatible { protocol: PROTOCOL },
        )
        .await;
        return;
    }
    // Subscribe before the snapshot, so no event falls between the two.
    let mut events = host.subscribe();
    let Some(welcome) = host.welcome() else {
        return;
    };
    if write_frame(&mut writer, &welcome).await.is_err() {
        return;
    }
    tracing::debug!(session, "tray client connected");

    let (responses, mut outgoing) = mpsc::channel::<ServerMessage>(REQUESTS_PER_CLIENT);
    let _requests = AbortOnDrop(tokio::spawn(requests(
        reader,
        host.clone(),
        session,
        console,
        responses,
    )));
    let mut shutdown = host.shutdown_signal();
    loop {
        // Events first: a configuration change is published before its
        // response is queued, so the client mirrors it before it sees the
        // response.
        let message = tokio::select! {
            biased;
            event = events.recv() => match event {
                Ok(event) => event,
                // Too far behind to replay: start the client over from now.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    events = events.resubscribe();
                    match host.welcome() {
                        Some(welcome) => Arc::new(welcome),
                        None => break,
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            response = outgoing.recv() => match response {
                Some(response) => Arc::new(response),
                None => break,
            },
            // A connection that subscribed after `Stopping` went out.
            _ = shutdown.wait_for(|stopping| *stopping) => Arc::new(ServerMessage::Stopping),
        };
        if matches!(message.as_ref(), ServerMessage::Notify { .. }) && session != console() {
            continue;
        }
        let stopping = matches!(message.as_ref(), ServerMessage::Stopping);
        match tokio::time::timeout(WRITE_TIMEOUT, write_frame(&mut writer, message.as_ref())).await
        {
            Ok(Ok(())) if !stopping => {}
            Ok(_) => break,
            Err(_) => {
                tracing::warn!(
                    session,
                    "a tray client stopped reading; closing its connection"
                );
                break;
            }
        }
    }
    tracing::debug!(session, "tray client disconnected");
}

/// Reads one client's requests and runs them, at most a few at a time. It
/// never stops reading: a request beyond that is answered at once. The
/// running requests end with this task.
async fn requests(
    mut reader: tokio::io::ReadHalf<NamedPipeServer>,
    host: ServiceHost,
    session: u32,
    console: fn() -> u32,
    responses: mpsc::Sender<ServerMessage>,
) {
    let limit = Arc::new(Semaphore::new(REQUESTS_PER_CLIENT));
    let mut running = JoinSet::new();
    let mut turned_away = false;
    while let Ok(Some(message)) =
        read_frame::<_, ClientMessage>(&mut reader, MAX_CLIENT_FRAME).await
    {
        while running.try_join_next().is_some() {}
        let ClientMessage::Request {
            id,
            op,
            args,
            base_revision,
        } = message
        else {
            break; // A second Hello is a protocol error.
        };
        let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
            // Only a known request name goes into the log, never client text.
            let op = FORWARDED
                .iter()
                .find(|known| **known == op)
                .copied()
                .unwrap_or("unknown");
            if turned_away {
                tracing::debug!(session, op, "turned away a request beyond the limit");
            } else {
                tracing::warn!(session, op, "a tray client has too many requests running");
                turned_away = true;
            }
            let busy = ServerMessage::Response {
                id,
                ok: None,
                error: Some(BUSY.into()),
                revision: None,
            };
            if responses.send(busy).await.is_err() {
                break;
            }
            continue;
        };
        let host = host.clone();
        let responses = responses.clone();
        running.spawn(async move {
            // The console can change while a connection stays open, so it is
            // checked per request.
            let caller = Caller {
                session,
                console: console(),
            };
            let response = answer(&host, caller, id, &op, args, base_revision).await;
            let _ = responses.send(response).await;
            drop(permit);
        });
    }
    // The client stopped sending; let what it already asked for finish.
    while running.join_next().await.is_some() {}
}

/// Runs one request. A read that has not finished by `READ_DEADLINE` is given
/// up, so every request is answered before the tray's own timeout. Reads only
/// look at the speaker, the outputs or the state, so giving one up changes
/// nothing; changes always run to the end.
async fn answer(
    host: &ServiceHost,
    caller: Caller,
    id: u64,
    op: &str,
    args: serde_json::Value,
    base_revision: Option<u64>,
) -> ServerMessage {
    let request = dispatch(host, caller, op, args, base_revision);
    let result = if access(op) == Some(Access::Read) {
        tokio::time::timeout(READ_DEADLINE, request)
            .await
            .unwrap_or_else(|_| {
                tracing::warn!(op, "a read took too long and was given up");
                Err(TOO_SLOW.into())
            })
    } else {
        request.await
    };
    let (ok, error, revision) = match result {
        Ok(answer) => (Some(answer.value), None, answer.revision),
        Err(error) => (None, Some(error), None),
    };
    ServerMessage::Response {
        id,
        ok,
        error,
        revision,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::ConfigStore,
        host::SyncHost,
        machine_service::{
            dispatch::{READ_ONLY, STALE},
            host_impl::tests::host_with_store,
        },
    };
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::net::windows::named_pipe::NamedPipeClient;

    static CONSOLE: AtomicU32 = AtomicU32::new(0);
    fn console() -> u32 {
        CONSOLE.load(Ordering::SeqCst)
    }

    fn own_session() -> u32 {
        let mut session = 0_u32;
        #[allow(unsafe_code)] // Test-only query of this process's own session.
        // SAFETY: `session` is a writable local.
        unsafe {
            windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                std::process::id(),
                &raw mut session,
            )
            .unwrap();
        }
        session
    }

    struct TestClient {
        reader: tokio::io::ReadHalf<NamedPipeClient>,
        writer: tokio::io::WriteHalf<NamedPipeClient>,
        /// Messages read while waiting for another one; a response and the
        /// events it caused arrive in no fixed order.
        unread: Vec<ServerMessage>,
    }

    impl TestClient {
        async fn connect(name: &str) -> Self {
            let pipe = win32::connect(name).await.unwrap();
            let (reader, writer) = tokio::io::split(pipe);
            Self {
                reader,
                writer,
                unread: Vec::new(),
            }
        }
        async fn send(&mut self, message: &ClientMessage) {
            write_frame(&mut self.writer, message).await.unwrap();
        }
        /// The next message that matches; others are kept for later calls.
        async fn next(&mut self, wanted: impl Fn(&ServerMessage) -> bool) -> ServerMessage {
            if let Some(index) = self.unread.iter().position(&wanted) {
                return self.unread.remove(index);
            }
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let message: ServerMessage =
                        read_frame(&mut self.reader, super::super::ipc::MAX_SERVER_FRAME)
                            .await
                            .unwrap()
                            .unwrap();
                    if wanted(&message) {
                        return message;
                    }
                    self.unread.push(message);
                }
            })
            .await
            .expect("message not received")
        }
        async fn request(&mut self, id: u64, revision: Option<u64>) -> ServerMessage {
            self.send(&ClientMessage::Request {
                id,
                op: "set_disable_loudness_during_night_schedule".into(),
                args: serde_json::json!({ "enabled": true }),
                base_revision: revision,
            })
            .await;
            self.next(
                |message| matches!(message, ServerMessage::Response { id: got, .. } if *got == id),
            )
            .await
        }
    }

    fn error_of(message: &ServerMessage) -> Option<&str> {
        match message {
            ServerMessage::Response { error, .. } => error.as_deref(),
            _ => None,
        }
    }

    fn name(test: &str) -> String {
        super::super::ipc::pipe_name(&format!("svb-test-{}-{test}", std::process::id()))
    }

    #[tokio::test]
    async fn only_one_process_can_serve_the_pipe() {
        let name = name("exclusive");
        let first = Listener::bind(name.clone()).unwrap();
        assert!(Listener::bind(name).is_err());
        drop(first);
    }

    #[tokio::test]
    async fn clients_share_state_and_only_the_console_writes() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let configuration = crate::machine_service::tests::service_configuration();
        store.save(&configuration).unwrap();
        let host = host_with_store(configuration, store);
        let name = name("shared");
        CONSOLE.store(own_session(), Ordering::SeqCst);
        let serving = tokio::spawn(
            Listener::bind(name.clone())
                .unwrap()
                .serve(host.clone(), console),
        );

        let mut console_client = TestClient::connect(&name).await;
        let mut other_client = TestClient::connect(&name).await;
        for client in [&mut console_client, &mut other_client] {
            client
                .send(&ClientMessage::Hello { protocol: PROTOCOL })
                .await;
        }
        let ServerMessage::Welcome { revision, .. } = console_client
            .next(|m| matches!(m, ServerMessage::Welcome { .. }))
            .await
        else {
            unreachable!()
        };
        other_client
            .next(|m| matches!(m, ServerMessage::Welcome { .. }))
            .await;

        // A stale revision is refused before anything changes.
        assert_eq!(
            error_of(&console_client.request(1, Some(revision - 1)).await),
            Some(STALE)
        );
        // The console session's change reaches both clients with a new
        // revision. Its own client mirrors it before the response arrives,
        // and the response names the revision its result reflects.
        let response = console_client.request(2, Some(revision)).await;
        assert_eq!(error_of(&response), None);
        assert!(matches!(
            response,
            ServerMessage::Response { revision: Some(new), .. } if new == revision + 1
        ));
        assert!(
            console_client
                .unread
                .iter()
                .any(|m| matches!(m, ServerMessage::Configuration { .. })),
            "the configuration must come before the response"
        );
        for client in [&mut console_client, &mut other_client] {
            let message = client
                .next(|m| matches!(m, ServerMessage::Configuration { .. }))
                .await;
            assert!(matches!(
                message,
                ServerMessage::Configuration { revision: new, ref configuration }
                    if new == revision + 1 && configuration.disable_loudness_during_night_schedule
            ));
        }
        // Once another session owns the console, this one may only read.
        CONSOLE.store(own_session() + 1000, Ordering::SeqCst);
        assert_eq!(
            error_of(&other_client.request(3, Some(revision + 1)).await),
            Some(READ_ONLY)
        );
        host.notify("Night Mode schedule started", "Speaker").await;

        host.begin_shutdown();
        for client in [&mut console_client, &mut other_client] {
            // The toast went to no one: neither client is at the console now.
            let message = client
                .next(|m| matches!(m, ServerMessage::Stopping | ServerMessage::Notify { .. }))
                .await;
            assert!(matches!(message, ServerMessage::Stopping));
        }
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn a_stop_requested_before_serving_still_stops_it() {
        let host = host_with_store(
            crate::machine_service::tests::service_configuration(),
            ConfigStore::new(std::env::temp_dir().join("unused-server-stop-test.json")),
        );
        let listener = Listener::bind(name("early-stop")).unwrap();
        host.begin_shutdown();
        tokio::time::timeout(
            Duration::from_secs(3),
            listener.serve(host.clone(), console),
        )
        .await
        .expect("the pipe server kept running");
    }

    #[tokio::test]
    async fn a_client_can_read_who_owns_the_pipe() {
        let name = name("owner");
        let _listener = Listener::bind(name.clone()).unwrap();
        let pipe = win32::connect(&name).await.unwrap();
        // The answer depends on whether the tests run elevated; the query
        // itself must work with the client's limited access.
        win32::server_owned_by_system(&pipe).unwrap();
        assert_eq!(win32::server_session(&pipe).unwrap(), own_session());
    }
    /// This test process's own session is the console, whatever other tests
    /// make of `CONSOLE` meanwhile.
    fn own_console() -> u32 {
        own_session()
    }

    async fn welcomed(name: &str) -> TestClient {
        let mut client = TestClient::connect(name).await;
        client
            .send(&ClientMessage::Hello { protocol: PROTOCOL })
            .await;
        client
            .next(|m| matches!(m, ServerMessage::Welcome { .. }))
            .await;
        client
    }

    #[tokio::test]
    async fn a_client_that_stops_reading_is_disconnected() {
        let host = host_with_store(
            crate::machine_service::tests::service_configuration(),
            ConfigStore::new(std::env::temp_dir().join("unused-server-reader-test.json")),
        );
        let name = name("stopped-reader");
        let serving = tokio::spawn(
            Listener::bind(name.clone())
                .unwrap()
                .serve(host.clone(), own_console),
        );
        let mut client = welcomed(&name).await;
        // The tray reads nothing more, and the service has plenty to send.
        let large = "x".repeat(32 << 10);
        for _ in 0..16 {
            host.emit("test-event", &large).unwrap();
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        // Reading again finds what was sent, then the end of the connection.
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Ok(Some(_)) = read_frame::<_, ServerMessage>(
                &mut client.reader,
                super::super::ipc::MAX_SERVER_FRAME,
            )
            .await
            {}
        })
        .await
        .expect("the connection stayed open");
        host.begin_shutdown();
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn requests_beyond_the_limit_are_turned_away_and_reading_goes_on() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let configuration = crate::machine_service::tests::service_configuration();
        store.save(&configuration).unwrap();
        let host = host_with_store(configuration, store);
        let name = name("limit");
        let serving = tokio::spawn(
            Listener::bind(name.clone())
                .unwrap()
                .serve(host.clone(), own_console),
        );
        let mut client = welcomed(&name).await;
        let revision = host.revision();
        // Every configuration change waits while another one is applied.
        let writes = host.writes().lock().await;
        let change = |id| ClientMessage::Request {
            id,
            op: "set_disable_loudness_during_night_schedule".into(),
            args: serde_json::json!({ "enabled": true }),
            base_revision: Some(revision),
        };
        for id in 1..=REQUESTS_PER_CLIENT as u64 {
            client.send(&change(id)).await;
        }
        // Each further request, of any kind, is answered at once.
        let over = REQUESTS_PER_CLIENT as u64 + 1;
        client.send(&change(over)).await;
        client
            .send(&ClientMessage::Request {
                id: over + 1,
                op: "list_audio_outputs".into(),
                args: serde_json::json!({}),
                base_revision: None,
            })
            .await;
        for id in [over, over + 1] {
            let answer = client
                .next(|m| matches!(m, ServerMessage::Response { id: got, .. } if *got == id))
                .await;
            assert_eq!(error_of(&answer), Some(BUSY), "{id}");
        }

        // Once the waiting changes run, one applies and the rest were made
        // against the revision it replaced.
        drop(writes);
        let mut errors = Vec::new();
        for id in 1..=REQUESTS_PER_CLIENT as u64 {
            let answer = client
                .next(|m| matches!(m, ServerMessage::Response { id: got, .. } if *got == id))
                .await;
            errors.push(error_of(&answer).map(str::to_owned));
        }
        assert_eq!(
            errors.iter().filter(|error| error.is_none()).count(),
            1,
            "{errors:?}"
        );
        assert!(
            errors.iter().flatten().all(|error| error == STALE),
            "{errors:?}"
        );
        host.begin_shutdown();
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_that_takes_too_long_is_given_up_before_the_tray_times_out() {
        let host = host_with_store(
            crate::machine_service::tests::service_configuration(),
            ConfigStore::new(std::env::temp_dir().join("unused-server-deadline-test.json")),
        );
        let held = host.hold_speaker_settings().await;
        let started = tokio::time::Instant::now();
        let request = answer(
            &host,
            Caller {
                session: 1,
                console: 1,
            },
            7,
            "get_speaker_settings",
            serde_json::json!({}),
            None,
        );
        // The tray gives up after 30 s.
        let response = tokio::time::timeout(Duration::from_secs(30), request)
            .await
            .expect("the read was still running when the tray gave up");
        assert!(matches!(response, ServerMessage::Response { id: 7, .. }));
        assert_eq!(error_of(&response), Some(TOO_SLOW));
        let waited = started.elapsed();
        assert!(waited >= READ_DEADLINE, "{waited:?}");
        assert!(waited < Duration::from_secs(30), "{waited:?}");
        drop(held);
    }

    #[tokio::test]
    async fn another_protocol_version_is_turned_away() {
        let host = host_with_store(
            crate::machine_service::tests::service_configuration(),
            ConfigStore::new(std::env::temp_dir().join("unused-server-test.json")),
        );
        let name = name("version");
        let serving = tokio::spawn(
            Listener::bind(name.clone())
                .unwrap()
                .serve(host.clone(), console),
        );
        let mut client = TestClient::connect(&name).await;
        client
            .send(&ClientMessage::Hello {
                protocol: PROTOCOL + 1,
            })
            .await;
        assert!(matches!(
            client.next(|_| true).await,
            ServerMessage::Incompatible { protocol: PROTOCOL }
        ));
        host.begin_shutdown();
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }
}
