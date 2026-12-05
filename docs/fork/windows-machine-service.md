# Machine-wide synchronization (Windows)

Fork-only. With the `machine-service` cargo feature, one process synchronizes the speaker for every
account on the computer. Per-account tray apps then no longer compete for it. The session gate (ADR
0901) is the stopgap until then.

This page covers:
- the core, which runs as a Windows service or, for tests, in a console;
- the pipe that turns each account's tray into a client of it;
- the per-machine installer that sets all of this up.

## What `--console` does

`oas-volume-bridge.exe --console` starts without a window or tray:

1. It loads `%ProgramData%\<identifier>\config.json` strictly. An unreadable or invalid file is an
   error and stays where it is: unlike the desktop app, nothing is renamed to `.corrupt` and there is
   no fallback to defaults. It starts unconfigured (status `configurationRequired`) in two cases:
   - the file does not exist yet;
   - the file lacks a speaker or a fixed output. That can happen after a reset or a schedule change
     made while unconfigured. Its other settings are kept, but no speaker is used.

   A tray at the console then completes the configuration. Nothing is written until it does.
2. It requires a selected speaker and a **fixed output**. Following the default output is rejected,
   because in session 0 the default output is not the one a person chose, and Windows moves it when
   the USB output is unplugged (spike results G4 and G7 in `session0-spike.md`). If the fixed output
   is unplugged at startup, a warning is logged and synchronization retries until it returns.
3. It logs to `%ProgramData%\<identifier>\logs\speaker-volume-bridge.log.<date>` and keeps the
   newest 14 daily files. Its own lines record status transitions and the pipe and speaker-address
   events of ADR 0905, with known request names only. Each runtime generation logs its start, and
   a settings save or reset from a tray logs the restart it causes. A session that finds another
   device at the speaker's address, or loses the address the speaker's events go to, says so
   before it reconnects (ADR 0907). Tray connections are logged at debug level
   only; each tray logs its own. They never include the configuration, device ids, speaker ids or
   text a tray sent. The runtime's reconnect warnings,
   shared with the desktop app, quote the failed request, which includes the speaker's address.
4. It takes `%ProgramData%\<identifier>\private\owner.lock` exclusively. A second `--console`, or an
   import while one runs, exits with code 4. Windows releases the lock when the process ends, even
   after a crash.
5. It runs the same runtime supervisor and Night Mode worker as the desktop app, through the
   `SyncHost` seam (`src-tauri/src/host.rs`). The machine host never pauses for a session switch, has
   no tray and shows no toasts.
6. On Ctrl+C, Ctrl+Break or closing the console window (or a stop from the service manager, see
   below), it stops the runtime. It then waits up to
   4 s for both workers to return, flushes the log and exits with code 0. Without a console, for
   example as a scheduled task, it runs until it is stopped from outside.

Within those 4 s, the runtime releases the speaker subscription with UNSUBSCRIBE (at most 1 s). The
Night Mode worker is aborted even in the middle of a speaker call. After a failure, the runtime
retries every 2 s for its first minute, so a computer start synchronizes soon after the network is
ready. Later failures back off from 1 s to 30 s, and a session that ran for 30 s starts that over.
See [ADR 0904](../decisions/0904-reconnect-and-subscription-release.md).

`<identifier>` is the bundle identifier the build was made with:
`io.github.faquino.oasvolumebridge` with the fork overlay, `ms.miguel.sonosvolumebridge.desktop`
for a plain `cargo build`, plus `.ui-demo` for demo builds.

Verified on the target PC in an interactive console and in session 0 as LocalService, including a
24-hour run. Results are in `docs/verification-matrix.md`.

## Tray clients

When `HKLM\SOFTWARE\<identifier>` has a non-zero DWORD value `MachineSync`, the desktop app in every
account becomes a client of the machine-wide process:
- It never synchronizes itself: no runtime, no Night Mode worker and no session gate. Its settings
  window and tray mirror the service over a local pipe.
- When the service cannot be reached, the status reads "Synchronization service unavailable", and
  the app retries every 2 seconds. It never falls back to synchronizing in its own process.

The per-machine installer sets `MachineSync`. To set it by hand, from an elevated prompt (`reg.exe`,
because `New-Item -Force` fails on a key that already exists with other permissions):

```powershell
reg add "HKLM\SOFTWARE\<identifier>" /v MachineSync /t REG_DWORD /d 1 /f
```

Debug builds also enter client mode when the environment variable `OAS_MACHINE_SYNC` is `1`, so a
developer can try it without changing HKLM.

The pipe:
- **Name:** `\\.\pipe\<identifier>.sync.v1`, plus `-dev` for debug builds.
- **Who can create it:** only the machine-wide process. It claims the name before synchronizing and
  exits with code 1 if anyone already holds it.
- **Who can connect:** local interactive accounts, with read and write access but without the right
  to add server instances.
- **Server check:** with the service installed, release clients only talk to the service's own
  process; the service manager reports its process id to every account. Without the service (a
  `--console` scheduled task), the server must run in session 0 and its pipe must belong to a
  service account or the administrators. An interactive `--console` serves only debug clients.
- **Flow** ([ADR 0905](../decisions/0905-speaker-address-and-pipe-flow.md)):
  - A tray reads what the service sends while it writes its own requests.
  - At most 8 requests per tray run at once. Each further one is answered at once as busy.
  - A read still running after 25 s is given up and answered as too slow.
  - A tray that has read nothing for 10 s is disconnected and connects again.
  - A request without an answer after 30 s makes the tray connect again. The log then has "a request
    to the service got no answer in time" in the tray's log, or "a tray client stopped reading",
    "too many requests running" or "a read took too long" in the service's.
- **Speaker address:** when the service finds the speaker at a new address, it saves it and logs
  "saved the speaker's new network address", without the address.

What a client may do:
- Read status, settings, diagnostics, outputs and speakers, from any account.
- Act on the speaker or change settings, only from the account at the console. The service checks
  the caller's session on every request.
- Change settings only against the current revision. A request made after the settings changed
  elsewhere is refused with "Settings were changed from another account", and the window reloads.
- Starting at sign-in stays a per-account setting, kept in that account's own settings. An account
  that is not at the console can still change it.
- Night Mode toasts appear only in the console session, and only when that account allows
  notifications.

Fifteen commands go to the service (`ipc::FORWARDED`). The status and schedule reads come from the
mirror, and everything else stays in the account (updates, URLs, window navigation, clock format).
A test checks that every registered command is in exactly one list.

## Windows service

The same executable runs as a service with `--service`. The service manager starts it, and it stops
cleanly on STOP or PRESHUTDOWN. Three commands manage it, from an elevated prompt:

```powershell
oas-volume-bridge.exe --install-service    # install or update, then start and wait until it runs
oas-volume-bridge.exe --stop-service       # stop and wait
oas-volume-bridge.exe --uninstall-service  # stop and remove
```

How it is set up:
- **Name:** the identifier (`-dev` for debug builds).
- **Account:** NT AUTHORITY\LocalService. It starts automatically and depends on the Windows audio
  service.
- **Location:** the executable must be in Program Files. Elsewhere `--install-service` refuses,
  because the service runs whatever sits at that path.
- **Crashes:** a crash, including a Rust panic (exit 70), restarts it after 5, 30 and 60 s, with
  the count reset after a day. A refused configuration (exit 3) or another owner (exit 4) stops it
  with that code and does not restart it, so it does not loop.
- **Stopping:** on STOP or PRESHUTDOWN (15 s) the service reports "stop pending" from the control
  handler itself before anything else. windows-service frees the handler after a stop, so no
  further control may reach it.
- **Resume:** after sleep, the Night Mode worker reconciles at once. A PC in modern standby, like
  the target PC, sends services no resume event, so this does not run there. The worker still
  applies schedule transitions on its next pass.
- **Output with a new ID:** after a driver change, Windows can give the USB output a new ID. The
  service then logs that the fixed output is not connected and keeps retrying. Select the output
  again in Settings from the console account.

## Per-machine installer

`scripts/fork/build-windows-service.ps1` builds it with the overlays `tauri.fork.conf.json` and
`tauri.machine-service.conf.json` (feature `machine-service`, NSIS `perMachine`, hooks in
`src-tauri/windows/service-hooks.nsh`). It needs an administrator and installs to Program Files only.

The elevated work that touches files, permissions or the firewall is in the executable, not in NSIS.
`--install-service` does it in this order:
1. **Data folder.** It takes over `%ProgramData%\<identifier>` only if it is a real folder owned by
   SYSTEM or the administrators. Anything else is moved aside, such as a folder a standard user
   created first or a link. It then sets the permissions: SYSTEM and administrators full,
   LocalService modify, nobody else.
2. **Settings.** It imports the installing account's desktop settings if there is no machine
   configuration yet.
3. **Service.** It installs or updates the service.
4. **Firewall.** It replaces any rules for the executable with one Allow rule from the local subnet,
   on private and domain networks, using netsh from System32 by full path.
5. **Start.** It starts the service and waits for it.
6. **`MachineSync`.** It sets this only if the service runs. If it does not, it clears it, so the
   trays keep synchronizing on their own.

`--uninstall-service` undoes steps 3 to 6.

The NSIS hooks (`service-hooks.nsh`) only do what has to happen around the file copy:
- **Before files are replaced:**
  - refuse a location outside Program Files, including with `/S` or `/P`, which skip the directory
    page;
  - set the service to disabled and stop it, so a pending crash restart cannot start it mid-copy;
  - remove the `\oas-svc\` test task, which would hold the owner lock;
  - close every account's tray with `taskkill`. Last, wait up to about 30 s until Restart Manager
    has seen nothing use the program file for 2 s in a row. Otherwise the installer's own check,
    which asks the same right after, can find a tray that is still exiting, or another program
    that has the file open, and stop with "Failed to kill". On the target PC the program it could
    not close was Windows' inventory service (`InventorySvc`), twice. When the hook waits, the
    installer's details name what uses the file and say when it became free; there they have also
    named the Program Compatibility Assistant service (`PcaSvc`), which let go after about 2.5 s.
    `scripts/tests/test-windows-service-hooks.ps1` checks the wait.
- **After install:** add an all-users Start menu entry, then run `--install-service`. If that fails,
  show a warning (not with `/S`) and return its code.
- **Uninstall:**
  - first only stop the service, so a cancelled uninstall starts it again, then close the trays as
    above;
  - afterwards delete the service, the firewall rule and `MachineSync` with system tools, by full
    path;
  - delete the ProgramData folder only when "Delete the application data" is ticked;
  - for an update, only stop it.
- **An aborted install** makes the service automatic again and starts it.

Not handled by the installer:
- **Per-user installs.** A per-machine install cannot see an earlier per-user install. Uninstall
  that in every account first, keeping its data. That uninstall leaves behind the firewall rules
  Windows added when the account allowed the app through, which admit any address to that path.
  Remove them from an elevated prompt:
  ```powershell
  Get-NetFirewallApplicationFilter |
      Where-Object Program -like '*\AppData\Local\OAS Volume Bridge\oas-volume-bridge.exe' |
      Get-NetFirewallRule | Remove-NetFirewallRule
  ```
- **Start at sign-in.** Each account's tray turns it on from Settings, as before. The tray retargets
  an old start-at-sign-in entry at the new location the first time it runs.
- **Trays in other sessions.** The installer closes them, and they come back at the next sign-in or
  from the Start menu.

## Importing a configuration

```powershell
oas-volume-bridge.exe --import-config                      # this account's desktop settings
oas-volume-bridge.exe --import-config --from <config.json> # any other file
oas-volume-bridge.exe --import-config --force              # replace an existing machine config
```

Without `--from`, the import reads `%APPDATA%\<identifier>\config.json` of the account that runs it.
It applies the same rules as `--console`: choose a fixed output in Settings first. `startAtLogin` is
cleared in the machine copy, because starting at sign-in is a per-account choice. Writing to
`%ProgramData%` the first time needs an elevated prompt. The command refuses to run while a
`--console` process owns the lock.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Stopped cleanly, or imported |
| 1 | I/O failure (paths, log folder, writing the configuration) |
| 2 | Bad arguments |
| 3 | Configuration invalid or not usable machine-wide (for an import, also missing) |
| 4 | Another process owns machine-wide synchronization |
| 70 | The service panicked; the service manager restarts it |

## Building and running

Close the desktop app in **every** account first. Until the tray becomes a client, a running desktop
app still synchronizes on its own and competes with the console process.

```powershell
cargo build -p speaker-volume-bridge --features machine-service
.\target\debug\speaker-volume-bridge.exe --import-config
.\target\debug\speaker-volume-bridge.exe --console
```

The release build uses the Windows GUI subsystem. Under `--console` it attaches to the console of the
shell that started it, but the shell does not wait for it. To keep it in the foreground, use
`Start-Process -Wait -NoNewWindow`.

For a hardware-free run, add `ui-demo` (debug only). The process then hosts the loopback simulated
speaker. Import a demo build's configuration after choosing a fixed output in its Settings.

```powershell
cargo build -p speaker-volume-bridge --features "machine-service ui-demo"
```

### Session 0 soak test

Before the service exists, the scheduled-task harness from the spike runs `--console` in session 0.
Run these from an elevated prompt:

```powershell
schtasks /create /tn OASConsoleSoak /ru "NT AUTHORITY\LocalService" /sc once /st 00:00 /f `
  /tr "\"C:\Program Files\OAS Volume Bridge\oas-volume-bridge.exe\" --console"
schtasks /run /tn OASConsoleSoak
schtasks /end /tn OASConsoleSoak   # after the soak; ends the process without a clean stop
schtasks /delete /tn OASConsoleSoak /f
```

LocalService needs Modify rights on `%ProgramData%\<identifier>` (config, `logs`, `private`). The
installer will set them later. Until then, grant them by hand:

```powershell
icacls "$env:ProgramData\<identifier>" /grant "*S-1-5-19:(OI)(CI)M"
```

LocalService also cannot create a firewall rule. Without one, speaker events do not arrive and the
5 s fallback polling keeps synchronization going (spike G6).

## Changes made on the speaker arrive late

The firewall rule covers only private and domain networks. On a network that Windows classifies as
public, the speaker's events are dropped. With fallback polling on, changes made in the Sonos app
or with the speaker's buttons then arrive within 5 s instead of at once. The status still shows
synchronized. Windows usually classifies a network it has not seen before as public, for example
after a router replacement.

Check the network's profile and the firewall rule:

```powershell
Get-NetConnectionProfile | Format-List Name, InterfaceAlias, NetworkCategory
Get-NetFirewallApplicationFilter | Where-Object Program -like '*oas-volume-bridge.exe' |
    Get-NetFirewallRule | Format-Table DisplayName, Enabled, Action, Profile
```

If `NetworkCategory` is `Public` on the network the speaker is on, set it to private in Settings >
Network & internet > Ethernet (or Wi-Fi) > Network profile type. A change in the Sonos app should
then reach Windows at once, without restarting the service.
