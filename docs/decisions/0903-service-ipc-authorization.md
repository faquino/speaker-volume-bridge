# ADR 0903: Authorize tray requests to the machine service

**Status:** Accepted (fork decision, 2026-11-05)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

With the `machine-service` feature, one process synchronizes the speaker for every account on the
computer. It runs as a Windows service under LocalService, or as `--console` for tests. Each
account's tray is a client of it over a local named pipe. The runbook is
`docs/fork/windows-machine-service.md`.

Several accounts can be signed in at once through fast user switching. Only one of them uses the
screen. Every tray can reach the pipe. Without rules, a tray in a background session could:
- act on the speaker while another account is listening;
- change the machine configuration that every account shares;
- overwrite newer settings from a settings window that was opened earlier.

Any process could also create a pipe with the same name while the service does not hold it. The
trays would then send it their requests and show whatever it reports.

## Decision

### The pipe

The code is in `src-tauri/src/machine_service/ipc.rs` and `src-tauri/src/machine_service/server.rs`.

- **Name:** `\\.\pipe\<identifier>.sync.v1`, with `-dev` appended in debug builds
  (`ipc::pipe_name`). Debug builds therefore never talk to a release service.
- **Mode:** byte mode. Each message is one frame: a 4-byte little-endian length, then the JSON
  message.
- **Frame limits:** 1 MiB for service messages (`MAX_SERVER_FRAME`) and 64 KiB for client messages
  (`MAX_CLIENT_FRAME`). The low client limit keeps a client from making the service hold much
  memory per connection. A larger frame is an error and ends the connection. The reader allocates
  for the bytes that arrive, not for the length the header claims.
- **First instance:** `Listener::bind` creates the first instance with `first_pipe_instance`, so it
  fails if anyone already holds the name. The machine-wide process claims the pipe before it starts
  synchronizing, and exits with code 1 when it cannot (`src-tauri/src/machine_service/mod.rs`).
- **No remote clients:** every instance is created with `reject_remote_clients`.
- **Further instances:** the server creates the next instance before it hands a connected one
  over. If Windows refuses, it retries every second instead of giving up the name.
- **Connection limit:** at most 32 connections (`MAX_CONNECTIONS`). The server waits for a free
  slot before it accepts, so further clients wait in the pipe, not in the service. A client retries
  a busy pipe every 50 ms for about 2 s.
- **In-flight limit:** each connection runs at most 8 requests at a time (`REQUESTS_PER_CLIENT`).
  Requests that are still running end with the connection. Amended by
  [ADR 0905](0905-speaker-address-and-pipe-flow.md): a further request is answered at once as
  busy, instead of waiting, so the service never stops reading a connection.
- **Greeting:** a client must send `Hello` within 5 s, or the connection ends.

### Access control on the pipe

The security descriptor is the SDDL string `PIPE_SDDL` in `ipc.rs`. Its DACL is protected, so it
inherits nothing. The entries, in order:

| Entry | Who | Access |
|---|---|---|
| `(D;;GA;;;NU)` | Network logons | Everything denied |
| `(D;;GA;;;AN)` | Anonymous logon | Everything denied |
| `(A;;GA;;;SY)` | LocalSystem | Full access |
| `(A;;GA;;;BA)` | Administrators | Full access |
| `(A;;GA;;;OW)` | Owner rights: the pipe's owner, the service account, which creates the further instances | Full access |
| `(A;;0x12019b;;;IU)` | Interactive users | Read and write data, attributes and extended attributes; read the security descriptor; synchronize |

`0x12019b` is generic file read and write without `FILE_APPEND_DATA` (`0x4`). On a pipe that bit is
`FILE_CREATE_PIPE_INSTANCE`. Interactive users can therefore connect, but cannot add server
instances to the service's pipe.

The client opens the pipe with only the rights it needs (`win32::connect`): read data, write data,
read attributes, `READ_CONTROL` and `SYNCHRONIZE`. It does not use tokio's default open, which asks
for `GENERIC_WRITE` and so for the withheld bit. `READ_CONTROL` lets it read the pipe's owner. The
open sets the security quality of service to identification, so the service can identify the
client but not impersonate it.

### Access levels

The service reads the client's Windows session once per connection
(`GetNamedPipeClientSessionId`). It reads the active console session for every request
(`WTSGetActiveConsoleSessionId`), because the console can change while a connection stays open.
`dispatch::dispatch` in `src-tauri/src/machine_service/dispatch.rs` then applies the level that
`ipc::access` gives the command:

- **Read**, from any session: `diagnostics`, `export_diagnostics`, `discover_sonos`,
  `list_audio_outputs`, `get_speaker_settings`.
- **Act**, only from the active console session: `test_volume`, `set_speaker_setting`,
  `set_speaker_level`, `use_tv_audio`.
- **Configure**, only from the active console session and only against the current revision:
  `save_configuration`, `reset_configuration`, `save_night_schedule`, `enable_night_schedule`,
  `set_schedule_notifications`, `set_disable_loudness_during_night_schedule`.

A caller is at the console when its session equals the console session. When no session is at the
console (`0xFFFFFFFF`), no caller is.

A command without a level is refused as unknown. Arguments are parsed strictly: an unknown argument
or a wrong type is refused before the command runs. The configuration inside a `save_configuration`
request is read like any `AppConfiguration`, which ignores unknown fields. The command bodies are
the desktop app's own (`commands::*_on`, `commands::*_of`, or the `runtime` function the desktop
command calls). Two machine rules apply on top:
- a save must keep a speaker and a fixed output, and keeps the machine's start-at-sign-in value;
- a reset keeps the speaker and the fixed output.

These 15 commands are `ipc::FORWARDED`. The tray sends them to the service instead of running them
(`client::intercept` in `src-tauri/src/machine_service/client.rs`). The other 18 registered
commands stay in the tray:
- update status, checks, settings and pages;
- the project repository link and settings-window navigation;
- the system clock format and locale;
- the demo flags;
- two reads served from the tray's mirror, `get_snapshot` and `get_schedule_status`.

Two tests keep the lists complete:
- `every_registered_command_is_classified_once` in `client.rs` reads the `generate_handler!` list
  from `src-tauri/src/lib.rs`. It fails unless every registered command is in exactly one list and
  every listed command is registered. It also expects exactly 33 registered commands.
- `every_forwarded_command_has_an_access_level` in `ipc.rs` checks that `ipc::access` classifies
  every forwarded command.

### Protocol messages

The protocol version is 1 (`ipc::PROTOCOL`). Each message is a JSON object tagged by `type`.
Unknown message types and unknown fields are refused.

From the tray to the service:
- `Hello { protocol }`: the first message. Another version gets `Incompatible`, and the connection
  closes. A second `Hello` is a protocol error and ends the connection.
- `Request { id, op, args, baseRevision }`: one forwarded command. The tray sends requests only
  after `Welcome`. It sets `baseRevision` only for Configure commands.

From the service to the tray:
- `Welcome { protocol, revision, snapshot, schedule }`: the full state, sent after `Hello`. The
  service subscribes to events before it takes the snapshot, so no event falls between the two. A
  client that falls too far behind on events gets a new `Welcome` instead of the missed events.
- `Incompatible { protocol }`: the service's own version, sent before it closes the connection.
- `Response { id, ok, error, revision }`: the result of one request. For a Configure command,
  `revision` is the revision its result reflects.
- `Event { name, payload }`: a shell event under its usual name. The tray mirrors the status, Night
  Mode status and speaker-settings events.
- `Configuration { revision, configuration }`: the machine configuration, each time it changes.
- `Notify { title, body }`: a Night Mode toast.
- `Stopping`: the service is stopping. The tray shows the service as unavailable and reconnects.

### Revisions

`ServiceHost` in `src-tauri/src/machine_service/host_impl.rs` counts configuration revisions. Each
service process starts at its start time in milliseconds, so revisions keep rising across restarts
(amended by [ADR 0905](0905-speaker-address-and-pipe-flow.md); before, every process started at
1). `publish_configuration` runs after every Configure request and after every event the
service emits. When the configuration differs from the one last published, it raises the revision,
whatever changed it: a tray request or the Night Mode worker. It then broadcasts `Configuration`
with the new revision.

The rules that keep a stale settings window from overwriting newer settings:
- A Configure request must carry a `baseRevision` equal to the current revision. A missing or older
  one is refused before anything changes.
- The check, the change and the publication run under one lock (`ServiceHost::writes`). The
  revision checked is therefore still current when the change applies, and two saves cannot both
  pass. The lock is taken before the speaker write gate, never inside it.
- The settings window keeps the `configurationRevision` of the snapshot it rendered, and sends it
  as `baseRevision` with `save_configuration` (`ui/src/main.ts`). The other Configure commands
  carry the revision of the tray's mirror.
- Each connection writes events before responses (a biased select in `server.rs`). The
  `Configuration` that a change caused therefore reaches the tray before the change's `Response`.
- The tray takes configurations only from `Welcome` and `Configuration`, never from the snapshot in
  an event or a response, which may predate the newest configuration. It stores a configuration
  before its revision, and reads the revision before the snapshot. A newer revision therefore
  always comes with its configuration (`client.rs`).
- On `Welcome` and `Configuration` the tray emits `configuration-changed`. The settings window then
  redraws from the mirror. While the form is in use, it only marks itself stale. It then reloads
  when its next settings save ends.

### Server verification

Release builds check the server before they send `Hello` (`client::verify_server`). They ask the
service manager about the service with the rights every interactive user has (`scm::installed` in
`src-tauri/src/machine_service/scm.rs`):
- **Installed and running:** the pipe server's process id (`GetNamedPipeServerProcessId`) must be
  the process id the service manager reports for the service.
- **Installed but not running:** refuse. Nothing the tray trusts serves the pipe then.
- **Not installed** (a `--console` scheduled task): the server must run in session 0, and the
  pipe's owner must be LocalSystem, LocalService or the Administrators group. A standard user's
  process cannot make any of them the owner of what it creates.
- **Debug builds** skip the check, so a developer can run `--console` in an interactive session.

A failed check ends the connection. The tray then shows the service as unavailable and retries
every 2 s.

### Toasts

The service sends `Notify` to every connection. Each connection drops it unless the client's
session is the active console session at that moment (`server.rs`). The tray shows it only if its
own account allows notifications, and asks Windows each time (`client.rs`). The service host
reports notifications as permitted, because permission is per account (`host_impl.rs`).

## Consequences

- A tray in a background session, including over Remote Desktop, can:
  - read status, settings, diagnostics, audio outputs, discovered speakers and speaker settings;
  - change its own account's start-at-sign-in setting, which stays in that account's settings.
- It cannot:
  - test the volume, change the speaker's settings or switch it to TV audio;
  - change the machine configuration, the Night Mode schedule or the toast setting;
  - receive Night Mode toasts.
- A refused request fails with one of these texts:
  - "Only the account using this computer's screen can change speaker settings."
    (`dispatch::READ_ONLY`), for an Act or Configure request from outside the console session;
  - "Settings were changed from another account. Review them and try again." (`dispatch::STALE`),
    for a Configure request without the current revision;
  - "Synchronization service unavailable" (`host::SERVICE_UNAVAILABLE`), when the tray is not
    connected, or when the connection ends or 30 s pass before the service answers. When a
    forwarded `get_speaker_settings` or diagnostics request fails, the tray answers it itself, with
    empty speaker settings or diagnostics from its mirror, so the settings window still loads.
    Since [ADR 0905](0905-speaker-address-and-pipe-flow.md), 30 s without an answer also ends the
    connection, and the tray connects again;
  - "The service is busy with this account's earlier requests. Try again." (`server::BUSY`),
    for a request beyond the in-flight limit (ADR 0905);
  - "The speaker took too long to answer. Try again." (`server::TOO_SLOW`), for a read still
    running after 25 s (`server::READ_DEADLINE`, ADR 0905).
- Authorization depends on the caller's session, not its account. Any process in the console
  session can act and configure.
- A command added upstream fails the classification test until it is put in one of the two lists
  and the expected count is raised.
- Accepted risks:
  - Any interactive account can read status and the machine settings, including the selected
    speaker and the fixed output.
  - An administrator can always impersonate the service, for example by replacing its executable.
    The checks do not try to prevent that.
  - Without an installed service, any process in session 0 whose pipe is owned by LocalSystem,
    LocalService or the Administrators group passes the server check.
- Hooks in upstream-owned files:
  - `src-tauri/src/lib.rs`: `host::route` wraps `tauri::generate_handler!`, so a tray client hands
    forwarded commands to `client::intercept`. `host::start_sync_workers` starts client mode
    instead of the runtime when the machine is set up for it (`src-tauri/src/host.rs`, fork-owned).
  - `src-tauri/src/commands.rs`: the command bodies as host-generic functions (`*_on`, `*_of`),
    and `build_diagnostics` made visible to the crate, so the service runs the desktop code.
  - `src-tauri/src/tray.rs`: the Night schedule toggle, the speaker switches and the speaker
    settings read go through `host::`, so a tray client forwards them.
  - Serde derives, so both sides can encode and decode what crosses the pipe: `Deserialize` on
    `UiStatus` and `UiSnapshot` (`src-tauri/src/state.rs`), on `ScheduleStatus`
    (`src-tauri/src/night_schedule.rs`) and on the speaker settings types
    (`crates/sonos/src/client.rs`); `Serialize` on `SpeakerSetting` (`src-tauri/src/runtime.rs`).
  - `ui/src/main.ts`: the optional `configurationRevision` field of the snapshot, `baseRevision` on
    `save_configuration`, and the `configuration-changed` listener that redraws from the mirror.
  - The `ServiceUnavailable` status: the variant in `src-tauri/src/state.rs`, its match arms in
    `src-tauri/src/runtime.rs` and `src-tauri/src/tray.rs`, and its label in
    `ui/src/connection.ts`.
