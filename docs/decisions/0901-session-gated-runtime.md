# ADR 0901: Run the Windows runtime only in the active console session

**Status:** Accepted (fork decision, 2026-11-02)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

A PC shared through Windows fast user switching keeps every signed-in session
alive. Each session starts its own tray instance: the single-instance lock is per
session, configuration is per user, and every instance uses the same Core Audio
event-context GUID. The instances therefore treat each other's endpoint writes as
their own echoes, and the coordinator's expected local state goes stale. In
two-way mode with different mapping curves or caps, the speaker volume pumps to 0
or to the cap within one or two seconds. Each session's Night Mode schedule also
fights the others.

The long-term fix is a machine-wide Windows service. This decision is the
stopgap until then, and the fallback afterwards.

## Decision

On Windows, a session gate (`src-tauri/src/session_gate.rs`) lets the in-process
runtime run only while `ProcessIdToSessionId(GetCurrentProcessId())` equals
`WTSGetActiveConsoleSessionId()`. A console value of `0xFFFFFFFF` (no session
attached) also pauses. The gate polls every 2 seconds. A failed query keeps the
current state.

- The gate is installed before the first `start_runtime`. The first observation
  is applied synchronously, so an instance launched in a background session never
  starts a runtime.
- Only state edges act. Leaving the console stops the current runtime generation
  without ending the app (`AppState::pause_runtime`). The snapshot generation is
  reset to 0 so that late writes from the stopped generation are rejected
  (ADR 0007). The snapshot status becomes `SessionPaused`, shown as "Paused:
  another user session is active", and cached volumes are cleared.
- `start_runtime` refuses to start while paused, so a configuration save in a
  paused session (for example over Remote Desktop) cannot restart
  synchronization. A repeated background observation re-asserts the paused
  snapshot if a save overwrote it.
- The Night Mode worker keeps running. It skips each tick while paused, after
  taking the speaker write gate, so a tick that was already in progress finishes
  before the pause takes effect. The terminal `schedule_stopped` flag is not
  reused, because clearing it and starting a second worker could race with a
  worker that is still in progress.
- Returning to the console starts a fresh runtime generation and requests an
  immediate Night Mode reconciliation, because another session may have changed
  the speaker meanwhile.
- The gate exits when the app quits (`schedule_stopped`). Other platforms are
  unchanged: the gate is never managed there, so nothing pauses.

## Consequences

- Only one session drives the speaker at a time, and the volume pumping between
  sessions stops.
- Each session still applies its own configuration while it owns the console;
  configurations are not shared.
- Manual speaker commands from a paused session's Settings window (Night sound,
  Loudness, test volume) are not gated. These require deliberate interaction in a
  session that is not on the console.
- Remote Desktop sessions are never the console session, so they stay paused.
- Hooks in upstream-owned files are kept small, for easy merging: one status
  variant with its match arms, the `start_runtime` guard, `pause_runtime`, the
  Night Mode tick check, and two lines in `lib.rs`.
