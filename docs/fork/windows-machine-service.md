# Machine-wide synchronization (Windows)

Fork-only. With the `machine-service` cargo feature, one process synchronizes the speaker for every
account on the computer. Per-account tray apps then no longer compete for it. The session gate (ADR
0901) is the stopgap until then.

This page covers the console mode, which is the core that the Windows service will run later, and
the pipe that turns each account's tray into a client of it. The service (SCM) registration, the
per-machine installer, the ProgramData ACLs and the firewall rule are later steps and are not built
yet.

## What `--console` does

`oas-volume-bridge.exe --console` starts without a window or tray:

1. It loads `%ProgramData%\<identifier>\config.json` strictly. A missing or invalid file is an error
   and stays where it is. Unlike the desktop app, nothing is renamed to `.corrupt` and there is no
   fallback to defaults.
2. It requires a selected speaker and a **fixed output**. Following the default output is rejected,
   because in session 0 the default output is not the one a person chose, and Windows moves it when
   the USB output is unplugged (spike results G4 and G7 in `session0-spike.md`). If the fixed output
   is unplugged at startup, a warning is logged and synchronization retries until it returns.
3. It logs to `%ProgramData%\<identifier>\logs\speaker-volume-bridge.log.<date>`. Log lines record
   status transitions only. They never include the configuration, device ids, speaker ids or
   addresses.
4. It takes `%ProgramData%\<identifier>\private\owner.lock` exclusively. A second `--console`, or an
   import while one runs, exits with code 4. Windows releases the lock when the process ends, even
   after a crash.
5. It runs the same runtime supervisor and Night Mode worker as the desktop app, through the
   `SyncHost` seam (`src-tauri/src/host.rs`). The machine host never pauses for a session switch, has
   no tray and shows no toasts.
6. On Ctrl+C, Ctrl+Break or closing the console window, it stops the runtime. It then waits up to
   4 s for both workers to return, flushes the log and exits with code 0. Without a console, for
   example as a scheduled task, it runs until it is stopped from outside.

The GENA subscription is not yet released on stop; it lapses on the speaker after 300 s. That is a
known upstream issue, scheduled as a separate fix.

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

The installer will set `MachineSync` later; for now set it by hand, from an elevated prompt:

```powershell
New-Item "HKLM:\SOFTWARE\<identifier>" -Force | Out-Null
New-ItemProperty "HKLM:\SOFTWARE\<identifier>" -Name MachineSync -Value 1 -PropertyType DWord -Force
```

Debug builds also enter client mode when the environment variable `OAS_MACHINE_SYNC` is `1`, so a
developer can try it without changing HKLM.

The pipe:
- **Name:** `\\.\pipe\<identifier>.sync.v1`, plus `-dev` for debug builds.
- **Who can create it:** only the machine-wide process. It claims the name before synchronizing and
  exits with code 1 if anyone already holds it.
- **Who can connect:** local interactive accounts, with read and write access but without the right
  to add server instances.
- **Server check:** release clients only talk to a server in session 0, so an interactive
  `--console` serves only debug clients.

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
| 3 | Configuration missing, invalid or not usable machine-wide |
| 4 | Another process owns machine-wide synchronization |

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
