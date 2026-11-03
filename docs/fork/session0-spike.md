# Session-0 spike runbook

Fork-only document. It decides go/no-go for moving synchronization into one
machine-wide Windows service (session 0, `LocalService`, with `LocalSystem` as
fallback) and turning the per-user tray apps into IPC clients.

The spike adds no production code. It uses two probe examples:

| Probe | Crate | What it exercises |
| --- | --- | --- |
| `windows_session0_probe` | `crates/platform-audio` | `WindowsAudioController` (Fixed or FollowDefault), `current_state`, `set_volume`, event origin, endpoint state |
| `gena_probe` | `crates/sonos` | `selected_local_bind` + `CallbackListener::bind` + `GenaClient::subscribe` wiring from `src-tauri/src/runtime.rs`, NOTIFY delivery, renew, unsubscribe, polling |

Both probes write a timestamped log file, because a scheduled task that runs as
SYSTEM or LocalService has no console. Each line is
`<UTC timestamp, ms> +<seconds since start> <TAG> ...`. Tags beginning with
`G1`..`G7` map to the criteria below.

The logs contain endpoint IDs, device names, the speaker name and its address.
Keep them on this machine. Per `AGENTS.md`, only short pass/fail summaries go into
issues or PRs.

## 0. Prerequisites

- Rust toolchain from `rust-toolchain.toml` (MSVC target) on the PC with the UCA-222 and the Ray on the same LAN.
- An **elevated** PowerShell for every step that touches `C:\ProgramData\svb-spike`, Task Scheduler or the firewall.
- At least two local accounts (session A, session B) with fast user switching enabled.

## 1. Build the probes

From the repository root:

```powershell
cargo build --release -p speaker-volume-bridge-platform-audio --example windows_session0_probe
cargo build --release -p speaker-volume-bridge-sonos --example gena_probe
```

The executables land in `target\release\examples\`.

## 2. Create the ACL'd spike folder

Copy the binaries out of the source tree so the service accounts never need read
access to it. Well-known SIDs are used so this works on localized Windows
(SYSTEM `S-1-5-18`, LocalService `S-1-5-19`, Administrators `S-1-5-32-544`).

```powershell
$root = 'C:\ProgramData\svb-spike'
New-Item -ItemType Directory -Force "$root\bin", "$root\logs" | Out-Null
icacls $root /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-19:(OI)(CI)RX'
icacls "$root\logs" /grant '*S-1-5-19:(OI)(CI)M'
Copy-Item target\release\examples\windows_session0_probe.exe, target\release\examples\gena_probe.exe "$root\bin\"
icacls $root
```

Result: SYSTEM and Administrators have full control. LocalService can read and run `bin` and write `logs`. Other users have no access.

## 3. Find the UCA-222 endpoint ID

Run the listing interactively first (in session A, not elevated):

```powershell
& 'C:\ProgramData\svb-spike\bin\windows_session0_probe.exe' --list --log "$env:TEMP\svb-list-a.log"
```

Copy the `ENDPOINT id=...` value of the UCA-222 line. It looks like
`{0.0.0.00000000}.{<guid>}`. In PowerShell, always put it in **single quotes**,
because unquoted braces are parsed as a script block:

```powershell
$dev = '{0.0.0.00000000}.{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}'
```

## 4. Running a probe as SYSTEM and as LocalService

Use this pattern for every run below. Use a new task name and a new log file for
each run. The logs open in append mode.

```powershell
$root = 'C:\ProgramData\svb-spike'
$exe  = "$root\bin\windows_session0_probe.exe"

# SYSTEM
schtasks /create /tn "\svb-spike\audio-system" /ru SYSTEM /sc once /st 23:59 /f `
  /tr "$exe --device $dev --seconds 600 --log $root\logs\g1-system.log"
schtasks /run /tn "\svb-spike\audio-system"

# LocalService
schtasks /create /tn "\svb-spike\audio-localservice" /ru "NT AUTHORITY\LOCALSERVICE" /sc once /st 23:59 /f `
  /tr "$exe --device $dev --seconds 600 --log $root\logs\g1-localservice.log"
schtasks /run /tn "\svb-spike\audio-localservice"
```

Notes:

- `/sc once /st 23:59` only exists to satisfy `schtasks`. Ignore the warning that the start time is in the past. The run is started with `/run`.
- `/tr` is limited to 261 characters. The paths above have no spaces and stay below that limit, so no inner quoting is needed.
- If a localized Windows rejects `NT AUTHORITY\LOCALSERVICE`, register the task by SID:

  ```powershell
  $action = New-ScheduledTaskAction -Execute $exe -Argument "--device $dev --seconds 600 --log $root\logs\g1-localservice.log"
  $principal = New-ScheduledTaskPrincipal -UserId 'S-1-5-19' -LogonType ServiceAccount
  Register-ScheduledTask -TaskPath '\svb-spike\' -TaskName 'audio-localservice' -Action $action -Principal $principal -Force
  ```

- On a laptop, `schtasks` tasks will not start on battery, and they stop when the machine goes on battery. Fix that with `Set-ScheduledTask -TaskPath '\svb-spike\' -TaskName <name> -Settings (New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries)`.
- Status and stop: `schtasks /query /tn "\svb-spike\audio-system" /v /fo list` (see `Last Result`) and `schtasks /end /tn ...`.
- Follow a live log from an elevated shell: `Get-Content "$root\logs\g1-system.log" -Wait`.

Before checking any criterion, confirm that the first lines show the context you expect:

```
... START windows_session0_probe Options { mode: Fixed("{0.0.0.00000000}.{...}"), ... }
... IDENTITY pid=1234 session=0 console_session=1 user_sid=S-1-5-18
```

`session=0` is required. `user_sid` must be `S-1-5-18` for SYSTEM or `S-1-5-19`
for LocalService. `console_session` is the session that currently owns the
console.

`windows_session0_probe` arguments:

| Argument | Effect |
| --- | --- |
| `--list` | Log the default render endpoint and every active render endpoint, then exit |
| `--device <id>` | Start `WindowsAudioController` in `Fixed { device_id }` |
| `--follow-default` | Start it in `FollowDefault` (G7) |
| `--seconds N` | Observation window after the write test (default 300) |
| `--log <path>` | Log file (also echoed to stdout) |
| `--no-write` | Skip the `set_volume` round-trip (long or reference runs) |

Every second, the probe polls `current_state`, the fixed endpoint's
`DEVICE_STATE`, the default render endpoint and the console session. It logs
only transitions. It also logs a `HEARTBEAT` every 60 polls. Core Audio events
are logged as they arrive.

## 5. GENA probe and the temporary firewall rule

`gena_probe` arguments: `--speaker <ip[:port]>` (or `--location <url>`, or no
target to SSDP-discover the first Sonos), `--seconds N` (default 300),
`--poll-seconds N` (default 2, `0` disables polling) and `--log <path>`.

The callback listener binds a random TCP port on the interface that routes to
the speaker. Session 0 never shows a firewall prompt, so without a rule inbound
NOTIFYs are dropped silently. The temporary rule is scoped to the probe
executable, inbound TCP and the speaker's address only:

```powershell
$speaker = '<speaker-ip>'
netsh advfirewall firewall add rule name="svb-spike gena_probe" dir=in action=allow protocol=TCP `
  program="C:\ProgramData\svb-spike\bin\gena_probe.exe" remoteip=$speaker profile=private enable=yes
```

Check that the LAN is classified as Private (`Get-NetConnectionProfile`).
Otherwise adjust `profile=`. If `gena_probe.exe` was ever run interactively and a
firewall prompt was dismissed, Windows may have created a **block** rule for it,
and that rule overrides the allow rule. List and remove such rules:

```powershell
Get-NetFirewallApplicationFilter -Program 'C:\ProgramData\svb-spike\bin\gena_probe.exe' | Get-NetFirewallRule
```

Remove the spike rule when you are done:

```powershell
netsh advfirewall firewall delete rule name="svb-spike gena_probe"
```

Run pattern (same as section 4):

```powershell
$exe = "$root\bin\gena_probe.exe"
schtasks /create /tn "\svb-spike\gena-system" /ru SYSTEM /sc once /st 23:59 /f `
  /tr "$exe --speaker $speaker --seconds 300 --log $root\logs\g6-system-rule.log"
schtasks /run /tn "\svb-spike\gena-system"
```

## 6. Go/no-go criteria

Run G1 to G5 first as LocalService. Repeat them as SYSTEM only for the criteria
that fail under LocalService.

### G1: fixed attach works

Run: `--device $dev --seconds 60`, as SYSTEM and as LocalService.

Pass:

```
IDENTITY ... session=0 ... user_sid=S-1-5-19
CONTROLLER started Fixed { device_id: "..." }
G1 ATTACH ok initial volume=NN muted=false
G4 DEVICE state ACTIVE
POLL current_state volume=NN muted=false
END ok
```

Fail: `END FAIL G1 initial current_state failed: ...`, an `EVENT bus closed`
line right after `CONTROLLER started`, or `G4 DEVICE state error: ...`. Also run
`--list` under each account. If session 0 lists fewer endpoints than session A,
record that.

### G2: writes are audible on the Ray and echo back as Application

Run: the G1 run (writes are on by default). Listen to the Ray while the probe
starts.

Pass:

```
G2 WRITE target set_volume(NN+5) -> Ok(()) in X ms
EVENT origin=Application volume=NN+5 muted=false
G2 WRITE target read back volume=NN+5 muted=false
G2 WRITE restore set_volume(NN) -> Ok(()) in X ms
EVENT origin=Application volume=NN muted=false
G2 WRITE round-trip restored the original volume
```

You should hear the level step up for about 2 seconds and then step back. (If
the starting volume is above 95, it steps down.) Fail: either `set_volume` result
is an `Err`, there is no `EVENT` echo, the echo says `origin=User` (echo
suppression would break), the read-back value differs, or the change is
inaudible even though the log shows it.

### G3: volume keys in session A and B arrive as User in under 100 ms

The probe cannot see the key press itself. Latency is measured against a
reference probe that runs **interactively in the session where the key is
pressed** and listens to the same endpoint.

1. Start the session-0 probe: `--device $dev --seconds 900 --no-write --log $root\logs\g3-localservice.log`.
2. In session A (not elevated), start the reference probe:
   `& 'C:\ProgramData\svb-spike\bin\windows_session0_probe.exe' --device $dev --seconds 300 --no-write --log "$env:TEMP\svb-ref-a.log"`.
   If that account cannot read `bin`, run the reference copy from `target\release\examples\` instead.
3. Press volume up and down about 10 times, with pauses of at least half a second. Toggle mute once.
4. Switch to session B. Repeat steps 2 and 3 there with `svb-ref-b.log`.
5. Compare the logs from an elevated shell:

```powershell
function Get-ProbeEvents($path) {
  Get-Content $path | Where-Object { $_ -match '^(\S+) .* EVENT origin=(\w+) volume=(\d+) muted=(\w+)' } | ForEach-Object {
    [pscustomobject]@{
      Time   = [datetime]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture, 'RoundtripKind')
      Origin = $Matches[2]; Volume = [int]$Matches[3]; Muted = $Matches[4]
    }
  }
}
$s0  = Get-ProbeEvents 'C:\ProgramData\svb-spike\logs\g3-localservice.log'
$ref = Get-ProbeEvents 'C:\Users\<user-a>\AppData\Local\Temp\svb-ref-a.log'   # then svb-ref-b.log
foreach ($r in $ref) {
  $m = $s0 | Where-Object { $_.Volume -eq $r.Volume -and $_.Muted -eq $r.Muted -and
         [math]::Abs(($_.Time - $r.Time).TotalMilliseconds) -lt 1000 } | Select-Object -First 1
  [pscustomobject]@{ At = $r.Time.ToString('HH:mm:ss.fff'); Volume = $r.Volume; Origin = $m.Origin
                     DeltaMs = if ($m) { [int]($m.Time - $r.Time).TotalMilliseconds } else { 'missing' } }
}
```

Pass: every key press in both sessions has a matching session-0 line with
`Origin = User` and `|DeltaMs| < 100`. Fail: missing lines, `Application` or
`Unknown` origin, or a delta of 100 ms or more.

Limits: this measures the delay between two Core Audio subscribers, not between
the key press and the event. Both probes timestamp in an async task after the
callback, so a few milliseconds of scheduling noise is expected.

### G4: USB unplug and replug are detected

Run: `--device $dev --seconds 300 --no-write`. While it runs, unplug the UCA-222,
wait 10 seconds, plug it back **into the same USB port**, then press a volume key.

Pass:

```
G4 DEVICE state UNPLUGGED            (or NOTPRESENT), within ~1 s of unplugging
POLL current_state error: ...        (the old registration is dead)
G4 DEVICE state ACTIVE               within a few seconds of replugging
G4 REATTACH restarting controller after the endpoint returned
CONTROLLER started Fixed { ... }
G4 REATTACH ok volume=NN muted=false
EVENT origin=User volume=...          for the key press after the replug
```

Also record whether any `EVENT device unavailable` line appeared. The library
does not register endpoint notifications in Fixed mode, so the probe expects to
detect the unplug by polling. A service would need its own detection, either a
poll or an `IMMNotificationClient`. Fail: no state transition, or no
`REATTACH ok` and no `User` events after the replug. If the state stays
`NOTPRESENT` after the replug, run `--list` to check whether the endpoint ID
changed. That is a finding, not a probe bug.

### G5: the probe survives user switch, sign-out and sleep/resume

Run: `--device $dev --seconds 3600 --no-write`. While it runs, do these in order,
pressing a volume key after each one: switch A→B, switch B→A, sign out of B,
sleep the PC for at least 2 minutes and then resume, then sign in to B again.

Pass:

- No `END` line until the time runs out, and `END ok` at the end. The closing `IDENTITY` line still shows `session=0`.
- `G5 CONSOLE session is now N` at each switch or sign-out.
- `G5 GAP NNN.Ns since the previous poll` after resume, followed by normal `POLL current_state volume=...` and `HEARTBEAT` lines.
- After every step, the next key press logs `EVENT origin=User ...`.
- `schtasks /query ... /v` shows the task still running during the test, and `Last Result` 0 afterwards.

Fail: the process ends early (`Last Result` other than 0, or no `END` line), a
`PANIC` line, `EVENT bus closed`, or `POLL current_state error` that lasts after
the step. The tokio deadline may not count time spent asleep, so the run can end
later than `--seconds`.

### G6: NOTIFYs arrive with the firewall rule; polling works without it

Run `gena_probe --speaker $speaker --seconds 300` as LocalService, twice: first
**without** the rule (`g6-localservice-norule.log`), then **with** it
(`g6-localservice-rule.log`). In each run, change the volume about 5 times from
the Sonos app or the Ray's touch controls. Repeat as SYSTEM if LocalService
fails.

Pass with the rule:

```
G6 LISTENER callback=http://<local-ip>:<port>/sonos-volume-bridge/<random>
G6 SUBSCRIBE ok timeout=300s
G6 NOTIFY #n seq=Some(k) state=volume=NN muted=false volume_changed=true ...   (one per change)
G6 POLL volume=NN muted=false                                                   (same values)
SUMMARY notifications=N arrivals=M
G6 UNSUBSCRIBE ok
```

Pass without the rule: `G6 SUBSCRIBE ok`, **no** `G6 NOTIFY` lines and
`arrivals=0` (proving that the firewall is what blocks them), while `G6 POLL`
follows every change within about `--poll-seconds`.

Read the `SUMMARY` line: `arrivals` counts accepted TCP connections and
`notifications` counts NOTIFYs that passed validation. `arrivals` can be one
higher because of the initial event. Sonos sends it right after `SUBSCRIBE`,
sometimes before the probe has recorded the SID, and the listener rejects it.
The desktop app behaves the same way. A larger gap means NOTIFYs come from an
unexpected peer address or SID. Fail: `G6 SUBSCRIBE failed`, no NOTIFY with the
rule, or `G6 POLL error: ...`. For runs longer than 240 s, also expect a
`G6 RENEW ok` line.

### G7: is FollowDefault meaningful in session 0?

Run: `--follow-default --seconds 600 --no-write` as LocalService (and as SYSTEM).
While it runs:

1. Compare the first `G7 DEFAULT render/multimedia <id>` line with the default output that session A shows in Sound settings (use the `--list` output from section 3 to map IDs to names).
2. In session A, change the default output to another device and back.
3. Switch to session B, set a different default output there, then switch back to A.

Read:

- `G7 DEFAULT ... error: ...` at start, or `G1 initial current_state failed`: session 0 has no default render endpoint, so **FollowDefault is not meaningful** and the service must use Fixed only.
- Defaults that match session A, and that change (`G7 DEFAULT <new id>` plus `EVENT default output changed`) when A or B changes them: the default is machine-wide. FollowDefault works, but the last user to change it wins for everyone. Record whether that is acceptable.
- Defaults that never change while A or B changes theirs: session 0 sees its own default. FollowDefault in the service would not follow any user, so it is **not meaningful**.

## 7. Decision

| Outcome | Decision |
| --- | --- |
| G1–G5 pass as LocalService, G6 passes (NOTIFY with rule, polling without) | **Go** with LocalService |
| Some of G1–G5 pass only as SYSTEM | **Go** with LocalSystem fallback; record which criterion needed it |
| G1, G2 or G3 fail under both accounts | **No-go**: keep per-user synchronization |
| G4 or G5 fail but recover after a controller restart | Go, with service-side supervision (poll or `IMMNotificationClient` plus restart) added to the plan |
| G6 NOTIFY fails with the rule, polling works | Go, polling-only or with an installer-managed firewall rule; record the latency cost |
| G7 | Informative: decides whether the service config offers FollowDefault |

Record results with short pass/fail notes only:

| Criterion | LocalService | SYSTEM | Notes |
| --- | --- | --- | --- |
| G1 | Pass | Not run | Session 0 lists the same render endpoints as both user sessions. |
| G2 | Pass | Not run | The write and restore succeed and echo as `Application`. The Windows endpoint volume does not attenuate the optical output, so the step is not audible on the speaker; the speaker volume has to be set over the network, which is what the app does. |
| G3 (A / B) | Pass / Pass | Not run | Every volume and mute key press in both sessions arrives as `User`, with the same millisecond timestamp as the reference probe. |
| G4 | Pass | Not run | Unplug: `NOTPRESENT` within 1 s, and Windows moves the default output to another device. `current_state` keeps returning the last value instead of an error. Replug on the same port: `ACTIVE`, and `User` events resume. |
| G5 | Pass | Not run | Survives user switches, a sign-out and sign-in, and about 6 minutes of modern standby. During standby the process keeps running throttled (60 s gaps). The console session briefly reads as `0xFFFFFFFF` during a switch. |
| G6 (rule / no rule) | Pass / Pass | Not run | With the rule, every change from the Sonos app arrives as a NOTIFY. Without it, no connection arrives at all, and polling follows every change. |
| G7 | Pass | Not run | The default output is machine-wide and session 0 follows it. The service still requires a fixed output, because an unplug moves the default to another device. |

Recorded 2026-11-02 on the target PC: Windows 11, USB optical interface, Sonos
Ray on the same LAN, two local accounts. An earlier run on a development PC with
a display-audio output also passed G1, G3, G4, G5 and G7.

Decision: **Go with LocalService**, a mandatory fixed output, and an
installer-managed inbound firewall rule. No USB watcher is needed for a replug on
the same port; the app's Fixed controller kept synchronizing across an unplug
and replug without restarting its session.

## 8. Cleanup

```powershell
schtasks /delete /tn "\svb-spike\audio-system" /f
schtasks /delete /tn "\svb-spike\audio-localservice" /f
schtasks /delete /tn "\svb-spike\gena-system" /f
# ...and any other \svb-spike\ task you created (schtasks /query /tn \svb-spike\)
netsh advfirewall firewall delete rule name="svb-spike gena_probe"
```

Archive whatever logs you need, then delete `C:\ProgramData\svb-spike`.
