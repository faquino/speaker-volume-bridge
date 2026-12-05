# ADR 0902: Synchronize from a per-machine Windows service

**Status:** Accepted (fork decision, 2026-11-06)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

The fork runs on one Windows PC that several local accounts share through fast user switching.
[ADR 0901](0901-session-gated-runtime.md) stops the per-account trays from fighting over the
speaker. It lets only the tray in the active console session run a runtime. That stopgap leaves
these gaps:

- Settings stay per account. The speaker follows the mapping, cap and Night Mode schedule of
  whoever is at the console. A change made in one account never reaches the others.
- Synchronization needs a running tray in the console session. An account whose tray is not
  running leaves the speaker unsynchronized while it is at the console.
- Before anyone signs in, no tray runs at all. While the console shows the sign-in screen during a
  switch, every tray is paused. In both cases nothing synchronizes and no Night Mode schedule runs.

ADR 0901 named a machine-wide Windows service as the long-term fix. The session 0 spike
(`docs/fork/session0-spike.md`) tested that on the target PC:

- A probe running as LocalService in session 0 attached to the fixed output and wrote its volume
  (G1, G2).
- Volume and mute keys from both accounts reached it as user events (G3).
- It kept working across an unplug and replug on the same USB port, user switches, a sign-out and
  sleep (G4, G5).
- Speaker events arrived only with an inbound firewall rule. Without one, polling still followed the
  speaker (G6).

The spike decided to go ahead with LocalService, a mandatory fixed output and an installer-managed
firewall rule.

## Decision

With the `machine-service` cargo feature (Windows only), one process synchronizes the speaker for
every account. It runs as a Windows service, and each account's tray becomes its client. The code is
in `src-tauri/src/machine_service/`. The runbook is `docs/fork/windows-machine-service.md`.

### One executable, one core

- The service is the app's own executable, started with `--service`. `run_from_args` in
  `src-tauri/src/machine_service/mod.rs` reads the arguments before the desktop app starts. Without a
  machine-service argument, the desktop app starts as usual.
- `--console` runs the same core (`run_core`) without the service manager, for tests.
- The core runs the desktop app's runtime supervisor and Night Mode worker through the `SyncHost`
  seam (`src-tauri/src/host.rs`). Its host, `ServiceHost` in `host_impl.rs`, has no tray and no
  session gate. It never pauses, and it sends events and toasts to the connected trays.
- At start, the core takes `private\owner.lock` exclusively, then reads the configuration under
  that lock. It opens its log, claims the tray pipe, and only then starts the runtime and the Night
  Mode worker. A second owner exits with code 4. A pipe that another process already holds ends the
  start with code 1.

A service, rather than the scheduled task used for the soak tests, gives crash restarts, a clean stop
at shutdown, and a process id that the trays can check (see below).

### The service

`src-tauri/src/machine_service/scm.rs` runs it, and `install.rs` registers it:

- **Name:** the bundle identifier, plus `-dev` for debug builds. The display name is the product
  name.
- **Account:** `NT AUTHORITY\LocalService`, the account that passed the spike.
- **Start:** automatic. It depends on the Windows audio service (`Audiosrv`), which itself depends on
  the audio endpoint builder.
- **Crashes:** failure actions restart it after 5, 30 and 60 s. The failure count resets after a day.
  A Rust panic writes `logs\panic.log` and ends the process with code 70 without reporting a stop.
  The service manager treats that as a crash.
- **Refusals:** a start that ends with a non-zero code reports "stopped" with that code as a
  service-specific exit code. Examples are an unreadable or invalid configuration file (code 3),
  another owner (code 4) and a pipe that another process holds (code 1). That is not a crash, so
  the service manager does not restart it, and a bad configuration cannot loop.
- **Stopping:** it accepts STOP and PRESHUTDOWN, with a 15 s preshutdown timeout. The control handler
  reports "stop pending", with no controls accepted, before it returns. windows-service frees the
  handler after a stop, so no further control may reach it. The core then tells the trays it is
  stopping and closes the pipe (up to 2 s). It stops the runtime and waits up to 4 s for the
  workers.
- **Resume:** it accepts power events. After sleep, the Night Mode worker reconciles at once. A PC in
  modern standby, like the target PC, sends services no resume event, so this does not run there.
- **Unconfigured start:** the service also starts when there is no machine configuration yet, or
  when it lacks a speaker or a fixed output. It then has no speaker and reports
  `configurationRequired`. A tray at the console completes the configuration. Refusing to start
  would leave no service for that tray to reach.
- **Wrong caller:** `--service` started from a shell, not by the service manager, prints a message
  and exits with code 1.

Exit codes, shared with `--console` and the management commands:

- 0: stopped cleanly, imported, or the management command succeeded.
- 1: I/O failure, such as paths, the log folder, the owner lock, the pipe, writing the
  configuration or a failed management command.
- 2: bad arguments.
- 3: configuration invalid or not usable machine-wide. For an import, also a missing source, or an
  existing machine configuration without `--force`.
- 4: another process owns machine-wide synchronization.
- 70: the service panicked.

### Shared configuration under `%ProgramData%`

- **Location** (`paths.rs`): `%ProgramData%\<identifier>`, with `config.json`, `logs\` and
  `private\owner.lock`. Every account uses this one configuration.
- **Strict loading** (`config.rs`): an unreadable or invalid file is an error and stays where it
  is. Nothing is renamed to `.corrupt`, and there is no fallback to defaults.
- **Machine rules** (`config::check`): a selected speaker and a fixed output, on top of the
  upstream validation. Following the default output is rejected. Saves from a tray go through the
  same rules, and a reset keeps the speaker and the fixed output (`dispatch.rs`).
- **Why a fixed output:** in session 0 the default output is machine-wide, and the last account to
  change it would choose for everyone (spike G7). Unplugging the USB interface moves the default to
  another device (G4), so a service that follows the default would drive that device. A fixed
  output kept synchronizing across an unplug and replug on the same port (G4). If it is missing at
  start, the service logs a warning and the runtime retries until it returns.
- **Import:** `--import-config` copies an account's desktop settings under the same rules. It clears
  start at sign-in and the Loudness restore claim, which belong to that account's own copy.

The data folder is created or taken over by `setup::prepare_data_folder` (`setup.rs`):

- An existing folder is taken over only if it is a real folder, not a link or other reparse point,
  and SYSTEM or the administrators own it.
- Anything else is renamed aside to `<folder>.untrusted-<seconds>`. A rename moves a link itself,
  never its target.
- The reason: a standard user can create that folder, or a link, before the installer runs. Its
  owner could change its permissions, and the elevated installer and the service would then write
  where that user chose.
- Permissions: inheritance from `%ProgramData%` is removed. SYSTEM and the administrators get full
  control, LocalService gets modify, and nobody else gets access. Files already inside take the
  folder's permissions.
- `icacls` runs from System32 by full path and acts on a link itself, never on its target.

### Per-machine installer

- **Overlay:** `src-tauri/tauri.machine-service.conf.json` turns on the `machine-service` feature,
  sets NSIS `installMode` to `perMachine`, and adds the hooks in
  `src-tauri/windows/service-hooks.nsh`.
- **Build:** `scripts/fork/build-windows-service.ps1` builds the NSIS installer with
  `tauri.fork.conf.json` and that overlay. Afterwards it restores `src-tauri/Cargo.toml` byte for
  byte, because the Tauri CLI writes the build features into it.
- **Program Files only:** the service account runs whatever sits at the executable's path, and only
  Program Files keeps standard users from replacing it. Three checks enforce this:
  - the directory page (`.onVerifyInstDir`);
  - the pre-install hook, because `/S` and `/P` skip that page;
  - `--install-service` in release builds, which compares the resolved executable path with
    Program Files.

During an install, the elevated work that touches files, permissions or the firewall is in the
executable, not in NSIS. `--install-service` (`install.rs`) does it in this order:

1. Prepares the data folder (see above).
2. Imports the installing account's desktop settings if there is no machine configuration yet. A
   failed import is only reported, and the service then starts unconfigured.
3. Creates or updates the service, with its description, failure actions and preshutdown timeout.
   It waits up to 30 s while an earlier uninstall still releases the old entry.
4. Adds the firewall rule. A failure here is only a warning.
5. Starts the service and waits up to 30 s for it to run.
6. Sets `MachineSync` only once the service runs. If the service does not start, it clears
   `MachineSync` and fails.

`--uninstall-service` stops the service, deletes it even if the stop failed, and removes the firewall
rule and `MachineSync`. The configuration and the logs stay. `--stop-service` stops the service and
waits.

The NSIS hooks only do what has to happen around the file copy:

- **Before the copy:** set the service to disabled and stop it, so a pending crash restart cannot
  start it mid-copy. End and delete the `\oas-svc\console-localservice` test task, which would hold
  the owner lock. Close every account's tray with `taskkill`, because Restart Manager cannot close
  processes in other sessions and would abort the install. Last, wait up to about 30 s until
  Restart Manager has seen nothing use the program file for 2 s in a row (amended 2026-11-19 and
  2026-11-20).
  - **Why:** right after the hook, the installer asks Restart Manager what uses the program file.
    If anything does, it offers to close it, and aborts with "Failed to kill" when it cannot. On
    the target PC that happened twice, once with the hook that did not wait and once with a hook
    that only waited for the trays. Both times the only program the installer tried to close was
    Windows' Inventory and Compatibility Appraisal service (`InventorySvc`), which had the file
    open, and it could not close it. The installer's check only counts, which Restart Manager does
    not log, and Restart Manager then logs only what it tries to close; so the first time a tray
    that was still exiting may also have been listed. After the first abort a retry a
    minute later installed; after the second the computer was shut down, and the next install, the
    next morning, went through. How long `InventorySvc` keeps the file is not known. With the wait,
    two installs in a row on the target PC found another Windows service, the Program Compatibility
    Assistant (`PcaSvc`), using the file right after `taskkill`; the hook waited about 2.5 s for it
    each time, and neither install asked. A tray that is still exiting after `taskkill`, which does
    not wait, would stop the install the same way.
  - **How:** the hook asks the same question every 0.5 s, in a new Restart Manager session each
    time, because a session keeps listing a program after it exits. Both times the installer's
    check came less than about 1 s and 2 s after `taskkill` and found the file in use, so one free
    answer right after `taskkill` proves little: the file has to stay free for 2 s. It asks about
    every session, session 0 included, where `InventorySvc` runs. The wait comes last in the hook,
    and the installer's own check follows it at once. When it has to wait, the installer's details
    name the programs that use the file when the wait starts, when one comes back after the file
    was free, and when the wait gives up, and say when the file became free.
  - **Event log:** each round logs the start and end of its Restart Manager session (10000 and
    10001). When the hook names programs and Restart Manager reports a reason it could not close
    one of them, such as another account's tray in another session, it also logs "restart
    required" (10005); its event data, not its message, names them. A program it expects to close,
    as the installer expected `InventorySvc`, logs no 10005 even if closing it then fails. The
    installer's own check is the last session, the one with any 10002.
  - **Bound:** the wait counts rounds, not the clock: about 30 s plus Restart Manager's own time.
    If Restart Manager cannot be asked four times in a row, the hook says so in the details and
    stops waiting. After the wait the install carries on as before, and the installer's own check
    asks or aborts.

- **After the copy:** add an all-users Start menu entry, then run `--install-service`. If it fails,
  show a warning (not with `/S`) and return its code.
- **Uninstall:** first only stop the service, so a cancelled uninstall starts it again. Close every
  account's tray and wait as above. After the files are gone, delete the service with `sc.exe` and the firewall rule
  with `netsh.exe`, and remove `MachineSync`. Delete the `%ProgramData%` folder only when "Delete the
  application data" is ticked. An update only stops the service.
- **An aborted install** makes the service automatic again and starts it.
- System tools run from `$SYSDIR` by full path.

### Firewall rule

`setup::allow_through_firewall` adds one inbound Allow rule, named `<product name> (service)`:

- **Program:** the service's executable path.
- **Remote addresses:** the local subnet only.
- **Profiles:** private and domain. Public networks get nothing.
- **Earlier rules:** every rule for the same program is deleted first. A Block rule from an earlier
  firewall prompt would win over the Allow rule.
- **Tool:** `netsh` from System32, by full path.

The rule names the program, not a port. The GENA callback listener binds a new port, picked by the
system, each time the runtime connects to the speaker (`selected_local_bind` in
`src-tauri/src/runtime.rs` asks for port 0). There is no fixed port to open.

A rule is needed at all because session 0 never shows a firewall prompt, and LocalService cannot add
a rule itself. Without one, the speaker's events are dropped (spike G6). With fallback polling on,
the runtime still reads the speaker every 5 s, so changes made on the speaker arrive late.

### Trays become clients

- **Switch:** a non-zero DWORD `MachineSync` under `HKLM\SOFTWARE\<identifier>` makes the desktop
  app in every account a client (`machine_sync_enabled` in `client.rs`). HKLM gives one switch for
  all accounts that every account can read and only administrators can change. Debug builds also
  accept the environment variable `OAS_MACHINE_SYNC=1`.
- **No local synchronization:** in client mode, `host::start_sync_workers` starts no runtime, no
  Night Mode worker and no session gate.
- **Mirror:** the tray mirrors the service over a local named pipe and forwards the commands the
  service runs (`ipc::FORWARDED`, routed by `host::route`). The pipe and its access rules are in the
  runbook and in [ADR 0903](0903-service-ipc-authorization.md).
- **No fallback:** when the service cannot be reached, the status reads "Synchronization service
  unavailable" and the tray retries every 2 s. It never synchronizes in its own process. A service
  that is restarting or being updated would otherwise meet a tray that competes with it again.
- **Server check:** with the service installed, release clients trust the pipe only when the
  service's own process serves it. The service manager reports that process id to every account.
  While the service is installed but not running, they trust no server.

## Consequences

- Every account shares one configuration, and the speaker behaves the same whoever is at the
  console. A change from one account reaches the other accounts' open settings windows.
- Synchronization and the Night Mode schedule run from computer start, before anyone signs in and on
  the sign-in screen. The results on the target PC are in `docs/verification-matrix.md`.
- Every account can read the status and the settings. Only the account at the console can change the
  settings or act on the speaker.
- Standard users cannot read the machine configuration or the service log directly. A tray shows
  them the settings, but not the service log.
- These stay per account:
  - **Start at sign-in.** Each account keeps it in its own settings file and its own sign-in entry.
    The import clears it in the machine copy, and saves from a tray never change it there. An
    account that is not at the console can still change its own.
  - **Notification permission.** Each tray asks Windows for its own account. Night Mode toasts
    appear only in the console session, and only when that account allows them.
  - **Log level.** Each tray logs to its own account's log folder, at the level its own settings
    file has when the tray starts. The service logs under `%ProgramData%\<identifier>\logs`, at the
    level the machine configuration has when the service starts. A save from the settings form
    changes neither level. A reset returns the machine configuration's level to the default.
- The installer does not handle these:
  - **Per-user installs.** A per-machine install cannot see an earlier per-user install. It has to
    be uninstalled in every account first. The runbook covers the firewall rules it leaves behind.
  - **Active Setup.** The installer registers no Active Setup component, so it runs no per-account
    step when an account next signs in.
  - **Other accounts' HKCU.** The installer turns on start at sign-in for no account. Each account
    turns it on from Settings. A tray retargets an existing sign-in entry at the new location the
    first time it runs (upstream `autostart::refresh_existing`).
  - **Trays in other sessions.** The installer closes them. They come back at the next sign-in, when
    start at sign-in is on, or from the Start menu.
- Without `MachineSync`, every tray synchronizes on its own behind the ADR 0901 session gate, as
  before. That is the case without the service, after `--uninstall-service`, and when
  `--install-service` could not start the service.
- When the firewall rule could not be added, synchronization still works, but changes made on the
  speaker arrive late through polling.
- The same happens on a network that Windows classifies as public, where the rule does not apply.
  Windows usually classifies a network it has not seen before as public. On the target PC that
  happened after the router was replaced. The status still shows synchronized. With fallback
  polling off, nothing reads the speaker on a schedule, so changes made on it wait until something
  else reads it, such as a reconnect. The fix is to set that network's profile type to private in
  Windows' network settings. The rule stays off public networks.
- Behavior on stop and reconnect is covered in
  [ADR 0904](0904-reconnect-and-subscription-release.md).
- Hooks in upstream-owned files (`src-tauri/src/host.rs` and `src-tauri/src/machine_service/` are
  fork-owned):
  - `src-tauri/src/lib.rs`: `mod host`, `mod machine_service` behind the `machine-service`
    feature on Windows, a `compile_error!` on other platforms, the `run_from_args` call before the
    desktop app starts, `host::start_sync_workers` in place of the two start calls, and
    `host::route` around the generated command handler.
  - `src-tauri/src/commands.rs`: most commands the service also runs move their bodies into `*_on`
    or `*_of` functions that take a `SyncHost` or an `AppState` instead of Tauri state.
    `build_diagnostics` is `pub(crate)`.
  - `src-tauri/src/state.rs`: `start_runtime` takes any `SyncHost`, the `ServiceUnavailable`
    status, and `Deserialize` on `UiStatus` and `UiSnapshot`.
  - `src-tauri/src/runtime.rs` and `src-tauri/src/night_schedule.rs`: generic over `SyncHost`
    instead of `AppHandle`, `Serialize` on `SpeakerSetting`, `Deserialize` on `ScheduleStatus`, and
    the `ServiceUnavailable` arm in `status_name`.
  - `src-tauri/src/tray.rs`: the Night schedule toggle, the speaker switches and the speaker
    settings go through `host.rs`, plus the unavailable label and its match arm.
  - `src-tauri/src/logging.rs`: the log appender comes from the fallible builder, so an unopenable
    log file is an error, not a panic.
  - `src-tauri/windows/installer.nsi`: both `CheckIfAppIsRunning` calls pass the full `$INSTDIR`
    path. With the bare file name, a running app could go undetected and the file copy then failed.
  - `src-tauri/Cargo.toml`: the `machine-service` feature, the optional `windows-service`
    dependency and the `windows` API features it needs.
  - `crates/sonos/src/client.rs`: `Deserialize` on the speaker settings types, so a tray can read
    them from the pipe.
  - `ui/src/connection.ts` (the unavailable label) and `ui/src/main.ts` (a save sends the
    configuration revision the form shows, and the form redraws when the settings change elsewhere).
