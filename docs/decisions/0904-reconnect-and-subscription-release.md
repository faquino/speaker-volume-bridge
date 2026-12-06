# ADR 0904: Release each session's subscription, and retry promptly after a start

**Status:** Accepted (fork decision, 2026-11-09)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

The Windows service logs from the target PC showed five problems in the runtime and its workers,
which the service shares with the desktop app:

- **Slow start.** At every computer start the network was not ready for the first 25 to 40 s.
  Five attempts failed, with waits of 1, 2, 4, 8 and 16 s between them, so synchronization always
  began 41 s after the service started. Most of that was the doubling delay overshooting the moment
  the network came up.
- **No reset.** A USB unplug ended a session when a local write failed. The next attempt then waited
  the full 30 s, because an earlier outage had raised the delay and a working session never reset
  it (`run_supervisor` in `src-tauri/src/runtime.rs`).
- **No UNSUBSCRIBE.** The supervisor stops a generation by dropping its session at the next await
  ([ADR 0007](0007-supervised-runtime-generation.md)). The session's own UNSUBSCRIBE branch was
  therefore unreachable. Every stop, settings save, session-gate pause and session error left its
  subscription on the speaker until it expired, 300 s later.
- **Slow stop.** The Night Mode worker checked for a stop only between passes. A stop waited for
  the speaker call in flight: a 3 s request, then a 2 s discovery. The service waits for both
  workers before it exits.
- **Log growth.** The daily logs were never pruned, and the service logged every retry's status
  again during an outage.

A resume signal cannot help on this PC. It sleeps in modern standby, where Windows sends services
no suspend or resume power events: the service never logged "computer resumed" across six sleeps.
The sessions survived those sleeps anyway.

## Decision

**Release.** A session records the speaker subscription it holds in a `SessionTrace` that the
supervisor owns (`src-tauri/src/runtime/lifecycle.rs`):
- Every SUBSCRIBE goes through `SessionTrace::subscribe`, which keeps the request in the trace
  until its reply is read. The speaker creates the subscription before it replies, so a session
  cancelled while it waits leaves the request in the trace instead of losing it.
- At the top of every event-loop pass the trace follows renewals and lost subscriptions.

When the session ends, by cancellation or by an error, the supervisor sends UNSUBSCRIBE for it,
first reading the reply of a SUBSCRIBE still in flight. It waits at most 1 s in all, then starts
the next attempt or ends the generation.

Cancellation stays a drop. A stopped generation never reaches local audio again, and its release
only uses the network.

**Delays.** `Backoff` in the same file decides the wait before each attempt of a generation:
- For the first 60 s of a generation, every retry comes after 2 s.
- After that the delay doubles from 1 s to 30 s, as before.
- A session whose event loop ran for at least 30 s starts the doubling over at 1 s. A session that
  ends sooner keeps doubling, so one that fails right after connecting cannot retry faster than the
  capped delay.

There are no early-wake hints, from resume, the network or device arrival, for now.

**Night Mode stop.** `AppState::stop_runtime` wakes a `Notify`. A watcher (`host::abort_on_stop`)
then aborts the Night Mode worker at its current await. This is safe for three reasons:
- the worker saves the Loudness restore claim before it writes;
- it holds no lock across an await;
- the next start reconciles Night Mode.

`pause_runtime` (the session gate) does not stop the worker.

**Logs.**
- Only the newest 14 daily files are kept, in both the app and the service. tracing-appender
  deletes older files with the log prefix at start and at each rotation.
- The service logs the start of each attempt (`connecting`) at debug, like the wait for speaker
  confirmation. An outage then logs its status once instead of once per retry.

**Demo speaker.** The `ui-demo` speaker issues one SID per subscription, and ignores an
UNSUBSCRIBE or renewal for an older one. A stopped generation's late release therefore cannot end
its replacement's subscription.

## Consequences

**Timing.**
- After a computer start, synchronization should begin within about 4 s of the network being
  ready: a 2 s wait plus an attempt of up to 2 s. Before, it could be up to 16 s later.
- A speaker that is really off at the start is retried up to 30 times in the first minute, with a
  warning each time.
- After a long session, a failure is retried after 1 s, then 2, 4, 8, 16 and 30 s.
- This amends the reconnect consequence of ADR 0007: reconnects stay bounded, with the fast first
  minute and the reset added.

**Stopping the service.** The pipe server gets up to 2 s. Then two waits run in parallel:
- the runtime's release, up to 1 s plus the audio worker's join (up to 0.25 s on Windows);
- the Night Mode abort.

Both fit in the 4 s the service waits for its workers.

**Desktop app.** The same rules apply. A session-gate pause or a settings save now releases the
subscription. Quitting from the tray still exits before the release completes, and the speaker
drops that subscription when it expires.

**Not addressed here**, and left for later:
- **Speaker address.** A re-discovered speaker address is not kept between sessions or saved, so
  after the speaker's address changes, each reconnect first tries the old one. On the target PC
  that added about 5 s to every connection. Addressed by
  [ADR 0905](0905-speaker-address-and-pipe-flow.md).
- **Fixed output identity.** A Fixed output is matched by its endpoint ID only. When Windows gives
  the device a new ID, the service retries until a tray saves the new one.
- **Speaker identity.** The speaker's identity is not rechecked before a new SUBSCRIBE after a lost
  subscription. With fallback polling on, the default, a failing read ends the session first.
  Addressed by [ADR 0907](0907-session-speaker-identity-and-callback.md), which also checks it
  during the session.
- **PC address.** If the PC's own address changes, the event callback goes stale. Fallback polling
  keeps synchronization going in the meantime. Addressed by
  [ADR 0907](0907-session-speaker-identity-and-callback.md).
- **Fixed output.** A Fixed output has no device-arrival notification, so a replug is noticed at the
  next attempt.

**Tests.**
- `runtime::lifecycle::tests` drive the production supervisor against a loopback speaker that
  records every request. Each test fails without its fix:
  - the fast first minute and the doubling after it;
  - a stable session resets the delay;
  - every session releases its subscription before the next attempt, on stop and on restart;
  - a stop while a SUBSCRIBE waits for its reply still releases that subscription;
  - a generation stopped during setup never writes local audio.
- `host::tests` stops the Night Mode worker while a speaker call hangs.
- `logging::tests` prunes old logs.
- `demo::tests` keeps the newer subscription after a stale UNSUBSCRIBE.
- The service test of its status lines is in `machine_service::host_impl`.

**Upstream-file hooks:**
- `src-tauri/src/runtime.rs`: `mod lifecycle;`; the `trace` and `backoff` lines in
  `run_supervisor`; in `run_session`, the `trace` parameter, `trace.subscribe` in place of both
  `gena.subscribe` calls, and `trace.in_loop`; and `lifecycle::attach_audio` in place of
  `create_audio`, whose override only test hosts provide.
- `src-tauri/src/state.rs`: the `stopping` notifier.
- `src-tauri/src/night_schedule.rs`: the `abort_on_stop` call.
- `src-tauri/src/logging.rs`: `max_log_files`.
- `src-tauri/src/demo.rs`: per-subscription SIDs.
- `SyncHost::local_audio_override` (fork-owned `host.rs`) exists only in test builds.
