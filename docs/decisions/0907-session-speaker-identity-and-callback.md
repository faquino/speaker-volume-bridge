# ADR 0907: Check the speaker and the event callback address while a session runs

**Status:** Accepted (fork decision, 2026-11-23)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

A session finds the selected speaker once, by its UDN (`resolve_network_device` in
`src-tauri/src/runtime.rs`). From then on every request goes to the address the speaker answered
at, and the event listener stays bound to the address this computer used to reach it. ADR 0904
left two gaps open:

- **Speaker identity.** The router on the target PC has already given the speaker a new address
  once, and the house has several speakers. If another speaker takes the old address, the session
  would talk to that one: in two-way mode its volume would be applied to this computer, key presses
  would change its volume, and after a renewal it refuses, the session would subscribe to it.
  A failing read ends the session first only while nothing answers at the address. The computer
  sleeps in modern standby, where the service's timers run about once a minute, and a router
  restart at night gives every device a new lease at once.
- **Callback address.** If this computer's address changes, the speaker's events go to an address
  it no longer has. Renewals do not carry the callback address (UPnP forbids it), so they keep
  succeeding. The status stays "synchronized" while only the 5 s health read keeps
  synchronization going, or nothing does when fallback polling is off.

The logs also did not say why a runtime generation started.

## Decision

`src-tauri/src/runtime/session_check.rs` adds two checks to every session.

**Speaker identity.** `SpeakerIdentity` holds the description address the speaker answered at and
its UDN. The session's speaker port asks it before and after its requests:
- Before every read or write, when a check is due: one minute since the last check on either the
  monotonic or the wall clock, or a wall clock that went back. A computer that was away therefore
  checks before the first read or write after it wakes. A renewal that is due may go first; another
  speaker refuses it, and the refusal is followed by a check (see below). Renewals and UNSUBSCRIBE
  do not go through the port.
- After every read whose volume or mute differs from the previous read, before the coordinator
  uses it. Another speaker's volume is then not applied whenever the check gets an answer, even
  within the minute. A changed read right after a successful check is not checked again.

A check fetches the device description at the address:
- The selected UDN means the same speaker.
- Another UDN, or an answer that is not a speaker description, means the address now belongs to
  something else. The request fails with a dedicated port error, which ends the session as "Sonos
  speaker unavailable".
- No answer (a timeout or a connection that failed) proves nothing about identity. The request goes
  on, and the check is retried after 5 s. Reads and writes already end the session when the speaker
  stops answering.

**Callback address.** `CallbackRoute` holds the address the listener is bound to. When the route
toward the speaker now leaves from a different address, and the listener's address is no longer an
address of a connected interface of this computer, the session ends. A different route alone is no
reason: with two network connections Windows can prefer the other one, while the listener's
address still receives the speaker's events. The route is checked only when nothing local is in
progress (no debounced write and no settling gesture), so a key press is always sent first.

**When the checks run.**
- Through the speaker port, on every read and write, as above.
- At each 5 s health read (route only; the read itself goes through the port).
- From an idle timer at the next due check, so a session with polling off and no activity still
  checks once a minute.
- Before a new subscription in the same session. A refused renewal is now followed by a check and
  a new SUBSCRIBE as soon as no key gesture is in progress, instead of after 5 s. A check that gets
  no answer waits 5 s, as a failed SUBSCRIBE does.

**After a session ends.** The supervisor connects again as for any failure: the speaker is found by
its UDN at the saved address or by discovery, the address it answers at is saved (ADR 0905), and a
new listener binds to the current route address. A session that ran for at least 30 s retries after
1 s (ADR 0904).

**Logs.**
- `RuntimeManager::restart` logs "runtime generation started" with the generation number.
- The service logs a settings save or reset from a tray. Its start and the session gate already log
  theirs.
- A check that finds another device logs a warning; a lost callback address logs an info line. Neither
  includes an address or an identifier.

## Consequences

**Cost.** One description request (about 10 ms on the local network) a minute while a session is
quiet, plus one for each read that shows a change: a change made in the Sonos app, and the
settling read after each key gesture. The route check is a local lookup.

**What remains possible.**
- While the computer is awake, a key gesture made after another device takes the address, and
  before the next check or the next read that shows a change, sends its writes to that device. With
  fallback polling on, reads come every 5 s (every second while unsubscribed), so the window is that
  long; with polling off, or a device at exactly the selected speaker's volume and mute, it can last
  up to the minute. The settling read after the gesture shows the change and ends the session.
- A changed read whose check gets no answer (a timeout or a failed connection, although the volume
  read just worked) is used, and the check is retried after 5 s.
- A listener address that is still assigned to a connected interface, but on another network than
  the speaker, is not detected. Fallback polling keeps synchronization going.
- A speaker that leaves its address while fallback polling is off and nothing is subscribed: the
  session keeps retrying the subscription, as before this change.

**Desktop app.** The same checks run there; nothing in them is specific to the service.

**Tests.** `runtime::lifecycle::tests` drive the production supervisor against the loopback speaker,
which can now answer as another speaker, refuse renewals, grant short subscriptions and leave a
description request unanswered. Each test fails without its part of the change:
- after a sleep, the first read asks who answers, and nothing is read from another speaker;
- another speaker's volume is never applied, with no check due;
- a key press after a sleep never reaches another speaker;
- a quiet session with polling off still checks;
- a renewal refused by another speaker is not followed by a new subscription to it;
- a renewal refused by the same speaker is followed by a check and a new subscription at once;
- a listener address this computer lost brings a new session and subscription, which then keeps
  running;
- another preferred route alone keeps the session;
- a check with no answer keeps the session, both from the idle timer and before a read, and is
  retried after the retry delay, neither at once nor only at the interval;
- a key gesture in progress when a renewal is refused and the listener's address is gone still
  reaches the speaker before the session ends.
`runtime::session_check::tests` covers when a check is due on either clock. Thirteen mutated
versions of the checks were each caught by these tests.

**Upstream-file hooks:**
- `src-tauri/src/runtime.rs`: `mod session_check;`; the generation line in `RuntimeManager::restart`;
  in `run_session`, the `SpeakerIdentity` built after the synchronizer and handed to
  `DeviceSonosPort`, the `CallbackRoute` built after the listener, `route.ensure` at the top of the
  health branch, the idle branch on `identity.next_at()`, the guard that keeps the renewal branch
  from starting a new subscription during a key gesture, `renew_at = Instant::now()` after a refused
  renewal, and `session_check::may_subscribe` before a new SUBSCRIBE; `DeviceSonosPort` calls
  `before_request` and `after_read`; `From<IntegrationError> for RuntimeError` maps the port's
  `OTHER_SPEAKER` error to `SonosUnavailable`.
