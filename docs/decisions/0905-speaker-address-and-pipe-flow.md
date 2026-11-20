# ADR 0905: Save a rediscovered speaker address, and keep settings and the pipe moving

**Status:** Accepted (fork decision, 2026-11-16)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

On the target PC the router gave the speaker a new address. From then on:

- **Every speaker read took about 5 s.** `resolve_network_device` in `src-tauri/src/runtime.rs`
  first waits up to 3 s for the stored `lastKnownSonosAddress`, then runs 2 s of discovery. Nothing
  ever stored the address discovery found. In the desktop app only a settings save stores it, as a
  side effect of the form. In the service, the second account cannot save at all.
- **The second account's settings window never filled in.** With fallback polling on, the default,
  the runtime sends `speaker-settings-changed` after every health read, every 5 s.
  `schedulePushRefresh` in `ui/src/main.ts` counted each notice as an edit, and a refresh that a
  notice overlapped was thrown away. Once a refresh took longer than 5 s, none was ever applied:
  empty output and speaker lists, speaker settings "Temporarily unavailable", disabled controls.
  Upstream has the same code; it shows only when reads are this slow.
- **The service queued speaker readings.** The speaker-settings cache in
  `machine_service/host_impl.rs` checked the change counter after it took its lock. With a notice
  during each reading, every waiting request found the reading stale and made its own, one after
  another.
- **The pipe stopped moving.** The service read a tray's next request only once one of its 8
  request slots was free. The tray wrote requests inside the loop that also read from the service.
  With slow requests holding every slot, the service stopped reading the tray. The tray's next write
  then waited, so the tray stopped reading the service. The service's writes to that tray then
  waited too, so no answer got out and no slot was freed. The tray kept showing "Connected" while
  its volumes stood still, until the service was restarted. A settings window request could also
  wait forever: the 30 s request timeout did not cover handing the request to the connection.

## Decision

**Speaker address** (`src-tauri/src/runtime/address.rs`):
- `resolve_located` returns the address the speaker answered at, and `resolve_device` keeps its
  signature for every other caller.
- When a session finds the selected speaker at another address than the one it started with, it
  saves that address in the background. The save takes the speaker gate like every other
  configuration write, checks again that the same speaker is still selected, and changes only the
  address. Synchronization does not restart.
- The saved address goes into the live configuration and the snapshot. Speaker reads that start
  afterwards use it at once, and so does the next connection of the same generation.
- The host is then told `configuration-changed`. The desktop window redraws from it. The service
  sends clients a configuration message with a new revision, without also relaying the event.
- **The address belongs to the runtime.** A settings save keeps the address the runtime learned
  while the same speaker stays selected (`address::keep_learned`, called from
  `save_configuration_on`). A form's copy can come from a search made before the speaker moved, and
  a save can pass its revision check just before the runtime stores a new address. A newly chosen
  speaker brings the address the form found it at. The tray compares the address the same way
  before it forwards a save (`machine_settings_differ`), so an old copy in a window is no change.
  An account away from the screen can then still change its own sign-in setting.
- **Addresses that are never stored**, outside the demo and tests, by the runtime or by a save:
  - an address of one of this computer's network interfaces, or loopback. Any account here can
    answer discovery from one, and a stored address is tried first on every later connection;
  - a link-local address. It is not the speaker's network address, and an IPv6 one cannot be
    matched without its zone.

  A save that brings such an address stores none, and the runtime finds the speaker by discovery.
- The address is not logged.

**Settings window** (`ui/src/main.ts`, `ui/src/refresh-state.ts`):
- A speaker change notice is not an edit. It no longer discards a refresh in progress.
- Every speaker reading, whether from a full refresh or after a notice, is numbered when it starts.
  It is applied unless a later reading was already applied, or the user edited or wrote since it
  started (`canApplySpeakerReading`).
- Readings after notices run one at a time. Notices during one ask for one more reading after it.
- A full refresh never draws a configuration older than the newest one the window has received
  (`newerConfiguration`). Its snapshot is read when it starts. A newer one that arrived meanwhile,
  from another account or from the service's own write, stays, so the next save carries the newest
  revision.
- **Revisions keep rising across service restarts.** Each service process starts counting at its
  start time in milliseconds, and each change adds one. A window that holds a revision from before
  a restart therefore never takes the restarted service's configuration for an older one. Before,
  every process started at 1.

**Service cache** (`ServiceHost::speaker_settings`): a request is answered by any reading that
started after the request arrived. A notice during that reading no longer makes later requests
read again. There is at most one reading per notice, and no request waits longer than the
reading in progress plus the next one. A request that may have changed the speaker marks the
reading stale when it ends, also when it is aborted part way because its client disconnected.

**Pipe flow:**
- **Tray** (`machine_service/client.rs`): reading from the service and writing requests run side
  by side, so a write that waits never stops the reading. The 30 s request timeout covers the
  whole request, including handing it over. The service answers every request within that time,
  so a request without an answer ends the connection, and the tray connects again and starts over
  from the service's state. The first such timeout is logged at warning level. The next answer that
  actually comes from the service is logged at info level. The failures the tray reports itself when
  the connection ends do not count as answers.
- **Service** (`machine_service/server.rs`):
  - It reads a tray's requests at all times. A request beyond the 8 that may run at once gets an
    immediate "busy" answer.
  - A read still running after 25 s (`READ_DEADLINE`) is given up and answered as too slow. Reads
    only look at the speaker, the outputs or the state, so giving one up changes nothing. Act and
    Configure requests always run to the end.
  - If a tray has not read a message for 10 s, the service closes its connection.
  - Each of these is logged: busy and the closed connection once per connection, a given-up read
    each time. Only a known request name goes into the log, never text a client sent.

## Consequences

**Behavior:**
- After an address change, the first connection still waits for the old address and discovery,
  about 5 s, once. Every later connection and read goes straight to the new address, also after
  a restart of the service or the computer.
- A save made while the runtime stores a new address keeps the new address. A save is refused as
  changed from another account only when it was already waiting as the revision moved. The window
  then reloads on the next refresh.
- A settings window can show a speaker reading taken just before a change for one reading's time,
  until the reading that the change notice asked for arrives.
- A tray whose request gets no answer for 30 s loses its pending requests ("Synchronization
  service unavailable") and reconnects within about 2 s.
- A request beyond the limit, or a read given up after 25 s, shows in the window as unavailable
  speaker settings until the next reading.
- Choosing the same speaker again does not store the address the form found it at. If the stored
  one is stale, the next connection finds the new one and saves it.

**Accepted risk:** any device on the local network that answers discovery with the selected
speaker's identity, while the speaker itself misses the stored address, is saved and tried first
from then on. Before, such an answer lasted for one connection. Addresses of this computer's own
interfaces are excluded. A virtual machine or WSL guest that another account runs has an address of
its own, behind this computer, and counts like any other device on the network.

**Limitation:** if this computer has the speaker's address on one of its own interfaces, the
address is never stored, and every connection pays the 5 s again.

**Not changed:**
- The runtime still sends a change notice after every health read, as upstream does.
- Each reading still goes to the speaker once per notice while any window asks for it.

**Tests:**
- Speaker address:
  - `runtime::lifecycle::tests::a_speaker_found_at_a_new_address_is_saved_without_a_restart`: the
    address is saved in the store, the live configuration and the snapshot. The generation is the
    same. The next session of the generation connects with discovery finding nothing.
  - `runtime::lifecycle::tests::a_speaker_answering_from_this_computer_is_used_but_not_saved`, with
    the address check of release builds turned on.
  - `runtime::address::tests`: `keep_learned`; a save never stores an address of this computer or a
    link-local one; the recognition of this computer's addresses.
  - `machine_service::dispatch::tests::a_save_keeps_the_address_the_service_learned`.
  - `machine_service::client::tests::an_address_found_before_the_speaker_moved_is_not_a_change`.
  - `machine_service::host_impl::tests::a_restarted_service_continues_above_the_earlier_revisions`.
- Service cache: `machine_service::host_impl::tests::change_notices_faster_than_a_reading_do_not_queue_readings`,
  `machine_service::dispatch::tests::an_aborted_speaker_change_still_marks_the_reading_stale`, and
  `a_service_configuration_write_reaches_clients_with_a_revision`, which checks that clients get one
  configuration message and no relayed event.
- Pipe, `machine_service::client::tests`:
  - `a_request_waiting_for_room_in_the_pipe_does_not_stop_the_mirror`;
  - `a_request_without_an_answer_starts_the_connection_over`, which also checks that the failures
    of the ended connection do not count as answers.
- Pipe, `machine_service::server::tests`:
  - `a_client_that_stops_reading_is_disconnected`;
  - `requests_beyond_the_limit_are_turned_away_and_reading_goes_on`;
  - `a_read_that_takes_too_long_is_given_up_before_the_tray_times_out`.
- Settings window: `ui/src/refresh-state.test.mjs`, and `ui/tests/settings-refresh.spec.ts`, in which
  each device read of the browser preview takes 800 ms and a notice comes every 300 ms:
  - the window fills in;
  - a speaker change that only notices bring in shows up;
  - with revisions on, a full refresh that started before a change from elsewhere does not undo it.
    The next save goes through.
- Each of these, except the pure unit tests, was run against the code without its fix, and failed.
- `fork-windows-service.yml` now runs the browser suite, as upstream's disabled `ui-tests.yml` did.

**Upstream-file hooks:**
- `src-tauri/src/runtime.rs`:
  - `pub(crate) mod address;`;
  - in `run_session`, `address::with_saved` before resolving and `address::remember` after it;
  - `resolve_located`, which holds the body `resolve_device` had;
  - `resolve_network_device` returns the `DiscoveredDevice` and calls `address::discover`. In
    tests, `address::discover` lists the speakers a test gives it.
- `src-tauri/src/commands.rs`: `address::keep_learned` in `save_configuration_on`, next to the
  Night Mode fields it already keeps.
- `src-tauri/Cargo.toml` and `Cargo.lock`: `if-addrs`, the version the `sonos` crate already
  uses, for the list of this computer's addresses.
- `ui/src/main.ts`: `schedulePushRefresh` without `editRevision++`; `refreshSpeakerSettings` one at
  a time with `canApplySpeakerReading`; `refreshAllSettings` numbers its speaker reading and draws
  `newerConfiguration(next, snapshot)`.
- `ui/src/refresh-state.ts` and `refresh-state.test.mjs`: `canApplySpeakerReading`,
  `newerConfiguration` and their tests.
- `ui/src/demo-backend.ts` and `ui/src/preview.ts`: the `readDelay` and `revisions` options of the
  browser preview, and `preview_change_elsewhere`.
