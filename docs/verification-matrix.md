# Hardware verification matrix

## Mute at speaker volume 0 (fork, ADR 0908)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| At speaker volume 0, mute is not exchanged in either direction; above it, mute still travels both ways | `crates/synchronization/tests/speaker_zero_mute.rs`: the mute request for each computer state, including computer 1% and a highest speaker volume of 0, and a table of confirmations at and above speaker volume 0 for every observation source, both mute settings and both modes. `crates/integration/tests/speaker_zero_mute.rs`: the coordinator against a speaker modelled on the measured Ray (muted at 0, a touch up jumps to 15; unmuted, it steps by 2) and an output modelled on Windows 11, with Windows' mute at 0 in three callback orders. `runtime::lifecycle` ADR 0908 tests: the production supervisor against the loopback speaker, which keeps a mute, applies `SetMute` and sends NOTIFY requests, for Windows' own mute at 0, a start and a settings restart at 0, a one-way start at 0 and the measured touches. Twenty-two mutated versions of the two rules and of the coordinator's two call sites each fail a test, including one that applies the speaker's mute at 0 only when it arrives by event. Not covered: the speaker's firmware is modelled from the measurements; Windows' own mute is modelled as user callbacks; macOS and Ubuntu were not measured again. | On the target PC with two-way synchronization, **Synchronize mute** on, **Balanced** and **Mute speaker at zero volume** off; note the Diagnostics Mute row at each step, and read the speaker's mute in the Sonos app: the Ray's status light is green at volume 0 whether or not the speaker is muted. K0: with the earlier build, leave Windows at 0, where that build has muted the speaker, then install; nothing changes until one volume key up, which gives speaker 1 and Windows 2%, not muted. K1: volume keys to 0: the speaker is at 0 and not muted in the Sonos app; the Windows icon is muted and still muted after 2 s; Diagnostics shows speaker 0, output 0, and Mute "On" after about 0.5 s. K2: the slider to 0, from quick settings and from the Volume mixer: as K1. K3: from K1, one touch of volume up on the speaker: speaker 2, Windows 8%, not muted. K4: one touch of volume down with the speaker at 0 and Windows muted at 0: nothing changes. K5: mute the speaker in the Sonos app at 0, then one touch of volume down, which unmutes the speaker: Windows stays muted at 0 throughout. K6: mute key at 40% mutes the speaker and unmutes it again; a Sonos-app mute at speaker 12 mutes Windows and an unmute unmutes it. K7: with Windows at 40%, the Sonos-app slider from 12 to 0: Windows goes to 0; note whether Windows mutes itself; the speaker stays unmuted. K9: with audio playing, a key from 2% to 0: the end state is as in K1. The status light cannot show a brief mute on the way, because it turns green at 0 anyway. K12: at Windows 0 muted, change a setting (for example **Keep checking if updates are missed**), which saves and restarts: Windows stays muted and the speaker is unchanged. | Passed 2026-12-07 on the target PC: Windows 11, USB optical output, a real Sonos Ray, two accounts, the settings named in the reproduction column, the network profile private. The checks as first written also read the speaker's mute from its status light, expecting no green light at volume 0 while the speaker is not muted, and that part could not be done: the light turned out to be green at volume 0 whether or not the Ray is muted, and off at 1% and 2%. The mute was read instead in the Sonos app and in the Diagnostics Mute row, which shows "On" when the speaker is not muted and "Muted" when it is. The build was installed over the top with no question, the other account's tray connected again, and the service logged no warning or error from that start to the end of the first pass. K0: after the install Windows was still muted at 0 and the light green. One key up gave speaker 1%, output 2%, Windows not muted and the light off. K1 and K2, with the keys, quick settings and the Volume mixer alike: the Sonos app showed the Ray at 0 and not muted, the Windows icon was muted, and Diagnostics showed speaker 0%, output 0% and Mute "On"; whether "Muted" showed first was not noted. K3: speaker 2%, output 8%, Mute "On", and Windows not muted. K4: nothing changed. K5: in the first pass the Windows icon stayed muted from the moment the volume reached 0 to the end of the step. In the second pass Windows was still muted at 0 after the Sonos-app mute, and after the touch of volume down the Sonos app showed the Ray not muted; the Windows icon was not noted again after that touch. K6: the mute travelled both ways. K7: Windows went to 0 without showing its mute icon, so Windows does not mute itself when two-way synchronization lowers it to 0; Diagnostics showed speaker 0%, output 0% and Mute "On". K9: the light turned green at 0, went off after one key up and turned green again at 0, as in K1; nothing else was noted. K12: after each of the two saves Windows was still muted at 0 and the Sonos app showed the Ray at 0 and not muted. Not checked: whether the speaker was still muted after the install in K0, and whether Windows reports its mute one step before 0 in K9, which the light cannot show. The second pass was made the same day; the Windows icon in K3 comes from it. |
| **Mute speaker at zero volume**, and one-way mode | The same files: the option still mutes the speaker at computer 0% (not at 1%), and the Ray's jump to 15 remains; one-way mode sends an unmuted 0 at the start and does not follow the speaker. | K10: with **Mute speaker at zero volume** on, saved at Windows 40%: keys to 0 mute the speaker, as the Sonos app shows, and Windows; the Windows mute key at 0 unmutes Windows, which stays unmuted after 1 s; one touch of volume up gives speaker 15 and Windows 45%. Turn the option off again at 40%. K11: one-way mode: keys to 0 leave the speaker at 0 and not muted; touches on the speaker do not change Windows; the mute key at 40% mutes the speaker. | Passed 2026-12-07 on the target PC, same setup as the row above apart from the setting each check changes. K10, with the option on: after the keys to 0 the Sonos app showed the Ray muted and Windows was muted, with Diagnostics at speaker 0%, output 0% and Mute "Muted"; the Windows mute key at 0 unmuted Windows, which stayed so, while the Sonos app still showed the Ray muted; one touch of volume up gave speaker 15%, output 45% and Mute "On". K11, in one-way mode: after the keys to 0 the Sonos app showed the Ray at 0 and not muted; touches on the Ray did not change Windows; the mute key at 40% muted the Ray and unmuted it again. After K13, when the results were collected, the option was found on, and the tester was not sure it had been turned off after K10. The readings show it was off during K12 and K13: with it on, the keys to 0 would have muted the Ray in K12, and the mute key would have muted it in K13. The service log fits that: it has a settings save 6 s before K11's one-way start, where the procedure turns the option off, and three more saves after K13's settings were turned on again; it does not name the setting saved. To be sure, the first step of K11 was repeated the same day with the option off, and its Sonos-app reading comes from that repeat; the first pass noted only the light there. |
| Open questions behind the documented limits | None: they depend on Windows and on the speaker. | K8: raise Windows from 0 while muted, with the quick-settings slider and with the Volume mixer's system slider (not an app's); note whether Windows unmutes. If it stays muted, listen with audio playing for a short burst; the speaker should end muted at the new level. K13: with **Synchronize mute** and two-way synchronization off, at 40% with audio playing, press the mute key and note whether the speaker goes silent (whether Windows' mute silences the optical stream). Restore the settings afterwards. | Answered 2026-12-07 on the target PC, same setup as the first row apart from the settings K13 turns off. K8: the quick-settings slider and the Volume mixer's system slider both removed Windows' mute when dragged up from 0 (to 30%: speaker 9%, output 30%, Mute "On"), and no burst, click or crack was heard. So neither control raises a muted Windows from 0 without unmuting it, and the case behind that limit did not arise. K13: the Ray kept playing while Windows showed muted at 40%, so Windows' mute does not silence the optical stream. **Synchronize mute** and two-way synchronization were turned on again afterwards. |

## Speaker identity and event callback address during a session (fork, ADR 0907)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| A running session never acts on another device that answers at the speaker's address, and reconnects when this computer loses the address the speaker's events go to; neither check ends a working session | `runtime::lifecycle` tests against a loopback speaker that can start answering as another speaker, refuse renewals, grant 2 s subscriptions and leave a description request unanswered: after a sleep the first read asks who answers and reads nothing from another speaker; another speaker's volume is never applied, with no check due; a key press after a sleep never reaches another speaker; a quiet session with polling off still checks; a refused renewal is followed by a check and a new subscription at once, and never by one to another speaker; a listener address this computer lost brings a new session that keeps running; another preferred route alone and a check with no answer keep the session, and the check is retried after the retry delay, neither at once nor only at the interval; a key gesture in progress when a renewal is refused and the listener's address is gone still reaches the speaker before the session ends. `runtime::session_check` tests when a check is due on either clock. Thirteen mutated versions of the checks each fail a test. Not covered: Windows' clocks and timers across a real modern standby, and a real route change. | On the target PC, with machine-wide sync: run as usual for a day with both accounts, changing the volume with the keys and from the Sonos app, and look for reconnects and for the new warning in the service log. Where the router allows it, give the speaker a new address and its old one to another speaker, then restart both, and check that the keys only change the selected speaker. With fallback polling on, the default, the restart usually ends the session first through a failed read, so the reconnect finds the selected speaker by its UDN without the new warning; the warning shows when the other speaker answers before any read fails, for example with polling off or after a sleep. Give this computer a new address (a router reservation and `ipconfig /renew`) and check that changes made in the Sonos app still reach Windows at once. | Normal use passed from 2026-11-23 to 2026-12-04 on the target PC: Windows 11, USB optical output, a real Sonos speaker among several in the house, two accounts, fallback polling on. There were 15 generations, one per service start and none from a settings change. No line said that another device answered at the speaker's address, that this computer's address toward the speaker changed, or that a new speaker address was saved. Sessions ran through many periods of modern standby without a reconnect, one of them 15.5 h long. Outside the first 30 s or so after each service start, while the network comes up as before, a session ended twice, both times on an HTTP error of a volume request, not of a check: once synchronized again 27 s later, and once 8 s later, around the time the router was replaced. The tester noticed nothing wrong with the volume. A check that finds the selected speaker, or this computer's address, logs nothing, so this shows that neither check fired wrongly, not how often they ran. Not tried on purpose: another speaker at the speaker's old address, and a new address for this computer during a session. The router was replaced with one on the same subnet, without the old address reservations. The speaker kept its address until the results were collected. Whether this computer's address changed is not in the data, and the only session on the new router's network started after a restart. Changes made in the Sonos app were not timed. |

Observed, not caused by this change:
- In the 20 minutes or so of use after the router was replaced, the tester thought changes made
  in the Sonos app or with the speaker's buttons reached Windows a little later than before, and
  was not sure. Checked on 2026-12-06: Windows had classified the new router's network as public,
  and its firewall was on for public networks with no inbound action set, so inbound connections
  are blocked by default. The only firewall rule for the program, as collected with the results,
  covers private and domain networks (ADR 0902). So the speaker's events were most likely dropped,
  and its changes arrived with the health read every 5 s. The status still showed synchronized,
  because the subscription itself succeeds, and nothing in the log shows whether events arrive.
  With the firewall rule turned off, the same tester once described the polling-only delay more
  clearly, as 1 to 5 s. Later on 2026-12-06 the tester set the network to private, and changes made
  on the speaker then reached Windows almost at once.
- The computer restarted while the new router was not yet set up like the old one. The service
  could not reach the speaker for 28 minutes, retrying at most every 32 s, also through a modern
  standby, until the computer shut down. On the next start, with the router set up, it
  synchronized in the usual time.

## Installer waits until nothing uses the program file (fork, ADR 0902)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| An install over the top closes every account's tray, even one with its Settings window open, and waits until nothing has used the program file for 2 s, without asking and without "Failed to kill" | `scripts/tests/test-windows-service-hooks.ps1` compiles the hook's wait with NSIS and runs it on stand-ins: a tray that `taskkill` ends at once; a tray that is still exiting, then another program that opens the program file 1 s after that tray is gone; another program that keeps the file open for a few seconds; a tray that is still there seconds after `taskkill`; and a tray that never goes. After each run it asks Restart Manager, as the installer does, whether anything uses the file. It also reads the hook's details, which carry the hook's own tick counts, and the tick count at which each stand-in let go: what the hook named, also when a program came back and at the bound; that the file stayed free for 2 s after the last one let go; and that the hook gave up about 2 s after it started waiting with a 2 s bound. It checks that the wait is the last step of both hooks, and fork CI checks that the installer's check follows each hook at once. Mutated hooks fail the test: no time free, free answers counted across a return, no naming on a return or at the bound, half or double the bound, a step after the wait, and the earlier hooks, which did not wait or waited only for the trays. The test first removes the debug privilege from its own token, so that an administrator's `taskkill` cannot end the slow stand-ins, and checks that it cannot. In session 0 it skips only the case where `taskkill` ends a tray. Fork CI runs it after building the installer. Run so far only from a non-elevated prompt, with Windows PowerShell and pwsh; not yet in fork CI. Checked by hand on the development PC: the details name a service in session 0 with its service name. Not covered: a real tray with WebView2, another account's session, a holder in session 0 such as the real `InventorySvc`, Restart Manager failures, and an older `uninstall.exe` already on disk, which a reinstall that uninstalls first runs without the wait. | On the target PC, with machine-wide sync: open Settings on Diagnostics in account A, leave account B's tray running, and install over the top from account A, several times. Once, keep the program file open from an elevated PowerShell until the installer stops the service, and let it go 10 s later. Copy the installer's details, and collect its Restart Manager events with their event data: the hook adds one session per round and may log "restart required" (10005) when Restart Manager reports a reason it could not close a program the hook names, such as another account's tray, and the installer's own check is the last session before any 10002. | Hook that waited only for the trays, 2026-11-20 on the target PC: Windows 11, two accounts. Of six installs over the top, five closed both trays and finished without a question, in about 10 s. One, about 3 minutes after the previous install, asked to close a running copy and stopped with "Failed to kill"; the computer was then shut down, and the next install, hours later, went through. Its Restart Manager events show that the only program the installer tried to close was Windows' Inventory and Compatibility Appraisal service (`InventorySvc`), which it could not close. The same holds for the first abort, on 2026-11-19 with the hook that did not wait, after which a retry a minute later installed. The installer's check only counts, which Restart Manager does not log, and Restart Manager then logs only what it tries to close, so whether a tray that was still exiting was also listed is not known, least of all for the first abort. No hang or crash of the app or WebView2 was logged. Waiting until the file stays free: passed 2026-11-20 on the target PC, same setup. Four installs over the top; none asked or stopped. With Settings on Diagnostics in account A and account B's tray running, the hook closed both trays, the file was free from the first answer on, and the installer's check came about 2.6 s after the hook started asking. With the program file held open from a PowerShell window, the details named that window, then said "No longer in use after about 7.0 s."; in the Restart Manager sessions the first free answer came within half a second of the window letting go, and five free answers over 2.1 s came before the installer's check, which started 7 ms after the hook's last session ended. Two more installs, about 30 s apart, with only account A's tray running, started less than a minute before: both times the details named Windows' Program Compatibility Assistant service (`PcaSvc`), in session 0, when the wait started, and the file was free about 2.5 s later. A check right after `taskkill`, as with the earlier hooks, would most likely have found it. Restart Manager logged one session per round and no 10002 or 10005. The figure in "No longer in use after about" counts half-second rounds: the held install really waited about 8.2 s, because each round's Restart Manager session adds up to about 0.1 s. Not seen this time: `InventorySvc`, so how long it can keep the file is still not known. Not checked: a reinstall that uninstalls first. |

## Live Diagnostics input format (fork, ADR 0906)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| Diagnostics follows the speaker input format while it is shown, without focus, and stops reading it once Settings is closed | `ui/src/diagnostics-readings.test.mjs`: readings shown in the order they started, one periodic reading at a time with a pause after each, none while the page is not shown. `ui/tests/diagnostics-refresh.spec.ts` against the browser preview, on each platform's styling: a format change shows without focus, and the expanded technical details follow it; a redraw after `configuration-changed` keeps the format; with the native window hidden there is no reading for 5 s, and once it is shown again there is. Each browser test failed against the code without the change. Not covered: a real WebView2 window, and the real speaker's format codes. | On the target PC, with machine-wide sync, open Settings on Diagnostics in each account and leave it unfocused. Start and stop audio in another app, and wait 10 minutes after a stop. Close Settings, change the format while it is closed, and reopen it from the tray. Not checked by hand: that a closed window stops reading, because the service's own health reads reach the speaker anyway. | Passed 2026-11-19 on the target PC: Windows 11, USB optical output, a real Sonos speaker, two accounts. With Settings on Diagnostics in account A and the focus in a player, the row changed with no click: PCM 2.0 while playing, PCM 2.0 no audio about 6 to 7 s after a pause, PCM 2.0 again about 5 s after resuming, and No input 10 min 7 s after a pause. These times include the speaker's own detection. Account B did the same with account A's window left open on Diagnostics, so both windows were reading. Settings was closed or minimized, the playback changed, and the window was shown again about 10 s later. The row first showed the format from before, then the current one within a few seconds. During the test the service logged no warning, and no log had a request timeout, a busy answer or a tray disconnected for not reading. Not checked by hand: that a closed window stops reading. |

Observed, not caused by this change:
- The install over the top was started in account A with its Settings window open. After its hook
  had run `taskkill` on both trays, the installer still found a program using the program file and
  asked to close it. Account A's window closed, and the installer stopped with "Failed to kill".
  Cancelling and running it again a minute later installed without the question. The Restart
  Manager events, collected later, show that the program the installer tried and failed to close
  was Windows' inventory service. Whether a tray that was still exiting was also listed is not
  known: the installer's check is not logged, only what it then tries to close (see "Installer
  waits until nothing uses the program file").
- With the Balanced volume feel, a highest speaker volume above 55% left the speaker at 55% with
  the output at 100%. This is upstream's documented behavior: the Balanced curve ends at 55%, and
  the cap only lowers it. Direct and Scaled can reach a higher cap. The Volume page does not say
  so.

## Saved speaker address, settings refresh and pipe flow (fork, ADR 0905)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| The service saves a speaker address found by discovery, and both accounts' settings windows fill in and keep mirroring the service | `runtime::lifecycle` test against a loopback speaker: a session that finds the speaker by discovery saves its address without a restart, and the next session of the generation connects with discovery finding nothing. A lifecycle test with the release address check on: a speaker answering from this computer is used but its address is not saved. `runtime::address` tests: a save keeps the learned address of the same speaker, and never stores an address of this computer or a link-local one. A restarted service continues above the earlier revisions, and the tray does not count an old address in a window as a change. `machine_service` tests: change notices faster than a reading do not queue readings; an aborted speaker change still marks the reading stale; a save keeps the address the service learned; the tray keeps reading while a request waits for room in the pipe, and starts the connection over when a request gets no answer; the service disconnects a tray that stops reading, answers requests beyond the limit at once, and gives up a read after 25 s. Browser tests with slow device reads and frequent notices: the window fills in, a speaker change shows up, and a refresh never draws older settings than shown. Fork CI runs the browser tests. Not covered in CI: real discovery and a real address change, the installed service with two trays, hours of use. | Install over the previous per-machine install with both trays open. Store an address the speaker does not answer at, with the service stopped, and start it: within seconds the stored address answers again, and the log has one saved address. Stop and start the service: it connects without discovery. Open the settings window in both accounts and leave both open for at least 30 minutes: lists, speaker settings and volumes stay filled and keep following the keys. Change a speaker setting in one account and see it in the other. Use the computer for a day or two with both trays. | Passed 2026-11-17 to 2026-11-19 on the target PC: Windows 11, USB optical output, a real Sonos speaker, two accounts. The install over the top asked only for approval as an app from an unknown publisher and had the service running the new build at once; as before, it closed the other account's tray, which connected when opened again. The stored address answered before the install, because it had been corrected by hand. In three runs with an address the speaker did not answer at, the service synchronized 4.1 s after it started and saved the address it found, once per run, and the stored address answered again; the trays reconnected about 2 s after each start, and the speaker followed the keys right away. Service starts with the saved address synchronized within 50 ms, and stops released the subscription in 0.11 to 0.25 s. Both accounts' settings windows showed the selected speaker and output, the speaker count and the input format, and their speaker controls responded. With both windows open for about an hour, sleeps included, the volumes kept following the keys in both directions. A Loudness change in either account showed in the other. When the service stopped, both trays showed it unavailable and reconnected after the start, and the windows filled in again without a click. Over 1.8 days of use the lists never emptied and the volumes never froze, and no log had a request timeout, a busy answer, a read given up or a tray disconnected for not reading. Three computer starts synchronized 32.2 to 32.3 s after the start, 2.0 s after the last failed attempt. Not exercised: a real address change by the router (only stored by hand), and the pipe limits in the field (none was reached). |

Observed, not caused by this change:
- Three times in one evening, when audio started after about 15 minutes of silence, the speaker set
  its own volume to 0 for about 2 s and then rose back to its previous level within about 0.6 s. In
  two-way mode the output followed, so the Windows mixer dipped to 0 and came back. A screen
  recording shows why the speaker moved first:
  - The speaker volume, the output volume and the mixer change in the same frame, at the drop and at
    each step back up (0, 1, 11, 20, 22 on the speaker).
  - A key press in the same recording shows the output leading the speaker by about 0.6 s, the order
    a change from Windows takes.
  - Audio played without a gap, and the log shows no session restart or status change.
  The likely trigger is the speaker's TV Autoplay. Sonos staff say it re-arms after about 13 minutes
  of silence, and a Sonos ramp type that resets the volume to 0 and then rises quickly is documented
  by third parties. No Sonos document confirms the link. In two-way mode the app applies every
  speaker volume it reads, whatever the value.
  The tester then watched the speaker input format. When playback stops it turns from PCM 2.0 to
  PCM 2.0 no audio at once, and to No input about 10 minutes later. The dip happens when audio
  starts again after No input. The speaker's own fade-in is audible but not bothersome, so the
  tester chose to leave this as it is: the app does not hold back a speaker volume of 0.
- The Diagnostics input format is read again only when the settings window gains focus or changes
  page, so it kept showing no input while audio played. ADR 0906 reads it again while the page is
  shown.

## Faster reconnects and subscription release, 2026-11-09 to 2026-11-16 (fork, ADR 0904)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| The service synchronizes soon after the network is ready, releases its speaker subscription whenever a session ends, and stops quickly | `runtime::lifecycle` tests against a loopback speaker that records every request: retries every 2 s for the first minute, then doubling to 30 s; a session of 30 s or more starts the delays over; every session end, stop and restart releases its subscription, including a SUBSCRIBE still waiting for its reply; a stopped generation never touches local audio. `host` test: the Night Mode worker stops while a speaker call hangs. `demo` test: a stale UNSUBSCRIBE keeps the newer subscription. `logging` test: at most 14 log files are kept. Fork CI builds and tests the `machine-service` feature. | Install over the previous per-machine install. Restart twice and press the volume keys on the sign-in screen. Unplug the USB output for a few seconds and for longer, back on the same port. Stop and start the service. Save a setting from a tray. Cut the speaker's power, stop and start the service, and power the speaker again. Use the computer for a week. | Passed 2026-11-09 to 2026-11-16 on the target PC: Windows 11, USB optical output, a real Sonos speaker, two accounts. After the reinstall the service ran and both trays connected. Over 10 computer starts it synchronized 32.2 to 32.3 s after it started (41 s before) and 2.0 to 2.1 s after its last failed attempt (16 s before). On the sign-in screen the speaker followed the keys steadily about 26 to 28 s after the screen appeared, also on the authentication step. Every stop that held a subscription released it (14 of 14) and took 0.13 to 0.31 s; stops without one took 0.06 s. A configuration save from a tray restarted the runtime after releasing the previous subscription. USB unplugs of 3 s and 3 minutes on the same port did not end the session, and the speaker followed the keys again within about 2 s of the replug. With the speaker unpowered the session ended and the retries came 1, 2, 4 and 8 s apart; a service restart with the speaker still off synchronized 2.2 s after the speaker answered, 50 s after the start. A week of use, including a day of Windows repairs from safe mode, had no crash. Not exercised: the reset of the delays after a stable session (no session ended in a generation whose delay had grown), and log retention (fewer than 14 days of logs). Changing a setting and putting it back sent nothing, because a tray sends a save only when the machine settings change. |

Observed, not caused by this change:
- On the day of the Windows repairs, the fixed output came back from a restart under a new
  endpoint ID. Over two starts the service retried for about 7 minutes of running time, logging
  that the fixed output was not connected, until a save from a tray stored the new ID. A fixed
  output is matched by its ID only, and its absence shows as a generic error.
- From the same day on, the speaker had a new network address from the router, which the tester
  confirmed in the Sonos app. Each connection first waited for the stored address and then found
  the speaker by discovery, about 5 s later: starts then synchronized 7.1 s after the last failed
  attempt instead of 2 s. The service never stores a rediscovered address (ADR 0904); ADR 0905
  changes that.
- That day the speaker was also unreachable for about two minutes, around when its address
  changed, and the service reconnected by itself.
- With the slower speaker reads, the second account's settings window stayed incomplete. The output
  and speaker lists stayed empty, and the speaker settings showed as temporarily unavailable. The
  volumes it showed stopped following the keys, yet the header still said Connected and
  synchronization kept working. Restarting the service brought the window's volumes back. The code
  explains it as follows:
  - Each speaker read in the service took about 5 s.
  - The service announces a speaker-settings change every 5 s.
  - A settings window discards any refresh that a change notice overlaps.
  - The tray's requests then queued in the service until the pipe stopped moving.
  - The incomplete Speaker and Follow lists offered only the current entries plus "no speaker" and
    "follow the system output", and the service refuses to save either of those.
- An unplug ends a fixed-output session only if the output is written while it is gone: reads keep
  returning the last value. That explains the earlier USB result, where a write during the unplug
  ended the session.

## Windows service and per-machine installer, 2026-11-06 to 2026-11-09 (fork, `machine-service`)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| The service synchronizes for every account from the computer start, and the per-machine installer sets it up | `machine_service` tests: parsing of the service commands; a missing or incomplete configuration starts unconfigured, and a configuration saved while unconfigured still starts; invalid JSON stops with code 3; the client trusts only the pipe server whose process the service manager reports. Local build of the per-machine installer with the hooks. Not covered in CI: the service manager, the installer hooks, the sign-in screen. | Uninstall the per-user app in every account, keeping its data. Run the per-machine installer from one account. Check the service settings, the data folder permissions, the firewall rule and `MachineSync`. Open the tray in both accounts. Restart and press the volume keys on the sign-in screen before anyone signs in. Stop and start the service, end its process by force, reinstall over the top with both trays open, and use the computer for a few days. | Passed 2026-11-06 to 2026-11-09 on the target PC: Windows 11, USB optical output, a real Sonos speaker, two accounts. The service ran as LocalService, automatic, depending on the audio service, restarting after 5, 30 and 60 s, and accepting preshutdown. The existing data folder was kept, with SYSTEM and administrators full, LocalService modify, nobody else, and there was one firewall rule (local subnet, private and domain). It synchronized 23 ms after the install, and both accounts' trays connected, the second from the all-users Start menu entry. Over 9 computer starts, it synchronized before anyone signed in, each time 41 s after it started, and the volume keys on the sign-in screen moved the speaker. Trays that start at sign-in connected within 0.1 s. A stop showed in the trays at once, and they reconnected within 0.25 s of the start. After a forced end, the service manager restarted it after 5.0 s and the trays reconnected about 1 s later; a second one 8 minutes later waited 30 s, as configured. A reinstall over the top had the service running again within 5 s. It closed the other account's tray, which reconnected when opened again. Over 2.6 days with 6 sleeps (the longest 2 h 17 min) there was no reconnect outside computer starts and no crash. Two Night schedule saves from a tray reached the machine configuration. On one start the fixed output appeared late and was attached on the next attempt. The installer asked only for administrator approval, as an app from an unknown publisher. Latency was minimal in both directions, and the second account's Start menu showed one entry. |

Observed, not caused by this change:
- At every computer start the first five attempts failed while the network was not ready, so
  synchronizing took the full 41 s of backoff instead of starting once the network came up.
- Uninstalling the per-user app leaves the firewall rules Windows added when each account allowed
  it through (inbound from any address on private networks, to a path in that account's folder).
  The runbook now says how to remove them.
- On the sign-in screen the speaker followed the keys less steadily, as seen in the Sonos app.
  Until the service synchronizes, the keys change only the local volume, and in two-way mode the
  first synchronization applies the speaker's volume to the output, so earlier presses are lost.
- Synchronization also runs while the speaker plays something other than its TV input, such as
  music from the Sonos app, as upstream does.
- The settings window may have appeared for an instant when a tray started at sign-in. This was
  not confirmed.

## Windows tray clients of machine-wide sync, 2026-11-05 (fork, `machine-service`)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| Each account's tray is a client: it mirrors the service and forwards changes, and never synchronizes itself | `machine_service` tests: frames and protocol validation; every registered command is forwarded or local, exactly once; authorization (reads open, acting needs the console session, configuration changes need the current revision); a real-pipe test with two clients (state on connect, a change reaches both with a new revision, which arrives before the response, a background session is refused, toasts reach only the console, a clean stop); a squatter blocks the pipe; an early stop still stops the server; one speaker settings reading is shared per change. | Run the service in session 0 as LocalService and set `MachineSync`. Install the tray in two accounts. Exercise both sync directions, a cap change, the tray's Night sound and Night schedule items, a change in one account appearing in the other's open settings window, start at sign-in per account, Night Mode toasts, the service stopped and started again, and a reboot. | Passed 2026-11-05 on the target PC: Windows 11, USB optical output, a real Sonos speaker, two accounts. The release client trusted the session-0 service and connected in both accounts. Changes reached the other account's open window without a click, start at sign-in stayed per account, there were no volume jumps across switches, and toasts appeared once. With the service stopped the tray read "Synchronization service unavailable" within about 1 s, and it reconnected about 2 s after a start or a reboot. Latency felt higher than with no tray (under 1 s to the speaker, about 2 s back); every client re-read the speaker settings on each change, now shared, and the latency is not yet re-measured. |

Observed, not caused by this change:
- A cap below the top of the mapping curve corrects higher local volumes down to the cap's local
  equivalent (cap 50 holds Windows at 93 with the default curve), as ADR 0024 specifies.
- Save schedule applies the current block even when the schedule is disabled. `apply_saved` does
  this on purpose, as an explicit test of the grid.

## Windows machine-wide console core, 2026-11-04 (fork, `machine-service`)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| `--console` synchronizes for every account from session 0 | `machine_service` tests: argument parsing; strict configuration loading (missing or invalid files are reported and never renamed; a speaker and a fixed output are required); the owner lock is exclusive and is taken before the configuration is read; import clears the per-account start-at-login and Loudness restore claims; stopping waits for both workers; status logging records transitions only. `logging` test: an unopenable log file is an error, not a panic. | Close the desktop app in every account. Import the desktop settings, which must use a fixed output. Run `--console` interactively, then from a scheduled task as LocalService with the planned ProgramData ACL (SYSTEM and Administrators full, LocalService modify) and the planned firewall rule (inbound to the executable from the local subnet, private and domain profiles). Exercise both sync directions, mute, a second instance, fast user switching, the lock screen, signing out the other account, sleep, a USB unplug, the rule turned off and on, and a 24-hour run. | Passed 2026-11-04/05 on the target PC: Windows 11, USB optical output, a real Sonos speaker. Both directions had low latency in an interactive console and in session 0. A second instance exited with code 4, and Ctrl+C stopped within 0.4 s. In session 0, there were no volume jumps across switches, and the lock screen, sign-out, sleep and USB replug all recovered. With the rule off, speaker-side changes still arrived, 1 to 5 s late through polling; with it on again, they were immediate within about 10 s. The 30-hour run included four computer starts, and the startup task resumed synchronizing about 37 s after each one. Every outage recovered without intervention. |

The log shows four things for later robustness work:
- After the USB replug, the reconnect waited the full 30 s backoff, because an
  earlier sleep had raised it and a working session never resets it.
- At computer start, the network was not ready yet, so the first five attempts
  failed within milliseconds.
- In modern standby with the screen off, the network dropped about every two
  minutes. Each drop logged a reconnect, about 200 warnings in five hours.
- With a fixed output, a replugged device is only noticed on the next retry,
  because there is no device notification in that mode.

## Two-way quantized confirmation snap-back, 2026-11-02 (ADR 0024)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| A slow volume step that shares the speaker volume is not reverted | Coordinator regression on the default piecewise curve: startup at local 30 with speaker 9, then slow steps to 28, 26 and 24, each through dispatch, settling and the final read, followed by a same-value speaker notification. Local volume stays at each step; a real speaker change to 12 still maps to 40 with mute. Synchronizer tests cover the kept range, mute, a differing speaker volume, a missing observation and the cap correction. | Two-way mode on, default curve. Press volume down about once every 2 seconds from 40 down to 10, then up again. Every press moves the output by one step and none bounces back. Change the speaker volume from the Sonos app and verify the output follows. | Fixed in CI. Native check passed 2026-11-02 on Windows 11 with a fixed USB output and the `ui-demo` loopback speaker: slow presses down and up no longer bounce. Passed 2026-11-03 against a real Sonos speaker on the target PC (USB optical output, default curve, cap 55): no bounce, low-latency keys, and speaker-side changes followed. |

Before the fix the regression fails at startup: local 30 is corrected to 31. Before
the fix, the same native setup bounced near 30% (30 to 28 and back to 30) and slow
presses could not get past it.

## Windows fast user switching session gate, 2026-11-02 (fork, ADR 0901)

| Check | Automated coverage | Manual reproduction | Result |
| --- | --- | --- | --- |
| Only the console session drives the speaker | `session_gate` tests: `should_run` truth table. The production supervisor, using mock session observations, stops once and restarts once (generation 1 → 0 → 2) across console → background → failed query → console, and requests Night Mode reconciliation. A launch inside a background session never starts a runtime. A save while paused stays paused. The real Night Mode worker publishes nothing while paused and resumes afterwards. | Sign in to two local accounts with the app running in both, two-way mode on, and different mapping curves or caps. Change volume in the active session, then switch users and change volume again. Verify the speaker volume no longer pumps to 0 or to the cap. The background instance shows "Paused: another user session is active" in Settings and the tray, and the active one stays Connected. Configure different Night Mode schedules in each account and verify that only the active session's schedule is applied. Switch back and verify synchronization resumes within about 2 seconds. Also check a launch while the account is in the background (autostart after switching). A locked console that no one has switched away from keeps synchronizing. | Passed 2026-11-03 on Windows 11 with a USB optical output and a real Sonos speaker: two accounts with identical settings, six switches. Each switch paused one session and resumed the other as a new generation, with no runtime errors. Volume stayed put across switches, and volume keys on the sign-in screen also synchronized. Volume, mute, speaker-side changes, a USB unplug and replug and a sleep and resume all kept synchronizing. Not checked: different curves or caps per account, per-account Night Mode schedules, a launch in the background. |

Each regression test fails against a faulty variant of the code:
- Restarting on every console observation fails the exactly-once test.
- Deferring the first probe to the polling loop fails the background-launch test
  and the exactly-once trace.
- Removing the Night Mode tick check fails the worker test.

Coverage limits: CI substitutes the Win32 session queries with scripted
observations. Through the Wry-only `AppState::start_runtime`, CI covers only the
shared guard, not a real runtime restart. Remote Desktop sessions are expected to
stay paused, and that is not exercised. Manual speaker commands from a paused
session are not gated.

The native logs show that each session's gate polls independently. In three of
six switches, the resuming session started before the other session paused, so
both runtimes ran for 0.7 to 1.3 seconds. No volume change was observed in that
window. The planned machine-wide service removes the overlap.

## Local volume settling regression, 2026-10-12

Before the fix, native observation captured repeated output callbacks and volume
reversals during a rapid adjustment. Runtime logs also recorded output-device
unavailability and reconnects; the arbitration fix does not establish a repair
for device disconnects.

Automated coverage: coordinator startup followed by repeated local input, stale
speaker events, latest-volume dispatch, immediate mute superseding queued volume,
deadline stability, a final read and subsequent independent speaker control. Burst
and mute regressions fail on the original implementation. Runtime callback
draining is exercised through the production helper.

Manual reproduction: launch the source build with a selected writable native
output, two-way mode and a real speaker. Repeatedly raise volume using the keyboard
or system slider, then stop. Repeat while lowering. Verify intermediate values
are not replayed after stopping and there is no repeated reversal. Toggle mute
during adjustment; verify no older queued volume restores the previous mute.
After settling, adjust volume from the speaker controller and verify the computer
follows. Repeat with fallback polling disabled, a piecewise mapping and the
safety cap. Native post-fix acceptance is pending; CI cannot establish hardware
latency, audible behavior or disconnect recovery.

## Windows ARM64 native acceptance follow-up, 2026-10-12

PR #214 was already merged when this run began. Its exact head was checked in an
isolated worktree and built using the direct Windows configuration and optimized
production runtime, without demo or native-updater-acceptance features. Temporary
build-only overrides supplied version 1.7.0 and separate application identity,
preferences, shortcut and notification activation registration. Overrides were
restored after building and are excluded from this contribution. The installed
application and its state were not replaced. This standalone executable does not
establish signed installed-package acceptance.

### Agent-observed native results

| Check | Result |
| --- | --- |
| Architecture | Windows ARM64 host; actual executable PE machine independently verified as ARM64 |
| Edition/version | Updates displays Direct download for Windows and compiled 1.7.0; ARM64 discovery target verified separately |
| Automatic startup delay | Fresh isolated state: first persisted attempt 30.44 seconds after process start; public discovery succeeded |
| Stable | Actual public release 1.8.0 offered |
| Include prereleases | Policy change cleared the stable offer, checked again and offered actual public prerelease 1.8.2 |
| Regional timestamp | Display matches the Windows user's month/day/year and 12-hour clock preferences; alternate settings not tested |
| Open release | Native stable-offer action opened the exact 1.8.0 release page through the system default browser |
| Download update | Native action invoked the browser and reported success; downloaded installer provenance/completion remains unverified; nothing installed or executed |
| Full process restart | Include prereleases, cached 1.8.2 offer, prior successful-check time, enabled check/notification preferences and speaker selection restored; real speaker reconnected |
| Notification state | Stable and prerelease deduplication identities persisted; this alone does not prove visible OS delivery or activation |
| Hardware | Real speaker selected with user authorization; Connected displayed during update interactions; synchronization continuity remains unverified |
| Microsoft Store | No genuine installed candidate available; Store acceptance unavailable |

### Activation regression

The real registered Windows COM factory test now passes the application identity
first and toast launch arguments second, as the native API does. This sequence
failed before the fix: both schedule and update activation opened ordinary Settings.
The callback now reads the second parameter and the same regression passes in the
normal Windows test suite. The former test had mirrored the incorrect parameter
order. The test invokes the actual registered production COM callback and observes
its route callback; it does not drive a native WebView. Existing shared activation
tests cover emitted navigation. Native retest passed with user assistance as
recorded below.

### Automated verification and coverage limits

The unmodified Windows code failed strict workspace Clippy on an unused import,
a Linux-only helper compiled on Windows, and the intentionally shared async
notification interface. The focused cleanup removes the import, scopes the helper
to Linux/tests and annotates the existing interface. Strict Clippy then passes.
This lint cleanup does not change runtime behavior. The separate activation
correction above fixes existing update routing.

Rust formatting and strict workspace Clippy pass. Workspace tests pass excluding
`speaker-volume-bridge-updater-artifact`. The unfiltered required command fails
because Windows refuses to launch that package's test executable without elevation.
No updater was enabled or run. Frontend formatting, lint, 51 unit tests and
production build pass. Nine website guide checks pass after generating required
local build metadata and using UTF-8. The normal browser suite reports 67 passes and three layout
failures: the Linux default schedule exceeds its viewport by two pixels, and the
Windows minimum-height speaker footer exceeds its viewport in both appearances.
Update policy, stale-action recovery and regional-format browser checks pass.
These fixtures do not establish native permissions, tray, delivery or sleep/wake.

### User-confirmed results and outstanding checks

The user confirmed that activating the isolated update notification reopened
Settings but did not select Updates after Devices was hidden. Visible delivery
and reopening are user-confirmed; correct routing failed before the fix.

After rebuilding, the user reported no remaining notice after restart. Both
versions were already recorded as notified. The isolated update-state file was
preserved privately and a fresh update profile started without changing the
speaker configuration or installed app. Production startup discovered 1.8.0 and
recorded one notice. With Devices hidden, the user confirmed activating that
fresh notice opened the correct Updates screen. Subsequent agent inspection after
reopening captured Updates with the 1.8.0 offer. Corrected activation is therefore
user-confirmed, with resulting page inspection recorded separately.

Repeated native manual checks succeeded and retained one notified-version entry.
The user reported no new notice after the previous full process restart and
confirmed no duplicate notice after the repeated manual checks. Exact historical
Notification Center notice counts were not recorded.

The user confirmed both isolated tray actions: Open settings reopened Devices and
Check for updates opened Updates. The user requested skipping per-app Windows
notification denial, so that check is explicitly skipped, not passed. No OS
notification settings were changed for this test.

ARM64 installer provenance, native stale-action rejection, offline recovery, bounded
retries and sleep/wake remain outstanding. Follow the documented manual sequence;
do not infer those results from mocked tests.

Issues #161, #162, #163 and #178 and epic #159 remain incomplete. Self-update #212
is unchanged. Website review: the Updates guide now explicitly describes notification activation.

## Linux ARM64 update-notification acceptance, 2026-10-12 (#159)

Tested PR #214's existing update implementation and a focused Debian packaging
correction (#216). No self-update feature, merge, release, publication or downloaded
installer execution was performed. Existing application state was not replaced.

### Automated results

- PR #214 passed Rust formatting, Clippy, all 179 normal-feature workspace tests,
  18 frontend unit-test files, 70 browser tests, frontend build, lint and format.
  Browser IPC and private notification services do not establish desktop acceptance.
- The normal Tauri Debian package omitted Homepage, causing the production startup
  resolver to report Unknown. The new normal-suite regression builds real Debian
  control metadata from bundle configuration, registers that control record in a
  fixture database, and invokes production startup resolution with real dpkg-query
  in a subprocess. It fails without Homepage and passes with the fix. The actual
  corrected Tauri package also contains the required field.
- The focused fix passed formatting, Clippy, all 181 workspace tests and five
  packaging tests. Nine website guide and two build-metadata tests passed after
  generating required local website build data; generated-page consistency passed.
- Existing production orchestration tests cover delay, bounded retries, offline
  recovery, wake, stale actions, policy generations, deduplication and persistence.
  Native sleep/wake and restart results must remain separate.

### Agent-observed native results

Active local Ubuntu GNOME 50.1 Wayland session; uname reports aarch64. WebKitGTK
4.1 and Ayatana AppIndicator libraries are available. The real GNOME notification
service advertises actions and persistence. A tray host was registered. The real
acceptance tray menu was subsequently exercised through its D-Bus menu events;
physical panel click delivery remains a separate visual check.
The tray watcher was intermittently unavailable after later relaunches; those
trials used second-instance activation, and no physical tray-click acceptance
is inferred. GNOME uses a 24-hour clock. Global notification/security settings were unchanged.
Computer-use/internal-browser tools were unavailable. Native GTK/WebKitGTK controls
were inspected and activated through desktop accessibility instead.

| Check | Result and coverage limit |
| --- | --- |
| Normal direct Debian build | Optimized 1.8.2 executable is AArch64; package is arm64 and contains Debian provenance. No demo/updater-acceptance features. Original and corrected packages were built; neither replaced a system installation. |
| Isolated acceptance app | Separate package, identifier, single-instance bus name, desktop launcher, preferences and data; compiled version 1.7.0. Overrides remained outside Git worktrees. The local package was registered in a private dpkg root and its query scoped to that real database. This does not establish host-system installed provenance. |
| Edition/version | Before fix: Unknown or custom build. After fix: native Updates shows Debian package and compiled version 1.7.0. |
| Architecture | Executable, package and persisted resolver target agree on ARM64. Updates has no visible architecture row; the requested display check is not met. |
| Startup delay | No attempt/state file at 28 seconds; first persisted attempt at 30 seconds, native notification submission at approximately 31 seconds. Settings was hidden on Devices. |
| Public release policies | Native Stable only discovers 1.8.0; activating Include prereleases in the real GTK popup discovers 1.8.2. Returning to Stable restores 1.8.0. Policy, successful-check time, compatible target and notification history were persisted. |
| Submission/source lifetime | Real notice uses the acceptance app name and Open Settings action. Its sender remained connected more than a minute afterward. This does not prove visible delivery, retained notification-list presentation or activation. |
| Manual rediscovery | Completed manual checks and returning to Stable caused no additional notice: exactly two real submissions, one per offered version. A click while checking was rejected by the disabled control. Full native tray Quit/relaunch preserved both notification-history entries without another submission. |
| Restart and tray | Real native tray Open settings reopened Devices; Check for updates opened Updates. Full tray Quit/relaunch restored the stable offer, policy, automatic-check and notification preferences, successful-check time and dedup history. Connected status returned. Native menu events were used, not physical panel clicks. |
| Test-app notification suppression | GNOME registered a distinct acceptance desktop identity. With only that app's OS notifications disabled, a native manual check completed and both release/download controls remained available. The original enabled setting was restored; no global setting changed. |
| Release/download controls | Native Open release and Download update invoked the configured Chrome handler and the app reported success. Browser rendering/address and installer bytes were not independently verified. No downloaded installer was executed. |
| Offline/retry | After seeding only the isolated last-success time older than 24 hours, an unavailable process-local HTTPS proxy caused a real automatic failure after the 30-second gate. The first retry occurred exactly 60 seconds after that attempt. Restart preserved two failures and passed its startup boundary without bypassing the five-minute next-attempt guard. Removing the process-local proxy and checking manually restored the actionable stable offer, cleared the failure count and caused no duplicate notification. Full five-/thirty-minute and exhausted one-day waits and actual sleep/wake remain unperformed. |
| Timestamp | Native Updates rendered local regional time using GNOME's 24-hour preference. Process-only native relaunches matched LC_ALL=Portuguese over conflicting US values, then LC_TIME=British English with empty LC_ALL, then LANG=US English with both higher-priority variables empty. All three matched the exact persisted timestamp rendered with GNOME's 24-hour override; no global locale/clock setting changed. |
| Physical speaker | A discovered speaker remained Connected during public-release and offline interactions. A small real local output change propagated to the speaker; restoring exact saved output channel values restored the prior speaker/output readings. External speaker-to-local and mute round trips remain outstanding. |

### User-confirmed native results

The user confirmed that activating the notification opens the application's
Settings on Updates. The test had been left hidden on Devices. This establishes
user-confirmed delivery and activation/routing for the notice they activated;
the report does not specify the notice version or separately confirm notification
list retention, application branding, every supported action or desktop suppression.

### Remaining native sequence

1. Separately confirm visible application branding and retained notification-list
   presentation. User-confirmed activation/routing, native menu-event routing and
   full-process restart persistence are recorded above; physical panel clicks and
   every alternate notification action are not independently confirmed.
2. Inspect the default browser's exact rendered-offer release page and compatible
   official Debian ARM64 download. Never install it. Change policy/offer during
   an action; verify native stale rejection and usable Check again. Existing
   production orchestration/browser regressions cover stale action behavior.
3. Complete the full native offline retry/wake sequence, including five-minute,
   thirty-minute and exhausted one-day waits across restart. Use application-scoped
   transport isolation or user assistance; no global network/security change is
   authorized. A fresh successful check intentionally suppresses automatic retry
   after an unrelated manual failure until it is due; due trials must start with
   an isolated last-success timestamp older than 24 hours.
4. Verify external speaker-to-local volume and both mute directions, restoring
   initial state. Native local-to-speaker volume and exact restoration are recorded
   above; full bidirectional hardware acceptance is not inferred.

Website review: Updates now explains manual recovery for an older official Debian
package reported as unknown. No website was published. Broader #159/#161/#162/#163/
#178 native acceptance remains open.

## macOS native acceptance follow-up, 2026-10-12

The isolated ARM64 acceptance bundle uses the production notification runtime with an
older compiled version (1.7.0), a separate application identity and Settings
visible at startup. It queries actual public GitHub Releases and uses the real
native notification and default-browser adapters. No demo, injected release
transport or self-update acceptance feature is enabled. The production workspace
version is unchanged. The installed application is not replaced.

The prior hidden-window inspection timeout was avoided by making Settings visible
in this acceptance bundle's build configuration. This is an acceptance setup
change, not a production startup change. A linker-only executable signature did
not bind the bundle identity and notification authorization returned an error.
Ad-hoc signing the complete isolated bundle with its own identity and relaunching
allowed macOS authorization. This does not establish Developer ID, notarization,
Gatekeeper installation or App Store receipt acceptance.

| Native check | Result |
| --- | --- |
| Settings inspection | Passed with visible-window acceptance configuration |
| Automatic startup delay | Fresh isolated state: first persisted attempt observed 30.1 seconds after the native process appeared; actual public check succeeded |
| Installed edition/version and application architecture | Direct macOS and compiled 1.7.0 displayed; ARM64 executable verified |
| Stable discovery | Actual public release 1.8.0 offered |
| Include prereleases | Policy change cleared the previous offer, checked again and offered actual public prerelease 1.8.2 |
| Open release | Native action opened the exact offered 1.8.0 GitHub release page in the system default browser |
| Download update | Native action opened a browser download; the downloaded macOS DMG matched the published 1.8.0 asset digest; no installation or execution |
| OS notification denial | Explicitly disabled only the acceptance app in macOS notification settings; manual discovery still returned an actionable 1.8.2 offer; restored permission afterward |
| Notification authorization/delivery | macOS granted authorization, accepted the request and delivered it to Notification Center; Focus silenced the banner. OS delivery diagnostics do not establish visible presentation or activation |
| Later | Disabled the current prompt while preserving both release actions |
| Full restart | Restored Include prereleases, cached 1.8.2 offer and enabled notification preference; persisted notified-version identities retained |
| Native notification deduplication | Fresh startup, repeated manual check and full process restart produced one successful native submission for the same stable version |
| Visible Notification Center notice and activation | Passed with user assistance: Settings was changed to Devices and hidden; a fresh 1.8.2 notice was submitted; the user confirmed selecting the test notice reopened Updates. The process had exited before post-action capture, so the final activation outcome is user-confirmed rather than agent-captured. Focus silenced the transient banner |
| Tray menu and reopening Settings | Passed with user assistance: native watcher captured Open settings, Check for updates, Diagnostics and Quit; user confirmed both Settings actions worked, and subsequent native inspection verified Updates was visible |

The browser download completed before cancellation was possible; it remains an
inert downloaded file. Browser inspection of internal download pages is blocked
by tool policy, so verification used the downloaded file's provenance and digest.
No system-wide notification or screen-sharing setting was changed. The
user-authorized AppleScript fallback required the user to complete macOS
permission prompts. It can identify the isolated tray item, but the tray library's
accessibility press action does not present its mouse-driven menu. Opening that
menu therefore requires a physical click before accessibility inspection can
continue. Notification inspection must remain limited to this acceptance app;
unrelated notification contents are outside the acceptance scope.
Physical speaker synchronization, sleep/wake, installed Store editions and native
Windows/Linux acceptance remain unverified. Required cross-platform acceptance
still prevents closure of #161, #162, #163 and #178.

### Regional timestamp and default-height follow-up

The bare WebView date formatter used US month/day ordering and AM/PM despite the
desktop's Portugal region override and 24-hour clock. Production startup browser
regressions reproduced both the regional-order and clock mismatch before the fix.
Updates now reads the desktop format locale and clock preference at startup and
on focus refresh. The adapter translates macOS's region override into an explicit
locale region because JavaScript Intl ignores the `rg` extension. Windows reads
the user format locale; Linux follows LC_ALL, LC_TIME and LANG precedence.
Missing native preferences fall back to the WebView locale without blocking
Settings. Stored timestamps and update freshness are unchanged.
An unrepresentable persisted timestamp displays Unavailable without preventing
manual recovery. The production focus-refresh/recheck regression failed before
the formatter's range guard and passed afterward.

The macOS default height is 780 logical points, matching the user's measured
740-by-780 Settings window. Width stays fixed at 740 and vertical resizing remains
available. The normal browser suite verifies the configured default and schedule
layout. A separately identified, ad-hoc-signed native bundle built at the unchanged
production version 1.8.2 copied the production window configuration with only
visibility enabled. Its first window measured 740 by 780, and an actual public
manual check rendered day/month/year and 24-hour time in the macOS WebView.
The newer installed version remained up to date against the older stable release,
with no downgrade offer or direct download action. No installed app was replaced.

## Notification readiness follow-up, 2026-10-11

Current `develop` already supplies installed-distribution resolution, anonymous
GitHub discovery, Store delegation, notification adapters, policy generation
guards and manual installer/release links. This follow-up addresses the remaining
reproducible gaps rather than replacing those implementations. Self-update work
and historical catalog delivery are excluded.

### Automated regressions

Each reported failure below was reproduced before its fix and passed afterward:

- Production startup orchestration: a wake during the injected startup timer
  caused a request before thirty seconds. Wake now shares the startup gate.
  The same scheduler test runs through exhausted retries and verifies no new cycle.
- Production wake/check orchestration and restart: wake bypassed five-minute and
  longer backoff. A target-scoped persisted failure count now governs all automatic
  triggers, with one-, five- and thirty-minute retries followed by daily checks.
  Manual recovery remains usable. Success and policy/source changes reset the budget.
  A separate restarted production-worker regression covers one and two persisted
  failures. It reproduced extra delays from the worker's independent retry loop;
  the worker now polls the shared due state once per minute, without adding another
  backoff sequence. Both restarted cases retry at the persisted five-/thirty-minute
  boundary in the injected timer test. Native polling can add up to one minute.
- Production service restart: Stable restored a cached action pointing at another
  release or the obsolete guide. Both policies now require the exact release page;
  a rejected cache invalidates freshness as well as the action.
- Production policy/check orchestration: failure to persist the attempted check
  after a policy change left Checking indefinitely. It now returns Unavailable
  without a request and permits a successful explicit retry after storage recovers.
- Runtime resolver and startup resolver: foreign-platform package metadata and
  unsupported application architectures were enrolled. Foreign metadata now yields
  unknown; direct macOS Intel and unknown architectures cannot check or select policy.
- Production frontend: a rejected policy write before backend generation advance
  left Check for updates permanently Checking. The UI now rereads backend identity;
  the next check restores its saved policy and actionable offer.
- Production status formatter: a manual refresh failure with an existing offer
  hid its error. It now shows the last-known offer, failure and retry guidance.

Normal workspace CI runs the Rust regressions; normal frontend CI runs the
formatter and browser regression. Shared existing tests continue to cover release
ordering, exact assets, no downgrades, obsolete responses, duplicate opening,
notification deduplication, permission denial and Store exclusion. Injected clocks,
transports, notification sinks and browser IPC do not establish native OS behavior.

### Verification boundaries

| Check | Evidence / remaining limitation |
| --- | --- |
| Rust formatting, strict workspace Clippy and workspace tests | Passed locally |
| Frontend formatting, lint, unit tests, typecheck/build and browser suite | Passed locally; sample-data policy failure and explicit retry also inspected in the local browser |
| Website, release/package fixtures and macOS packaging configuration | Passed locally; generated website metadata is a prerequisite |
| Real macOS ARM64 bundle | Unsigned optimized bundle built; bundled version and direct-edition metadata verified; isolated process launched and was stopped after inspection failed |
| Native macOS Settings, tray, policy/restart and wake acceptance for this follow-up | Unavailable: native UI control timed out on the isolated tray-only app; no new UI acceptance claimed |
| Native newer offer, notification permission/delivery/activation and both default-browser actions | Outstanding; mocked orchestration and browser IPC do not establish delivery or native opening |
| Signed/notarized direct macOS and Mac App Store receipt/Store action | Unavailable accepted installed candidates; unsigned metadata does not prove signed provenance or Store acceptance |
| Windows x64/ARM64 direct and Microsoft Store | Unavailable Windows desktop and installed candidates for this run |
| Debian x64/ARM64 | Unavailable Linux desktop and installed candidates for this run |
| Real speaker synchronization during native update interactions | Not exercised; no real speaker selected in the isolated acceptance app |

The isolated bundle uses a separate application identity and does not replace the
installed app. It does not run the native self-update acceptance feature. Existing
native results elsewhere in this matrix remain historical evidence, not verification
of this follow-up. Release publication, installation and Store approval are separate.

### Manual reproduction still required

1. On each available recognized installed direct edition, start with automatic
   checks enabled, wake before thirty seconds and confirm no early request. After
   the delay, verify a single check and no interruption of speaker synchronization.
2. With discovery offline, verify three delayed retries and daily cooldown. Wake
   and restart during each delay; neither may issue an early request. Use Check
   for updates after restoring connectivity and verify successful recovery.
3. Use an older recognized app and a newer compatible public release. Deny native
   notification permission, check manually and verify the in-app offer remains
   usable. Enable permission deliberately, obtain a new eligible notice, activate
   it and verify current Updates state. Test Later and full restart deduplication.
4. Verify Download update opens the exact official installer for the offered
   version/edition/application architecture and Open release opens that release's
   page. Cancel any browser download. Expire or change the rendered offer before
   activation; rejection must refresh status and leave Check for updates usable.
   A failed browser opening must remain retryable. No app-managed install occurs.
5. Repeat rapid policy changes with a request pending and automatic checks off.
   Verify old responses/actions cannot restore another policy's offer. Simulate a
   preference-storage failure, recover storage and check again without reopening
   Settings. Verify manual errors alongside retained offers.
6. For both Store editions, follow the existing Store acceptance steps below:
   no direct discovery, channel selector or release action on startup, wake,
   manual tray interaction or restart; verify the native Store destination.

### Issue acceptance

None of #161, #162, #163 or #178 qualifies for closure on this evidence. #161 still
needs signed/installed provenance and available platform acceptance; #162 needs
native startup/wake/restart acceptance; #163 needs native tray, notifications and
browser/Store actions; #178 needs installed cross-platform policy acceptance.
Implementation and automated checks are review-ready while these native checks
remain explicitly outstanding. Epic #159 remains open; #212 is unchanged.

## Notify and browser download acceptance

Browser regressions exercise a native update-status event while an active keyboard
slider gesture defers the production render path. Download submits the displayed
offer, and ending the gesture allows the newer status to render. A second regression
disables automatic checks, advances the clock beyond one day, rejects the download,
returns a stale refreshed offer and verifies both actions disappear until an explicit
successful check. Both regressions failed before the fixes and pass afterward.
Event delivery and command responses are simulated; native browser opening remains
subject to the packaged acceptance below.

Download update and Open release share one action row, with Open release on the
right. Browser coverage checks their relative layout and that Open release invokes
the existing guarded opener with the exact selected GitHub release page.

Shared service tests cover newest stable/preview selection, exact macOS ARM64,
Windows x64/ARM64 and Debian x64/ARM64 installer URLs, notification deduplication,
Later, restart restoration, stale offers, duplicate clicks and policy-generation
invalidation. Missing or foreign package metadata cannot produce a download.
The download command accepts version/generation only and reuses the release-page
claim gate. Browser tests cover the in-app notice, explicit download IPC,
manual-install guidance, Later retaining the download, channel-change clearing,
and Store exclusion. Browser IPC is simulated and opens no actual download.

Native follow-up: use an older recognized installed build containing this change
with a newer published compatible package. Check both release policies; activate
a native update notification and confirm Updates opens. Deny notification permission
and confirm the sidebar notice remains available. Click Download update and verify
the default browser receives the exact edition/architecture/version installer.
Cancel the browser download and verify synchronization remains active. Test the
release-page fallback, Later, restart, expired offers and rapid channel switches.
Repeat for macOS, Windows and Debian; verify Store builds offer only their Store.
The application must never quit or install the downloaded package automatically.
OS notification presentation, browser download handling and package installation
are separate native acceptance, not established by mocked IPC or service tests.

Local validation for this change: workspace formatting, strict Clippy and workspace
tests passed; frontend unit tests, typecheck/build, lint/format and browser tests
passed. Website build metadata was generated locally and all website tests passed.
The macOS-styled browser preview was inspected with sample data. A separate sidebar
notice initially overflowed short Windows windows; the existing viewport regression
caught it. The notice now fits inside the existing Updates navigation button.
Packaged OS notification and browser-download acceptance remains outstanding.

## Phase-one update catalog recovery

- Automated production-orchestration coverage: `UpdateService::new` revalidates
  persisted offers on startup, removing offers equal to/older than the installed
  version, malformed versions/actions, wrong distribution targets, and legacy
  cache entries without target identity. It preserves valid newer offers and the
  last successful check while offline; it makes no request and does not bypass
  the 24-hour freshness interval.
- Shared JSON fixtures under `tests/fixtures/update-catalog` are exercised by the
  Rust consumer, site validator, and publication preparation tests. They cover
  additive catalog/entry/action metadata, missing required fields, unsupported
  actions, duplicate object keys, and duplicate targets.
- Native acceptance (not available in this environment): install an older signed
  package, obtain a newer offer, install that update manually, disconnect the
  network, and restart. Confirm the former offer is absent, the last successful
  check is retained, and no browser opens. Repeat after changing edition/channel/
  platform/architecture or restoring a legacy cache file; confirm the offer is
  discarded. Restore connectivity and confirm a valid newer offer remains
  discoverable. No live catalog entry is published by these checks.

## Linux ARM64 build

Local validation (2026-09-26): Ubuntu 26.04 ARM64, Rust 1.98.1, Node.js
24.21.0 LTS and pnpm 12.6.0 passed the standalone debug Tauri build, ELF
architecture and linked-library checks, Rust formatting, workspace Clippy and
tests, UI demo Rust tests, and frontend build, tests, lint and formatting.
Graphical and physical-device scenarios below remain manual verification.

Automated coverage: the Branch desktop check workflow builds on native
`ubuntu-24.04-arm`, runs frontend and Rust checks, verifies the executable's ELF
machine is AArch64, and uploads an artifact with the architecture in its name.
PR Rust quality checks run workspace and UI demo tests on the same architecture.
Workflow configuration alone is not evidence of a successful build; confirm the
ARM64 job passes before treating an artifact as verified.

Manual verification on an ARM64 Ubuntu desktop or VM:

1. Follow the native build commands in [development](development.md#linux-arm64).
2. Confirm `file` and `readelf -h` identify the executable as AArch64.
3. Start the normal app in a graphical session. Open Settings from the tray,
   select a local output and Sonos speaker, save, quit, and relaunch.
4. Verify saved selections, volume/mute synchronization, tray controls, and
   Night schedule interactions using the existing scenarios below.
5. Build again with `--debug --features ui-demo`, launch without a physical
   speaker, and repeat the UI demo scenarios below, including saved startup.
6. If testing a Debian package, confirm `dpkg-deb -f <package.deb> Architecture`
   reports `arm64`, install it, and repeat the desktop checks.

Coverage limits: CI compilation and automated tests do not verify a graphical
session, tray integration, audio service access, physical Sonos hardware, or
package installation. Building on Ubuntu 24.04 does not establish compatibility
with older distributions. Windows ARM64 and macOS builds are separate targets.

## Windows 11 settings presentation

- Automated: the normal frontend suite validates platform selection, native
  window identity, resize bounds, tray-first startup, and retained Windows chrome.
- Automated browser tests run the production renderer through the isolated preview:
  all seven pages at default/minimum size in light/dark mode, visible sidebar footer,
  card nesting, keyboard switch/select/slider changes across rerenders, forced colors,
  reduced motion, visible focus, and macOS/Linux presentation isolation.
- Regression mutation verified: removing the compact-height rules makes the
  minimum-size browser test fail because the speaker footer extends below the
  window. Restoring the rules makes the same test pass.
- Visual checks: launch `cargo tauri dev`, open Settings from the tray, and visit
  Devices, Speaker, Volume, General, Diagnostics, and About. Check the 960-by-760
  default and 760-by-460 minimum content sizes. Confirm all sidebar entries and
  the selected speaker remain reachable, cards scroll vertically, and long
  output names and diagnostics values do not create horizontal overflow.
- Repeat with light/dark appearance, increased contrast, reduced motion, and
  keyboard navigation. Switches must toggle with Space; selectors and sliders
  retain keyboard operation and visible focus. Use the isolated preview for
  interaction tests that should not change physical speaker settings.
- Development verification: Windows native light-mode window and isolated browser
  previews are checked locally. CI covers configuration and shared interaction
  logic, not native rendering, system contrast themes, or physical Sonos hardware.

Run this matrix for every release candidate on a private local network with one
supported Sonos speaker and one physical output device per operating system.
Complete this matrix before treating a release as ready for general use. The
macOS direct-download package is Developer ID signed and notarized. The Mac App
Store package is Apple Distribution signed with an embedded provisioning
profile. The Windows installer is currently unsigned.
Record the operating-system version, Sonos firmware version, speaker model, and
result in the release issue. Do not record device serial numbers, LAN addresses,
or diagnostic payloads.

## Shared Sonos checks

| Check | Expected result |
| --- | --- |
| Platform settings presentation | On each OS, check all six settings sections at default and minimum window heights, light/dark appearance, increased contrast, keyboard navigation, disabled controls, and long device names. Confirm the matching platform theme and no clipped controls. |
| Fresh-install settings save | With no saved configuration and Start at login off, choose a speaker and output and change a volume option. Confirm saving and reconnecting work, then relaunch and verify persistence without toggling Start at login. |
| Speaker control freshness | Change Speech Enhancement in another controller, then focus Settings or switch sections and verify the new state. Enable and disable from this app and verify authoritative state after refresh. Open the tray after hovering its icon and check matching controls. |
| Discovery and selection | Discovery lists the selected speaker by friendly name and stable UDN. Saving selection connects without exposing an address to the frontend. |
| Cached-address reconnect | Restart the app with network unchanged. The selected UDN is resolved through its cached local description URL before SSDP is used. |
| Sonos-originated volume change | A physical Sonos volume change updates local output after Sonos confirmation. |
| Local-originated volume change | A local volume change is coalesced, capped, reaches Sonos, and returns to `Synchronized` only after confirmation. |
| Mute synchronization | Mute is sent immediately when enabled; disabling mute synchronization leaves the other endpoint unchanged. |
| GENA lifecycle | Confirm a callback event, renewal before expiry, and status recovery from `Subscription degraded`. |
| Polling fallback | Temporarily block callback delivery. Confirm `Polling fallback` and recovery to event-driven synchronization after delivery resumes. |
| Reconnect and shutdown | Disconnect/reconnect the speaker network, then quit. Confirm reconnect backoff, no stale status update, and best-effort unsubscribe. |

## Windows checks

| Check | Expected result |
| --- | --- |
| Default output replacement | Change the default multimedia render endpoint. The adapter detaches, reattaches, and resumes synchronization. |
| Fixed output selection | Select a fixed endpoint and confirm default-device changes do not move synchronization. |
| Application write suppression | Sonos-confirmed local writes do not trigger a second Sonos command. |
| Device failure | Disconnect or disable the endpoint. The tray reports `Local audio unavailable` and recovers when available. |

## macOS checks

| Check | Expected result |
| --- | --- |
| First left-click after startup | Fully quit and relaunch with a selected speaker. After the initial speaker read completes, left-click the tray before any right-click. All supported Night sound, Loudness, Status light, and Speech enhancement controls appear with correct values. The automated startup test covers the refresh trigger and control mapping; this check covers native menu presentation and real device responses. |
| Bundle signature | `codesign --verify --deep --strict --verbose=4` succeeds for the downloaded app bundle and reports the expected Developer ID identity. |
| Notarization ticket | `xcrun stapler validate` succeeds for the downloaded app bundle. |
| Gatekeeper assessment | `spctl --assess --type execute --verbose=4` accepts the downloaded app bundle. |
| Sandbox entitlements | The signed app reports App Sandbox plus incoming and outgoing network entitlements, with no unrelated sandbox entitlement. |
| App Store profile | The App Store build contains `Contents/embedded.provisionprofile`; its App ID matches the bundle identifier and its entitlements authorize App Sandbox. |
| Clean-account launch | On a clean macOS account, install and launch each distribution separately. Confirm there are no sandbox denials affecting discovery, control, callbacks, reconnection, polling, Core Audio, tray operation, login launch, settings, diagnostics, or uninstall. |
| Default output replacement | Change the default output device and confirm safe listener replacement and recovery. |
| Master/channel volume | Test a device with master volume and, where available, a channel-only device. Both apply the expected local value. |
| Expected-write suppression | Sonos-confirmed local writes within configured tolerance do not produce a second Sonos command. |
| Unsupported device | A device without software volume reports `Unsupported local device` clearly. |

## Release decision

All required rows must pass on Windows and macOS. Document an exception in the
release issue with its device class, user impact, mitigation, and a follow-up
issue before declaring a release candidate ready.

### Speaker capability and push regression checks

- Automated: programmable local HTTP speaker fixtures exercise successful off/zero
  reads, explicit unsupported faults, timeout and malformed-reply recovery,
  independent feature failures, model-specific Speech Enhancement, advertised
  service URLs, and switching between speakers without sharing capabilities.
- Automated: real NOTIFY callbacks followed by SOAP reads confirm an external
  Speech Enhancement change and preserve capabilities omitted from the event.
  Frontend mock views test the same updater used on render and push refresh.
- Regression mutation: treating temporary read failures as unsupported makes the
  recovery test fail; restoring the availability classifier makes it pass.
- Manual (pending): leave Speaker settings open, toggle Speech Enhancement in an
  external controller, and confirm the displayed value updates without navigation;
  repeat off/on and check the tray. Disconnect/reconnect the speaker and verify
  controls recover. Repeat on legacy and Ultra soundbars when available. Mocks do
  not verify real firmware behavior, native menu timing, or network reachability.

### Slider and live telemetry regressions

- Automated shared production gesture binding with mocked input events: pointer
  drag/pause/release, keyboard repeat/release, cancellation, accessibility changes,
  and exactly one final commit. Readback of both echoes and external changes must
  produce zero additional writes. Rapid writes serialize and recover after failure.
- Automated telemetry delivery: a push updates immediately and supersedes an older
  pending snapshot read. Partial volume/mute notifications request fresh reads.
- Mutation checks: committing on change while held, or accepting stale snapshot
  reads, each makes its corresponding regression test fail.
- Manual: drag and hold Bass/Treble/maximum volume through a backup refresh, then
  release; confirm no jump during drag and only the final value applies. Change
  volume externally with Diagnostics open and check prompt updates. Native drag
  timing and physical notification latency are not simulated by the mock suite.

## Global Night Mode schedule

Automated coverage exercises calendar boundaries, DST, week wrapping, read/write
confirmation, external-off restoration, selected-speaker rebinding, disabled/no-target
behavior, manual-off rejection, retries and notification intent. Browser tests use
the production editor through the isolated preview; they do not touch real speakers.

Manual checks for the local candidate (not yet completed on physical hardware):

1. Select a compatible speaker. Open the Night schedule sidebar item. Verify the grid is absent from Speaker. Paint a block containing the current time, save,
   and enable. Confirm Night Mode on and the locked Settings/tray explanation.
   Disable it from another controller; it should restore within the backup-read
   interval plus network latency. Volume synchronization must continue.
2. Disable scheduling: Night Mode stays unchanged and manual off succeeds. Re-enable
   outside a selected block, manually turn on, and refresh Settings: it stays on.
3. Cross a start/end boundary. Confirm one on/off application and, with the matching notification
   mode and OS permission, one native notification after confirmation. Consecutive
   selected cells must not notify. Try with Settings open and closed.
4. Deny notifications, then enable them in system settings. Confirm clear guidance,
   working synchronization, and subsequent delivery without a background permission
   prompt. Check OS Do Not Disturb suppression. Windows requires an installed app;
   development-shell notification branding is not representative.
5. While selected, disconnect/reconnect the speaker and sleep/wake across a boundary.
   Confirm the current expected value is applied without replayed transitions or
   notifications. Repeat with volume fallback polling disabled and audio unavailable.
6. Switch between compatible, unsupported, and unavailable speakers while writes
   are pending. Only the backend's current selection may receive new commands;
   switching sends no cleanup commands to the former speaker. The global grid stays.
7. Verify light/dark presentation and keyboard painting on each desktop OS. Scroll
   the grid while a draft is dirty and allow background refreshes: preserve cells,
   focus, and scroll. Save/Cancel must not alter another speaker's configuration.

Coverage limits: native wake delivery, OS permission prompts/toast presentation,
physical speaker support, and network timing remain manual checks. Linux without
logind uses the clock-discontinuity fallback and cannot guarantee immediate native
wake delivery. Native notification display is controlled by the OS.

8. On Night schedule, confirm there is no repeated selected-speaker label. Leave recurring
   scheduling disabled, select the current block and Save: Night Mode turns on.
   Save unchanged again: no notification and no redundant Sonos write. Clear the current block and Save: Night Mode turns off. Permission denial
   must not prevent application, and failed confirmation must not announce success.

9. Open the native tray menu with a compatible speaker selected. Verify Night schedule is immediately above Night sound and its checkmark reflects whether scheduling is enabled and no editor shortcut remains. Toggle
   it on and verify the saved schedule takes effect, then uncheck Night schedule and verify Night Mode stays unchanged and manual off is available.
   Repeat disabling with the speaker unavailable. Native menu placement and click
   delivery need this local check; CI covers the menu model and shared command policy.

10. On macOS, launch the app, open the tray immediately, hover repeatedly, then
    click the schedule toggle and Night sound while background speaker reads finish.
    Verify the process stays running and the controls update in place. Repeat after
    speaker loss/recovery. CI covers the shared menu-diff sequence; native Cocoa
    action-target lifetime and menu tracking require this packaged-app check.

11. In the schedule form, verify On start/On end/On start and end/Never at both boundaries and
    with Save. Confirm Portuguese locale uses 24-hour labels and US English uses
    AM/PM, including midnight tooltips. Hover a grid cell and verify the tooltip
    appears promptly and disappears on leaving or painting.
    On Windows, repeat in light and dark modes: hover a middle-row cell so the
    tooltip overlaps the grid and verify no cells show through its background.
    CI exercises the production renderer's hover sequence and checks an opaque
    computed background in both modes; native WebView rendering remains manual.

12. With macOS language English (US), region Portugal and a 24-hour clock, verify
    the schedule shows 13:00 rather than 01:00 PM. Change the system clock format,
    refocus Settings, and verify labels/tooltips update without losing grid edits.
    CI covers a US WebView locale with a native 24-hour override at startup.

### Windows native notification delivery

Windows delivery verification must distinguish an accepted `Show` request from a
visible notification. For an unpackaged normal release, trigger a configured state
transition and verify its entry in Windows Notification Center, then click it to
open Settings. Close the app and click a retained entry to verify cold activation.
Repeat after rebuilding at a different location and with the installed build.
Do not disturb may suppress banners; it must not be used to explain missing entries
without checking Notification Center. In Parallels, compare with another Windows
app and record whether the VM is in Coherence or desktop mode. API success or broker
history alone is insufficient evidence of visible delivery.

Windows CI covers sender/COM launch registration before permission and delivery,
native class-factory activation, and shortcut creation/repair with both shell identity
properties read back from disk. Actual shell rendering, retained entries,
and Parallels presentation require the manual checks above.

### Windows and Linux branch trial

Use `feat/night-mode-schedule` before opening a PR. The Branch desktop check
workflow builds and tests on Windows and Linux and uploads an unsigned debug
executable for each platform. Windows requires the WebView2 runtime; Linux needs
GTK3, WebKitGTK 4.1, and an AppIndicator implementation. Native notifications may
require an installed/packaged app identity, so the standalone executable does not
replace packaged-app notification validation.

Run `pnpm --dir ui install --frozen-lockfile` and
`pnpm dlx @tauri-apps/cli@2 dev` from a local checkout for a source trial.
Verify rectangular add/clear gestures, the checked tray schedule control, selected
speaker changes, wake/recovery and all four notification modes. Windows clock
format comes from the user's regional time format. Linux honors GNOME's explicit
clock format when available, otherwise LC_TIME; other desktop-specific overrides
remain dependent on that desktop's locale configuration. No AM/PM preview override
is enabled in branch builds.

### Night schedule notification dropdown sizing

The macOS Settings window opens at 740 by 780 points. Check Night schedule at
that default size for unnecessary vertical scrolling; horizontal resizing must
remain disabled. Browser coverage also checks the page with save feedback shown.

On macOS, open Settings → Night schedule and select On start, then On end.
After each immediate save, verify the complete selected text remains visible
beside the dropdown arrow. Leave and reopen Settings to check the restored value;
repeat at the minimum window width. The browser regression selects all four modes
through the production form, waits for the save rerender, and checks the sizing
label and rendered text width. It fails before the mount-order fix. Browser
coverage does not establish native WebView popup rendering; repeat this check in
the packaged macOS app before release.

## UI demo builds

Autostart isolation regression: the normal Rust suite builds normal and demo
mock applications through the shared startup identity configuration and checks
the package names consumed by the autostart plugin remain distinct. This test
fails with identifier-only isolation and passes with the demo package suffix.
It does not write real OS login entries. On Windows and Linux, enable Start at
login in the normal app, then enable and disable it in the demo. Confirm the
normal registry Run entry or autostart desktop file is unchanged and still
launches the normal executable after signing in again.

The Windows presentation browser test uses native select change events for
portable save/rerender coverage, retaining keyboard checks for switches and
sliders. Native dropdown popup keyboard behavior must be checked on Windows:
focus Follow, choose an output by keyboard, and verify it survives navigation.

Build without flags and confirm there is no demo label. Build with `--debug
--features ui-demo`, start without a speaker, and verify Settings opens with
Living Room (simulated). Check normal tray controls, speaker settings, local
output selection, volume/mute synchronization, diagnostics/export and reset.
Demo saved settings/logs are separate; no real Sonos devices are discovered or
contacted. Local audio and OS services operate normally.

Regression sequence for Windows Night Sound: start a fresh demo, open Night
schedule, select the current day's current half-hour cell and Save schedule.
With recurrence disabled, turn Night sound off on Speaker. Enable schedule and
return to Speaker: Night sound becomes on, its switch is disabled and the message
explains that scheduling must be disabled first. Try the tray Night sound action
as well. Disable the schedule: Night sound stays on but manual off works. Save
an empty schedule and enable: manual on/off is available outside active periods.
Repeat after restarting with an enabled active schedule, including opening Speaker
immediately before the first scheduler tick. Cross a half-hour start/end boundary
and verify on enforcement, one-time off at exit, and the selected notification mode.

With Loudness initially on, enable **Disable loudness during night schedule** and enter
an active block. Confirm Loudness turns off, Settings and tray reject manual enable,
and Night Mode remains scheduled. Exit the block and confirm Loudness returns on.
Repeat with Loudness initially off and confirm it remains off after exit. Restart
during the active block and confirm restoration still occurs afterward. Disable the
option and then the schedule during separate active runs; each must restore only a
bridge-owned change. Select another speaker while restoration ownership exists and
confirm the marker is not applied to that speaker. Simulate unsupported and
temporarily unavailable Loudness reads and confirm Night Mode scheduling continues.

Restart: demo app settings persist and the real runtime reconciles fresh simulated
speaker state. Repeat with `ui-windows`, `ui-macos`, and `ui-ubuntu`; native window
constraints and chrome remain host-specific. Check keyboard navigation and resizing
at default/minimum sizes and across display scaling settings.

Automated routing tests cover the delayed startup handshake and native commands
in both normal and demo builds (the old desktop mock routing fails these tests).
Native tests use actual SOAP/GENA clients and production scheduler/command entry
points to cover enabling, startup timing, enforcement, manual-off rejection,
disabling and outside-period control. They run in the ordinary CI test suite and
feature-enabled checks. Browser tests cover presentation only. Native WebView,
tray interaction, notification delivery, wake/time changes and physical hardware
still require target-OS checks; simulated firmware cannot establish hardware behavior.

Windows native tests require the Common Controls v6 manifest. The shell build
script supplies it to library test executables; application binaries retain the
full Tauri manifest. Without this, the test process fails before running tests.
Local Windows verification of the revised native demo: startup showed Connected
with the simulated speaker. Saving the current Saturday half-hour and enabling
scheduling made Night sound checked and disabled, with the schedule-lock message
and next transition visible. Left the active demo period enabled for UI testing.
Rust workspace/demo suites, formatting and Clippy passed; frontend unit tests,
lint/format/build and all 21 browser tests passed. Native notification delivery,
clock boundaries and restart persistence were not manually exercised in this pass.

## Schedule notification speaker names

With a speaker whose discovery name contains a Sonos Media Renderer suffix, enable
start/end notifications and save a schedule once inside and once outside its
current block. Confirm each notification uses only the human speaker name. Verify
scheduled start and end notifications likewise. Names with ordinary hyphens must
remain intact. Automated tests cover the shared production notification formatter
for all four paths and fail when raw discovery names are used. Native delivery
and banner layout still require a real notification-capable host.


## Ubuntu settings presentation

- Automated browser tests cover every page at 1080 by 800 and 1080 by 460 in
  light and dark modes, keyboard switch and slider changes, and persisted schedule
  selection. The rounded-cell regression was reproduced before the CSS fix.
- On native Ubuntu, start `ui-demo` from a closed app and compare with GNOME
  Settings: wide window, neutral sidebar, white rounded groups, row separators,
  trailing dropdowns, orange switches and white slider thumbs. Check text renders
  in Ubuntu/system sans-serif throughout, with no unexpected serif paragraphs.
- Confirm horizontal resizing is blocked. At the default height, open Night
  schedule and Save: the grid, actions and save notice must fit without scrolling.
  Resize vertically to the minimum; scroll to every setting and action. Switch pages, change a dropdown, drag a slider, and save/reopen a schedule.
  Schedule cells must stay rectangular before and after updates.
- Repeat in dark mode, with increased text scaling and keyboard-only input.
  Confirm select popups, native title bar and tray behavior in WebKitGTK.
- Browser coverage cannot establish native title-bar appearance or desktop theme
  integration. HTML controls follow Yaru styling but are not native GTK widgets.

Ubuntu window follow-up: verify width stays at 1080 while height can change.
At the 800-pixel default height, Night schedule must fit after Save without
scrolling. On Volume, the Test speaker volume button must be inset from the card
and usable with Enter. Automated browser regressions cover these cases.

## Ubuntu top-bar icon contrast

Start with Ubuntu in light application mode and the app closed. Launch the UI
demo: the top-bar glyph must be white immediately, including before connection
completes. Switch the application theme dark then light; the glyph must remain
white. In a normal build, disconnect and reconnect the selected speaker and check
the red disconnected badge appears and clears without changing glyph contrast.
The CI regression exercises the production image-selection path in this sequence
and failed before the fix. It cannot verify native AppIndicator rendering or
custom desktop panels; manually check against Ubuntu's default dark top bar.

## Linux release architectures

Release CI builds native AMD64 and ARM64 Debian packages and checks their
architecture metadata before upload. Automated release-script tests use real
Debian package fixtures and reject mismatched, missing, empty or ambiguous
installers. Alias tests require both Linux packages and check the website URLs.
After the first release, download each architecture from its website button,
check `dpkg-deb -f <package.deb> Architecture`, and install on the matching Ubuntu
machine. The ARM64 stable link is unavailable until that asset reaches a GA release.

## macOS release DMG

For direct-download signing, run the release once without the optional Developer
ID profile and once with it. Both must bundle the direct-distribution metadata,
sign successfully, pass notarization, and pass the existing artifact checks. The
profile case must also embed the profile and its application/team entitlements.
The CI distribution-packaging regression executes the production bundle command
with a recording Cargo adapter and verifies configuration, entitlement-file
availability and profile selection. It does not perform Apple signing or
notarization; those require the protected macOS release job.

After a GA release, download the DMG from the website. Verify its stapled ticket
and Gatekeeper assessment, open it, drag the app to Applications, eject the image,
and launch the installed app. Confirm Settings, tray and saved configuration work.
Repeat on a clean supported Mac to check quarantine handling. Release CI verifies
signing, notarization acceptance, stapling and image integrity; alias tests cannot
establish native installation or Apple notarization behavior.

## Reset during autosave

Change a General setting and immediately open Diagnostics and reset. Wait past
the autosave debounce, return to General, and confirm defaults remain restored
and no success notice appears. Repeat with a slow
configuration write. Browser regressions freeze the debounce clock or hold IPC
completion to exercise both sequences deterministically through the real UI.

## Linux Night schedule status consolidation

- Automated: the Linux browser suite opens Night schedule from startup, checks
  the third row below notifications, enables scheduling, saves, navigates away
  and returns. Status and error feedback must stay in that row, with no duplicate
  status below the card or confirmation below the editor. Successful saves remain
  silent; a failed save shows an error, cleared on a successful retry. The regression fails
  before the fix and passes after it; default-window fit is also checked.
- Manual: launch the normal Linux app, open Settings > Night schedule, enable
  scheduling, and save a block. Confirm the status updates in the third white row
  below notifications. Navigate away and back, then test an active period and
  an unavailable speaker. Confirm current status and errors remain in the row.
  Browser mocks cover layout and frontend orchestration, not native event delivery
  or real speaker transitions. Native checks remain to be performed.

## Wayland close button after first show

1. In an Ubuntu Wayland session, launch the normal app with Settings initially hidden.
2. Open Settings from the tray and click the native close button once, without
   resizing, maximizing, or double-clicking the title bar first.
3. Confirm Settings hides and synchronization and the tray continue running.
4. Reopen from the tray and repeat the immediate close at least three times.
5. Confirm title-bar dragging, minimize, maximize, and vertical resizing still work.

Before the dependency repair, close could ignore clicks until a resize; repeated
clicks could maximize instead. The lockfile regression fails on that dependency
and passes with the upgrade. The normal Rust suite exercises the shared close
handler through first show and reopen without resize. Native GTK/compositor input
is outside mock coverage; manual validation is pending.

## Linux schedule notification delivery

- Automated: the normal Rust suite starts a private D-Bus notification service
  and a subprocess using the production sender inside Tokio. Applied-on, applied-off,
  scheduled-start, and scheduled-end must all arrive. Before the fix all four were
  missing because the blocking plugin sender panicked inside the async runtime;
  the same regression passes with asynchronous delivery. Linux tests require
  `dbus-daemon`, installed by CI. The test never targets the desktop session bus.
- Manual: in the normal Ubuntu app, select On start and end. Save once with the
  schedule enabled and the current half-hour selected, and again with it cleared. Confirm a native banner
  only when the edit enters or leaves the enabled schedule. Repeat each save and confirm
  there is no additional notification. Then enable the
  schedule and verify an actual start and end boundary. Enabling during a selected
  period also notifies after speaker confirmation; disabling does not notify. Confirm Never suppresses both directions, On start only shows
  on notifications, and On end only shows off notifications.
- Coverage limit: the service test verifies delivery and message content, not
  GNOME banner rendering or desktop suppression. Native edit-triggered banner
  confirmation is recorded below.

The save-transition regression additionally exercises the shared application and
notification orchestration with all four preferences, recurring scheduling on
and off, and the sequence outside → enter → unchanged save → leave → unchanged
save. Only permitted entry/exit transitions with recurrence enabled reach the private
service after speaker confirmation. Disabled recurrence stays silent.

Also turn Night Mode on manually while outside the schedule, then save an edit
that includes the current half-hour. With On start selected, the entry notification
should appear even though the speaker was already on. Editing another day while
remaining inside the current period should not notify. Save with recurrence off
and confirm no notification, even if the one-shot apply changes Night Mode.

### GNOME notification source lifetime

The private-service regression also checks that repeated notifications use the
same sender and that it still owns its bus name after the production sender
returns. The previous per-send connection was closed immediately after Ubuntu
accepted delivery, causing GNOME to remove the app notification source. This
regression fails before persistent-connection delivery and passes afterward.

Manual reproduction: keep Settings open, enable the schedule and On start and
end notifications. Clear the current half-hour block and save, then select it
and save. Confirm both banners appear and remain available in Ubuntu's
notification list after the send completes. Repeat without closing Settings.
The mock service checks connection lifetime; actual GNOME presentation still
requires this native verification.

Native verification (2026-09-27): the user confirmed that both Ubuntu banners
appeared after clearing the current half-hour and saving, then selecting it and
saving again with Settings open. This verifies edit-triggered exit and entry
presentation; timed boundaries and other desktop sessions remain separate checks.

### Enabling during an active period

Automated Linux regression calls the production enable command before the worker's
first tick with a simulated speaker and private notification service. It covers
all four notification preferences, selected and unselected current-time periods,
repeated enable, and disable. It verifies speaker confirmation and exactly two
start notifications (Start and Both). The regression receives zero notifications
before the fix and passes afterward. Existing worker tests cover reconciliation.

Native check: with scheduling disabled, select/save the current half-hour, then
manually turn Night Mode off. Choose On start or On start and end and enable the
schedule from Settings; confirm Night Mode turns on and one Ubuntu banner appears.
Repeat using the tray. Repeat outside selected periods and with On end/Never;
expect no banner. Disable scheduling and confirm Night Mode stays unchanged with
no end banner. The private service cannot prove GNOME banner presentation or
desktop suppression settings.

Native verification (2026-09-27): after the enable-notification fix, the user
reported that everything was working. This confirms the reported active-period
enable notification in the normal Ubuntu app. The report does not separately
verify every preference, tray interaction, timed boundary, or first-open close
sequence listed above.

## Windows Night schedule status and notifications

Open the normal Windows app, navigate to Night schedule, enable scheduling, edit
blocks and save. The third card must contain current state, next change when
available, notification guidance and error feedback. Successful saves must show no
confirmation. The Status label must be on the left with wrapping text on the right
in the 960-by-820 default Windows window. There must be no second
status line beneath the card or notice beneath Save. Disable and re-enable the
schedule, navigate to General, save a setting and return; errors must stay visible
in the appropriate page while successful actions stay silent. Check light/dark and
minimum/default window sizes.

On a fresh Windows user profile, launch with `cargo tauri dev` without demo features.
Choose a compatible speaker, select On start and end, and save a block covering
the current time. Confirm a Speaker Volume Bridge notification, then save an empty
grid and confirm the off notification. Enable a schedule spanning the next
half-hour boundary and verify a single start/end notification at matching
boundaries. Repeat with On start, On end and Never to check filtering. Repeat
with an installed desktop build and a packaged build. With app notifications
disabled, confirm the status guidance and that scheduling still works; restore
notifications and confirm recovery. Do not disturb may send notifications directly
to Notification Center instead of showing a banner.

CI browser coverage uses the production form and mocked IPC to check initial
state, toggling, grid editing, saving, next transition, notification guidance,
failure feedback and navigation. The layout regression fails before consolidation.
Error-only notice regressions on all three platforms fail with the old save
confirmation. They wait for the production form to finish saving, then exercise
a failed save and successful retry, preserving visible errors and clearing them
after recovery. Settings autosaves are also verified to remain silent.
Rust CI exercises shared Windows notification orchestration from an unregistered
sender through the initial permission check and Save/start/end delivery, and
preserves denied/unavailable outcomes. Removing first-use preregistration fails
that regression. Existing integration tests cover schedule boundary/filter policy.

The opt-in `cargo test -p speaker-volume-bridge native_development_notification_smoke
-- --ignored --nocapture` sends a real Windows test notification and checks native
API success. It passed locally after the fix. Automated success does not prove a
visible banner, native WebView layout, hardware timing or packaged delivery;
complete the manual sequences above before release.

### Windows installer and architecture coverage

CI builds a normal NSIS installer on Windows x64 and ARM64. Packaging the custom
template with the updated Tauri bundler failed with a missing Restart Manager
macro before its include was added, and succeeded after the fix. Keep this
production packaging check in PR CI. The architecture script checks both valid
PE machine types, rejects malformed files and invokes the MSIX packaging entry
point with mismatched input to verify it fails before packaging. Local validation
on ARM64 covers actual MSIX pack/unpack; x64 packaging is verified on its CI runner.

Install the matching normal NSIS package, launch it from its installed location,
then set notifications to On start and end. Save a change that excludes the current
half-hour, and another that includes it. Confirm both speaker state changes and
that Night Mode schedule ended/started appear in Windows Notification Center.
Save again without crossing a boundary and confirm no additional notification.
Restore the original grid. Automated delivery acceptance cannot prove that the
Windows shell displayed a notification; record visible delivery separately.

Windows unpackaged sender registration includes a persistent copy of the bundled
PNG icon through `IconUri`, before the notifier is created. A regression test
asserts the display assets exist at sender creation time. On the locally installed
ARM64 NSIS build, the user confirmed notifications appear; verify the branded
icon on a new notification after updating (old notifications may keep cached art).

When launched by a packaged development host, also verify that the registered
PNG and Start menu ICO paths resolve to the actual files outside that host's
file-system redirection. The shortcut regression checks persisted icon location,
sender and activation metadata through COM after initial creation and repair.
Reinstall in place, check the Start menu icon and a fresh toast, and confirm no
desktop shortcut was created. Desktop shortcut creation remains disabled for
interactive, passive and silent NSIS installation.
The legacy WiX migration exception that could recreate a desktop shortcut was
removed as well; only Start menu shortcuts are created or repaired.

### Installing from a packaged development host

Launching NSIS directly from a packaged terminal/agent can redirect its AppData
files and uninstall registry writes into that host's private environment. Successful
installer exit and a registry read from the same host do not prove the app is
visible in Windows Installed apps. Run the installer through the existing Windows
Explorer desktop instead, preserving configuration when moving between redirected
and normal locations. Check the uninstall DisplayName through the independent
Windows registry provider, then reopen Settings > Apps > Installed apps and search
for Speaker Volume Bridge. Confirm its uninstall action is available and that no
desktop shortcut is created. This is an installation-context verification step;
the NSIS template already writes the normal uninstall metadata.

### Shortcut ownership and notification cleanup

The native shortcut regression creates a development shortcut, starts with an
installed target, then simulates another development startup and reads the actual
persisted shell link. The installed target must win both times. Windows CI also
compiles and executes the production NSIS registry-cleanup block against isolated
test keys: full uninstall removes sender and activator; update mode retains both.
The release test suite checks the cleanup remains inside the full-uninstall guard.

Manual coverage: run a normal standalone build before installing, install and
launch the installed app, run the standalone build again, and check Start still
launches the installed executable. Uninstall using Windows Installed apps and
verify both native notification registrations disappear without manual cleanup.
Repeat an in-place update and verify notification delivery remains available.
Automated tests isolate installation lookup from real machine registry state and
do not prove native shell cache refresh or elevation/account behavior.

## Manual rebrand cleanup and normal startup

Follow the [old-app removal guide](removing-old-app.md) on each supported desktop.
Check startup-entry removal, preserved preferences during an ordinary upgrade,
and optional preference deletion during a clean reinstall. Launch the renamed
app and verify synchronization starts without a process-inspection step. Navigate
Settings, save preferences, use manual speaker controls and apply a Night schedule;
no legacy warning or diagnostics field should remain. Existing Night Mode locks
and explicit Stop behavior must still work. Browser regressions cover Settings
navigation and saves, while the loopback speaker test exercises production manual
commands and the scheduler. Native installed startup and cleanup remain separate
manual checks.

## Renamed Windows installation directory

On x64 and ARM64, install an older direct-download build into its default folder,
set preferences and enable startup, then quit it and run the new installer.
The directory page must propose Speaker Volume Bridge. Verify files move, settings
persist, one installed-app entry remains, shortcuts and startup launch the new
executable, existing notification activation works before/after first launch, and
uninstall removes the new installation. Repeat with startup disabled, a custom
installation directory (retained), the already-renamed executable in the old
folder, and a clean install. Cancel on the directory page and verify no move.
With an occupied destination or a locked source, installation must abort and
preserve the source. The NSIS harness executes production location-selection and
move functions on both Windows CI architectures, including collision and locked
source cases. Native full-installer, login and toast checks remain manual gates;
macOS-hosted tests do not establish Windows behavior.

## Installed distribution provenance

Automated resolver tests cover each supported edition, missing and conflicting
evidence, a reused executable in direct and Store packages, x64 application on an
ARM64 host, development/demo builds, sideloaded MSIX, and resolver failure during
application startup. Packaging regressions assert every bundle receives its own
provenance and that Store MSIX staging replaces direct provenance.

Native acceptance remains required before enabling live catalog entries. On each
supported architecture, install the direct package and the applicable Store test
package, then verify the startup log reports the expected edition and compiled
application architecture. Confirm a development build, copied/repackaged Debian
binary, test-signed or sideloaded MSIX, App Store-style sandbox without a receipt,
and package with removed/conflicting metadata report development, sideloaded, or
unknown rather than an official edition. These installed-package checks are not
proved by unit tests or bundle inspection and were not performed for phase 1.2 on
the macOS development host.

## Background update checking

Automated fake transport/clock/persistence and shared-orchestration tests cover
available/current/missing, malformed, prerelease and additive-metadata catalogs,
required fields, unsupported actions, exact target selection, invalid action
targets, persisted offers and success time across restart, withdrawal of a cached
offer, the 24-hour interval, and concurrent manual/background calls sharing one
request. Wake orchestration verifies UI delivery without page navigation before
notification activation. The production scheduler starts once after speaker
synchronization, reevaluates due state every minute, uses bounded retry, and aborts
on drop. Native sleep/wake timing, proxy/redirect
behavior and shutdown cancellation remain installed-app checks on macOS, Windows
x64/ARM64 and Linux x64/ARM64; they were not performed during phase 1.3.

Settings and orchestration tests cover all visible update states, the persisted
notification switch and deduplication, denied-permission rollback, Later, manual
rediscovery of a prior offer, stale and invalid activation, concurrent open
requests, and native-opener invocation for the explicit HTTPS repository link.

### Native update acceptance (manual; required on every supported OS/architecture)

Use a signed, installed package for the target distribution and architecture, plus
an approved non-production catalog fixture that contains a valid `open_url` offer.
Do not enable or publish a live catalog entry for this verification. Record the OS
version, architecture, package edition, and fixture revision with the results.

1. Install and launch the package from the OS app launcher. Confirm the installed
   edition and architecture are reported correctly. Open **General** in Settings,
   then open **Updates** and enable automatic checks and update notifications.
2. Start with a fresh isolated test profile, return to **General**, and allow the
   startup check to run after its 30-second delay. Confirm Settings stays on
   **General**, the last-success time updates, and exactly one update notification
   is delivered for the offer. Separately verify the 24-hour scheduled interval;
   use an isolated profile whose last-success time is over 24 hours old if the
   acceptance harness can seed persisted state, otherwise wait for the interval.
3. With the check due, put the machine to sleep, then wake it. Confirm the UI
   check status updates and at most one notification is delivered for that check.
   Repeat with notifications disabled and confirm the status still updates with
   no notification.
4. Activate the update notification. Confirm it opens **Updates** and the cached
   offer is visible. Return to **General**, then activate the tray's Updates
   action and confirm it opens **Updates**. Trigger a schedule notification and
   activate it; confirm it opens the schedule page rather than **Updates**.
5. With the offer cached, quit and relaunch the app. Confirm the offer and last
   successful check are restored. Make the fixture unavailable and check again:
   the offer remains discoverable, is marked stale when past its freshness window,
   and cannot launch its action while stale. Restore the fixture with no offer,
   check again, and confirm the withdrawn offer is removed.
6. With a fresh valid offer available, click its `open_url` action and confirm the
   system's default browser opens the expected HTTPS page. Deny notification
   permission in OS settings, attempt to enable notifications in the app, and
   confirm the preference rolls back with an error. Restore permission afterward.

The automated suite covers shared orchestration, notification identity/deduplication,
platform action metadata and the Windows activation callback. It cannot verify
actual OS notification delivery, notification-center activation, real sleep/wake
timing, installed-package classification, or LaunchServices/default-browser
behavior. These checks remain outstanding on macOS, Windows x64/ARM64, and Linux
x64/ARM64; source-level macOS tests do not establish Windows or Linux behavior.

## Update catalog publication

Shared additive-metadata fixture regressions exercise actual insertion, version
update and withdrawal through `prepare_catalog`. All three fail before metadata
preservation and pass afterward. They compare the complete document, including
retained entry/action metadata, and verify byte-identical repeats with a later
timestamp. These run in the existing CI and website validation publication suite.
This tooling coverage does not establish native installed-package acceptance or
served catalog deployment.

Catalog publication tests reject drafts, prereleases, missing assets, unverified
or mismatched Store availability, invalid documents, stale concurrent inputs,
same-version changes and downgrades. They also cover partial publication,
idempotent repeats and target-specific withdrawal. The normal CI path filters run
these tests. ADR 0020 now composes approved develop catalogs with retained GA
site bytes independently, comparing actual served content and cache refresh.

The controlled application fixture verifies that an older direct macOS build
selects its exact edition/architecture entry, retains only the validated HTTPS
page, and claims that action without any install path. UI automation verifies the
same page action remains available after Later. This does not prove a real
storefront listing, installed-package classification, native default-browser
activation, or a Pages deployment. No release was published and no `main` site
deployment was triggered during phase 1.5; those checks remain separate release
acceptance gates.

## Release policy prerequisite (#178)

Automated: consumer, validator and actual publication mutations share
`release-policy.json`. Coverage includes numeric GA/Beta/Alpha classification,
newer GA selection, metadata retention, stable-feed exclusion, publisher evidence,
compatible assets, semantic ordering, capability/backend matrix, legacy defaults,
restart, edition normalization, missing/empty feed, architecture isolation and
explicit checks with automatic checks off. Production `run_check_and_deliver_with`
regressions gate a response across rapid Stable/Prereleases switches and gate
notification permission across a switch. The obsolete-response test fails when
its commit guard is removed and passes with the guard restored. Browser tests
exercise selection, copy, progress/error/retry and unsupported-edition absence.

Native acceptance remains unverified: local browser preview uses simulated IPC
and does not prove signed package provenance, OS notifications or default browser
opening. On installed direct macOS, Windows x64/ARM64 and official Debian x64/ARM64:
start with Stable, disable automatic checks, select Prereleases, observe one check,
restart and confirm selection persists. With a delayed controlled feed, switch
Stable/Prereleases rapidly and confirm obsolete offers never return. Activate an
old notification and confirm it opens current Updates state; an old queued link
must fail. Open the available release page and verify the exact release and native
browser. Return to Stable on a newer preview and confirm no downgrade. Verify
Store and sideloaded packages omit/reject policy selection; repeat after distribution
change with preserved preferences. Keep speaker synchronization active throughout.
Signed packages and those other operating systems are unavailable in this local
run; do not infer native acceptance from browser or orchestration tests. No catalog
entry, deployment, release, download or installation is authorized by this work.

Dark dropdown follow-up: the supplied dark-mode popup used inherited light text on
an unstyled light native menu surface. Shared option styling now supplies both
foreground and background from the same palette. Browser regression reproduces
transparent option backgrounds before the fix, then verifies opaque backgrounds
and at least 4.5:1 text contrast for Devices, Night schedule and Updates. Native
platform popup rendering still needs installed-package verification.

## Independent release catalogs (issue #183)

`test_catalog_delivery.py` runs in normal release automation and website CI with
filters covering the production scripts and both workflows. Shared production
orchestration exercises GA to both feeds, Alpha/Beta only v2, complete public
assets, payload version/architecture/provenance, draft/publication failures,
Store preservation, additive metadata, withdrawals, idempotency, out-of-order
classification events and latest-develop retry/reused normal-push proposals.
The actual Debian reader runs against a locally constructed package in Linux CI.
Actual macOS DMG and Windows executable readers require platform tools; both were
also exercised locally against the public packages used for the review backfill.

A real local-Git regression opens separate GA/Beta proposals, simulates an approved
concurrent merge, and reruns the original production proposer. It checks retained
review ancestry, normal pushes and both classifications in the refreshed PR.

The unchanged release-success/develop-delivery/CI-wiring regressions fail three
checks against the prior develop implementation and pass with the new workflows.
Snapshot composition, integrity, pending-candidate restore blocking and complete
artifact preservation run through production Python functions and CLI. Served
verification tests inject ordinary/refresh HTTPS responses: valid-but-wrong feed
content, stale cache, absent cache policy and network failure fail verification.
`verified_backfill_uses_production_client_for_version_policy_and_target_selection`
uses the real Rust UpdateService to consume the checked-in unpublished backfill:
equal versions are up to date; older compatible versions get the correct action;
wrong macOS architecture and absent Store entries remain unavailable; preview-only
Beta selection and newer GA selection obey semantic precedence. Fixtures are
review inputs outside the served catalog directories, not live publication.

Required local checks: Rust formatting, workspace clippy with warnings denied,
workspace tests, all Python release/catalog/website tests, workflow validation,
website Markdown/sitemap generation checks, consent/external-link tests and a
local rendered GA website build. Runtime loops, mocked transports and source
workflow checks do not execute GitHub Actions/App authorization, Pages environment
approval, actual protected merge, CDN rollout or native installed-client checks.

Live acceptance, after separate authorization and prerequisites:

1. Adopt the actual served GA artifact with Website bootstrap; compare every file,
   including generated metadata and Markdown guide counterparts. Retain/backup the
   immutable hosting snapshot. Confirm bootstrap deploys nothing.
2. Reverify the backfill with Propose update catalog. Confirm only the applicable
   catalog files change, required PR CI really runs for the App-created PR, and
   required human approval remains pending. No live entries before that gate.
3. After approval and merge, verify a develop catalog-only Pages deployment without
   another app release or main promotion. Compare all non-catalog hashes and the
   displayed GA version with the retained snapshot. Fetch both existing client
   URLs normally and with refresh requested; require exact expected bytes.
4. Exercise GA and Alpha/Beta public completion plus explicit recovery, duplicate
   retries, older events, independently merged pending targets and a withdrawal.
   Verify no Store invention, unsupported architecture, version rollback or replay
   restoration. Keep tombstones through refreshed proposals.
5. Interleave an approved main GA website deployment with preview catalog merges;
   rerun a superseded event. Verify newest approved catalog bytes and intended GA
   page bytes converge. Activate the same composer on main before this check.
6. Remove access to a retained artifact in a controlled environment, inject stale
   cache and a failed deploy, and check explicit pending/retry outcomes. For an
   ambiguous GA deployment, verify-candidate or GA recovery must resolve state
   before catalog-only delivery. Do not infer automatic rollback after Pages has
   accepted a new artifact.
7. On installed macOS ARM64, Windows x64/ARM64 and Debian x64/ARM64, use controlled
   equal-version and older-version packages: check up-to-date, update offer, exact
   architecture/edition, policy separation, action page and retry after delivery.
   Native notifications and installed provenance remain separate acceptance.

Hosting/App/main-workflow activation and live/native acceptance have not been
performed by this implementation. See [operator prerequisites and recovery](catalog-operations.md).

### Missing catalog credentials after public publication

The regression executes the production workflow preflight shell with both
credentials absent, each independently absent and both present. It checks the
configured output, catalog-pending summary, secret redaction and downstream
proposal gate. It fails against the required-secret/no-preflight workflow and
passes after the fix. Normal CI runs it with the catalog orchestration suite.
Live acceptance requires an approved workflow update, an already public release,
and a missing-credential invocation: verify publication remains successful, the
warning identifies pending catalog preparation, and no proposal runner starts.
Then configure the App and verify normal proposal CI and approval. This live
acceptance and credential provisioning have not been performed locally.

### Workflow-only main activation regression

`test_workflow_only_promotion_preserves_ga_source_for_push_and_schedule` invokes
the production composition CLI on a real repository. A workflow-only commit
selects retained catalog composition; a subsequent GA content commit selects a
GA rebuild. Both push and schedule call that source comparison in the workflow.
The previous SHA-only comparison fails the regression; the corrected source
comparison passes. Missing published-source evidence fails closed.

An exact reconstruction from the successful GA source, original generated
metadata and pinned image produced a complete 66-file inventory. Normal and
cache-refresh comparisons matched 40 files, including both catalogs; 26 HTML
files differed because the hosting edge injected a script loader and rewrote
script tags. No snapshot was adopted or deployed. Resolve that approved hosting
prerequisite and repeat all-file byte verification before bootstrap acceptance.

Main PRs are excluded by the ordinary release-validation workflows. The targeted
catalog promotion check now verifies workflow-only handoffs against approved
develop definitions and runs that branch's production catalog regression suite.
The draft promotion is expected to wait for its develop dependency; local lint
alone is insufficient to approve the handoff.

Workflow review regressions execute the actual shell steps. One creates a real
published GA source, an approved but unserved GA change, and a workflow-only push:
the reconciliation step must select GA recovery using the published reference.
The other submits an extra workflow to the promotion allowlist guard and requires
rejection. Reverting either fix fails its regression. Neither test claims a live
Pages deployment or supplies administrator authorization.

The promotion classifier also covers both recognized workflow extensions. A
production-shell regression adds only an unreviewed `.yaml` workflow and verifies
that classification routes it to the approval guard, which rejects it. The prior
`.yml`-only classifier fails this test. The trigger watches the whole workflow
directory, and NUL-delimited Git paths prevent quoted filenames from evading
classification or the allowlist.

Mixed-content main PRs also validate every changed workflow definition and run
the approved catalog suite. The production-shell regression combines a workflow
change with an unrelated documentation change: the prior gate fails the test by
skipping approval checks; the fix rejects unapproved definitions and permits the
path only after they match approved develop. Changed workflow paths are compared
literally, and the focused workflow-only handoff retains its stricter allowlist.

Trusted promotion regression: a PR replaces the validator and deployment workflow
while adding unrelated content. The previous validator accepts it; the base-side
validator rejects it without checking out or executing PR code. Both outcomes
were reproduced locally. The reviewed validator is merged on the default branch,
develop, and its trusted check has passed on the main activation PR. A separate
main gate bootstrap is unnecessary. Activation prerequisites remain outstanding;
a passing gate does not establish deployment or native acceptance.

## Historical catalog operational readiness audit

This historical audit predates ADR 0021. Catalog delivery and activation below
are superseded for new builds; they are not GitHub Releases readiness gates.
The operational acceptance issues remain open until their applicable criteria
are verified. Implemented behavior and passing CI do not establish public catalog
availability or native acceptance. No self-update implementation or new application
release is part of this audit.

| Work package | Implemented / automated evidence | Outstanding acceptance |
| --- | --- | --- |
| #160 catalog contract | Typed contract, validator, fixtures, additive compatibility, site artifact inclusion verified | Satisfied; live publication is tracked separately |
| #161 distribution resolver | Startup resolver and package provenance tests | Installed direct/Store packages and unavailable architectures |
| #162 background checks | Service tests and production manager scheduler regression; normal PR CI passed and scheduler fix merged | Native startup/restart checks |
| #163 notifications and controls | UI and shared orchestration tests | Native tray, notification activation, persistence and exact page opening |
| #164 publication integration | Verified-package proposal tooling and controlled consumers | Approved deployment, cache/content checks and installed-package acceptance |
| #178 channel selection | Backend policy, persistence and controlled catalog tests | Installed channel selection, restart and newer-GA/preview behavior |
| #183 independent delivery | Production proposal/composition and workflow coverage | App authorization, Pages permission, approved main workflow handoff, exact GA snapshot adoption, backfill approval and served verification |

`production_scheduler_delays_retries_once_and_cancels_on_shutdown` enters the
production UpdateManager startup method with only its timer injected. It uses the
real service, fake transport and clock, and native mock application. It checks no
request before the 30-second boundary, one worker after repeated start, waits of
60/300/1800 seconds after transient failures, return to the ordinary poll after
the bounded retry sequence, and no request after dropping the manager during a
wait. Four separate deliberately faulty variants (zero startup delay, shortened
retry, removed duplicate-start guard, removed shutdown abort) each fail this
regression; the restored implementation passes.

`production_scheduler_shutdown_cancels_in_flight_transport` blocks the actual
transport request and verifies that dropping the manager cancels that future
without committing a successful check. Both tests run in the normal workspace
suite. Timer injection changes no user timing or network policy.

Native follow-up: fully quit and restart an installed recognized package; observe
no automatic request before 30 seconds, switch Stable/Prereleases, restart and
confirm persistence, then use a reviewed controlled offer to test notification
deduplication and explicit exact-page opening. Repeat on every supported platform
and package edition. Mock application tests cannot prove OS presentation or
installed provenance. During this audit the installed macOS package metadata
reported version 1.8.0; the Computer Use service timed out on app inspection, so
version presentation, policy selection, restart persistence, notification delivery
and native page opening remain unverified. Windows, Linux and Store checks remain
outstanding without those installations.

Current activation observations: proposal App configuration is absent; Pages
permits only the GA branch; no durable hosting-state branch exists; the successful
GA workflow has no retained Pages artifact. Exact reconstruction/adoption is
required before catalog-only delivery. Bootstrap must compare all served bytes
and deploy nothing. Do not substitute current develop site output.

The normal Linux CI suite exposed a ready-timer shutdown race: task abort alone
is cooperative, and a timer already being polled can continue into a new check.
`production_scheduler_shutdown_ready_timer_cannot_begin_check` deterministically
holds the production worker inside that poll, drops its manager, then releases
the ready timer. The original manager starts one request and fails; the fix
publishes a shutdown flag before abort and checks it at scheduling boundaries,
so no request begins. The test then waits for worker destruction before asserting
the transport count. Repeat native quit at startup/retry boundaries when native
inspection is available; CI does not establish OS shutdown presentation.

Main gate regression: branch from main, approve a workflow change on develop,
then advance main with a nonconflicting workflow edit. The prior scope step
accepts the stale head; the fixed production step rejects it and stale event
bases. A fresh content-only PR passes classification with no workflow checks.
The trigger has no path filter so ordinary GA proposals complete the required
check. The live main-targeting gate uses the approved default-branch definition;
its passing check does not establish catalog activation.

Pinned divergent release regression: the release head and current main share
source but diverge because of prior promotion history. The prospective merge
tree equals the published release tree. The prior unconditional ancestry gate
rejects that supported production route; the fixed production scope step accepts
it without changing the pinned head. Workflow-changing divergent heads and stale
event bases remain rejected by the existing regression.

The base-advance regression now first obtains successful validation, advances
main without changing the proposed head, and proves that fresh validation rejects
the previously accepted workflow tree. The live acceptance additionally requires
strict up-to-date required checks: verify the old success cannot authorize merge
after main advances, update the handoff, and require fresh passing validation.
That administrator protection and compatibility with pinned release promotions
remain outstanding; this PR does not configure branch policy.

Workflow move regression executes the production scope and approval steps after
moving an unchanged workflow outside its directory. The previous classifier
misses the removal; the fixed inventory identifies it and rejects the unapproved
deletion. Rename detection is disabled so both sides participate in validation.

## Anonymous GitHub Releases redesign

The production-request and shared-service regressions fail against the former raw
catalog implementation and pass with the release API. New coverage exercises both
policies, unordered numeric previews, exact release-page actions, actual HTTP
pagination, saved policy/offer restart, incomplete/foreign/draft metadata and rate
limits. Existing scheduler lifecycle regressions remain in the normal suite.
Package naming establishes metadata compatibility, not inspected package bytes.
New source migration invalidates former catalog cache freshness. Native dropdown,
version detection, notification activation and exact browser opening remain
outstanding, as do unavailable Windows/Linux and Store platform checks. The code
change is not an application release or installed-client verification. Legacy
catalog delivery/redirects are no longer acceptance requirements for this rollout.

### Release input normalization

Automated workflow regressions verify input ordering/defaults, stable-only Store
gates, optional direct macOS signing, publication dependency outcomes, and Apple
validation before upload with private-key cleanup on failure. The input/gate
regression fails against the former workflow and passes with this change. Apple
commands are stubbed; actual signing, unsigned DMG installation, App Store Connect
upload, Store review and public availability remain native/operator checks.
No application release is dispatched by these tests.

The website-trigger regression fails against the former develop/scheduled delivery
configuration and passes with main-only delivery. This check validates trigger
configuration; no deployment or served content modification occurs.

## GitHub Releases readiness and Store delegation

### Automated regression evidence

`store_managed_production_paths_never_discover_or_notify` constructs both recognized
Store editions with the former catalog client's automatic checks enabled. It
enters shared production wake/manual notification orchestration and the production
manager's delayed startup and periodic boundary, verifies zero transport calls,
no permission or delivery callback, no offer or success timestamp, rejected policy
and release actions, fixed edition-authorized Store actions, and restart persistence.
Only the timer, persistence and release transport are injected. Reinstating the
faulty discovery eligibility fails with one transport call instead of zero;
the fix passes. The catalog backfill compatibility test now expects Store-managed
and zero discovery for the Store target. Normal workspace CI runs these tests.

Browser tests mount the actual Updates UI for both Stores, verify ownership copy,
absence of Check for updates, release actions and policy selection, disabled
check/notification switches, and invoke the Store command. These use simulated IPC;
they do not prove OS Store protocol handling. Direct policy browser and production
transport/service regressions remain passing. Rust formatting, Clippy, full
workspace tests, frontend unit tests/build/lint, all 52 browser tests and 18 website
checks passed locally.

### Available packaged native acceptance, 2026-10-08

An unsigned, optimized macOS ARM64 app bundle built from this readiness change was
launched from Finder without replacing the installed application. Startup resolved
Direct download for macOS; native Updates reported installed version 1.8.1 and a
successful stable check. With automatic checks off, selecting Include prereleases
showed checking, completed successfully, and preserved the off preference. A full
Quit and relaunch retained Include prereleases, the successful-check timestamp and
automatic checks off. Returning to Stable only ran another successful check.
Original Stable only and automatic-checks-on preferences were restored; the test
bundle was quit. No speaker was selected and no hardware synchronization was
validated. The native window was exposed through the existing second-instance
activation path because the normal bundle starts as a tray app.

The public compatible release list offered no strictly newer version during this
run. Therefore native offer-page opening, notification presentation/activation,
and Later were not exercised. Automated production transport and orchestration
coverage covers these paths, but does not replace that native acceptance.

| Native check | Result / limitation |
| --- | --- |
| macOS direct ARM64 package build, launch, edition/version, policy changes and restart | Passed with unsigned local bundle |
| Signed/notarized installed macOS upgrade and preserved settings after replacement | Unavailable signed candidate; installed older app was not replaced |
| macOS Intel direct package | Unavailable compatible official installer; no compatibility inferred |
| Mac App Store receipt/sandbox and native Updates action | Unavailable Store-installed candidate for this change; browser automation rejects native-protocol navigation, so no protocol probe is claimed |
| Windows direct x64/ARM64 and Microsoft Store action | Unavailable Windows host/packages for this run |
| Debian x64/ARM64 native launch and browser handling | Unavailable Linux desktop/packages for this run |
| Native newer offer, notification permission/activation and exact release-page browser opening | No newer compatible public release for the test version; outstanding |

### Exact manual reproduction for outstanding Store checks

1. Install a recognized Store candidate containing this change. Open Updates and
   verify installed version/edition, Store-managed guidance, no release policy,
   no Check for updates button and disabled automatic-check/notification switches.
2. Restart with an enabled automatic preference migrated from a catalog client.
   Wait beyond the startup boundary, wake the computer and trigger the tray check.
   Verify Store-managed remains visible with no GitHub discovery, offer, successful
   discovery timestamp or app-generated update notice. Use a private capture if
   needed; do not publish diagnostics.
3. Choose Open Microsoft Store or Open Mac App Store. Confirm respectively the
   correct product page or the native Updates page. Return without installing and
   verify app synchronization remains operational.
4. Repeat with Store unavailable or restricted and confirm the action reports its
   opening failure without creating a release offer. Repeat on each available
   supported architecture. Receipt, signing, sandbox and protocol behavior remain
   outside mock/browser coverage.

For direct native offer acceptance, use an older signed recognized build containing
this discovery source and an independently published newer compatible release.
Check both policies, exact release-page opening, Later, denied notifications,
activation, full restart and return to Stable without downgrade. Do not republish
or create a release solely to satisfy this check.

Epic #159 now distinguishes superseded catalog work (#160, publication portions of
#164/#183 and transport portions of #178) from retained distribution, service, UI
and policy contracts. Existing catalog clients need a one-time manual upgrade;
no catalog backfill or redirect is activated. Self-installation, signed rollout,
release publication, deployment and Store submission remain outside this PR.

## Consolidated dependency updates and CSS source-map security

The normal frontend unit suite exercises Vite's resolved PostCSS parser with
indexed previous source maps. It rejects excessive, negative and fractional
section line offsets while retaining valid indexed-map parsing. The three
rejection tests fail against source-map-js 1.2.1 and pass against 1.2.2. The test
stops at parsing, so it reproduces the vulnerable input without triggering the
resource-intensive source-map flattening operation.

Workspace formatting, Clippy and tests cover the combined Tauri, build helper,
autostart, notification and Tokio updates. Native login registration and OS
notification delivery still require platform acceptance: on macOS, Windows and
Linux, launch an installed build, enable Start at login, restart the session,
confirm startup, disable Start at login and confirm it no longer starts. Trigger
an enabled Night schedule notification and confirm delivery and Settings
activation where supported. Automated tests cannot prove OS registration,
permission or desktop-session behavior.

Website documentation review: no guide or page update is needed because these
updates preserve application behavior, setup and supported platforms. Architecture
and decision records retain the existing adapter boundaries and policies.

The Rust audit also identified a yanked yoke-derive release; the lockfile moves to
0.8.4. The remaining informational unmaintained proc-macro-error warning is
inherited from Tauri's GTK/glib-macros dependency on Linux. It has no patched
release and is not a vulnerability finding. Replacing that macro stack requires
an upstream-compatible GTK migration; this consolidation does not suppress it.

## Direct macOS updater artifacts

Local evidence, 2026-10-08:

- Tauri CLI 2.11.3 built the actual direct ARM64 application bundle. Bundle identity,
  version and direct provenance checks passed. A single-app gzip archive matched
  every packaged entry's bytes, mode and symlink target. A temporary Tauri updater
  key signed that archive and the offline verifier accepted it. These are local
  validation artifacts under `target/updater-local-probe`, not production packages.
- Production artifact preparation refused the unsigned local app before exporting
  any output. This host reports zero valid code-signing identities. The installed
  app is the same version as the candidate and fails strict code-signature checks.
  No installed app, settings container or login registration was modified.
- Automated packaging tests cover version/identity/edition/architecture mismatch,
  executable absence, final content preservation, incomplete/duplicate/foreign
  archive entries, escaping symlinks, native approval failures, signer/verifier
  failures and no export on those failures. Normal macOS CI additionally uses the
  real Tauri signer and verifier to reject tampering and the wrong key. Apple
  approval commands are mocked only in fixture tests, never in production tooling.
- Shared UpdateService tests exercise releases carrying extra updater assets and
  preserve stable/preview selection and exact release-page actions. Updater-only
  releases cannot substitute for the required DMG. Existing shared-service tests
  continue to cover Store exclusion, downgrade/equal-version rejection, stale
  responses, persisted policy, failed refresh and the open-page fallback.

### Exact native acceptance protocol

This remains **unavailable / incomplete**, not passed. Do not grant installation
capability or merge as fully accepted native auto-update work on this evidence.

1. On a disposable native ARM64 account, obtain an older approved direct packaged
   release and a controlled strictly newer signed/notarized/stapled candidate.
   Verify both with `verify-macos-artifact.sh direct`, `xcrun stapler validate` and
   Gatekeeper. Verify version, bundle identifier, signing identity, direct provenance
   and compiled architecture. Retain the older package for recovery.
2. Install the old app in the ordinary Applications location. Start it, select a
   real speaker/output and save non-default synchronization, maximum-volume,
   Night schedule, update policy/notification and login preferences. Privately
   record a canonical settings snapshot and configuration-container location.
   Confirm volume/mute in both directions and current scheduler behavior.
3. Quit and relaunch the old app; confirm those settings and login state are real
   persisted baseline data. Back up the container privately. Do not delete data,
   change the app identifier, remove the sandbox or simulate settings retention by
   copying fixtures into the new app's container.
4. Produce the newer payload using the production preparation command after all
   packaging approvals. Independently verify its signature using the pinned key,
   extract to a temporary location and recheck version, identity, architecture,
   entitlements, stapled ticket and Gatekeeper. Verify the signature fails after
   tampering or with a different key. Reject altered descriptor versions unless
   they match the authenticated bundle version and the shared selected release.
5. Use a separately reviewed native test harness for the pinned Tauri updater
   inside the actual sandboxed old packaged app. Revalidate the selected release
   through the shared policy immediately before replacement. Observe the supported
   installer, graceful stop and relaunch. External `cp`, Finder replacement or a
   helper outside the sandbox does not prove native updater compatibility. A test-only feature now supplies that harness; no
   user-facing installation flow is shipped by this phase.
6. In the replacement app, confirm the running version is the newer one and the
   edition/identifier/settings container stayed the same. Compare all saved values,
   including Night schedule and updater preferences. Check Start at login status,
   test login launch in that disposable account, then verify actual Sonos/local
   volume and mute operation in both directions and scheduler control. Relaunch
   again offline and ensure no stale older offer reappears.
7. Repeat for a user-writable Applications destination and an administrator-owned
   non-writable destination. Record actual authorization behavior and cancellation.
   Also launch from mounted read-only DMG media and an actually translocated
   quarantined download. In unsupported cases, verify the installed old app and
   settings remain intact, synchronization remains recoverable and the validated
   release-page fallback is available. Do not treat an access-mode check as proof
   that App Sandbox permits replacement.
8. Repeat with Stable only, Include prereleases, a preview newer than stable,
   preview-to-newer-GA, equal version, older version and a rapid policy switch.
   Confirm no downgrade, no stale install target and no Store target. Record each
   destination/policy result separately, with private evidence and sanitized public
   pass/fail summaries.

Unavailable here: a valid older signed baseline, signing/notarization access,
actual sandboxed Tauri replacement, Applications permission/administrator paths,
DMG/translocation failures, relaunch/settings-container continuity, login launch
and real hardware synchronization after upgrade. No production updater plugin is
registered, no native auto-install acceptance is claimed, and no release, website
deployment or Store submission was performed. See ADR 0023 for the no-go decision.

Local checks for this change passed: workspace formatting, Clippy with warnings
as errors, 171 Rust tests, 139 Python tests (the real-signature test runs separately
and passed all nine packaging cases), 13 website JavaScript tests, website source
and sitemap checks, legacy-identity checks and macOS packaging configuration.
The release-title regression failed against the former long-title behavior and
passed with the version-only title. Initial loopback tests were denied by the
execution sandbox and passed when rerun with loopback permission. Remote CI is
separate evidence and must be checked on the PR.

### Running the signed probe without publishing

Dispatch **Verify macOS Signing** on current `develop` with `updater_acceptance=true`
after the probe has merged, or on an explicitly permitted reviewed PR branch.
The existing signing environment approval and credentials apply. This builds two
signed/notarized/stapled application versions with the real sandbox and product
identity, creates a verified updater payload using a temporary updater key, and
runs the explicit probe in the hosted runner's disposable account under
Applications. A native failure remains visible in the summary and retained
sanitized result; it never becomes a successful upgrade assertion.

The **macos-native-updater-acceptance** artifact contains the older and newer test
packages and public payload verification material. Never install these in an
account containing normal app data. They are test builds with a bundled fixture,
not published releases. For manual acceptance, use a disposable account, extract
the artifact into a working directory and set `SVB_DISPOSABLE_NATIVE_ACCOUNT=1`.
Run `scripts/run-macos-updater-acceptance.py` with the older `.app`, a directory
containing `manifest.json` and `payload.app.tar.gz`, an absent destination named
`Speaker Volume Bridge.app` inside Applications, and a private result directory.
The runner refuses an existing installation. The normal app identity and settings
container are deliberately retained within that disposable account.

Hosted evidence can establish replacement, relaunch, configuration and persisted
update preferences. It cannot establish real speaker synchronization, an enabled
login registration or a new login-session launch. Those checks and the destination
matrix above remain required and must never be inferred from an empty-device
runtime or a preserved Start at login preference set to false.

### Acceptance follow-up, 2026-10-09

Current develop includes the merged artifact preparation and test-only native
probe. Its PR CI passed packaging, release automation and macOS/Windows/Linux
Rust checks; those results do not establish installed-host acceptance. Issue 165
was reopened because native acceptance is still incomplete.

The earlier feature-branch signing run failed before executing any steps because
the signing environment did not permit that branch. A fresh verification run on
develop with updater acceptance enabled cleared the existing required
environment review and completed the signed acceptance package build. No
environment protection was changed. The native probe returned failure; the
workflow remained successful because its evidence-retention step deliberately
continues after a failed probe. The step outcome and native result, rather than
the overall workflow conclusion, determine acceptance. The retained summary
reports a successful older-version baseline with matching app settings and update
preferences, followed by a failed install attempt still running the older version.
It contains no installed event or newer-version snapshot. Error text is omitted
from the public summary, so it does not identify the failed operation or prove a
universal sandbox replacement incompatibility.

Downloaded older/newer test bundles independently passed strict Apple signature
verification and stapled-ticket validation; the newer bundle passed Gatekeeper.
The retained payload passed the offline updater-signature verifier. The actual
updater tar archive was also extracted independently: its application passed
strict signature, stapled-ticket and Gatekeeper checks after extraction. These Apple
checks required execution outside the agent filesystem sandbox: restricted
execution initially reported invalid signatures, while the same unchanged bytes
passed unrestricted verification. No signing gate was bypassed and neither bundle
was launched in the normal user account.

| Check | Current result |
| --- | --- |
| Artifact preparation and real updater-signature tests | Passed: all nine tests with the pinned Tauri signer and offline verifier, including tampered bytes and wrong-key rejection; Apple approval commands remain fixture stubs |
| Disposable runner safety and relaunch-result tests | Passed: four tests using mocked native commands |
| Probe shared-policy regression tests | Passed: direct-target/version eligibility and stale policy-generation rejection through the shared service; no native installer execution |
| Signed payload bundle version and identity regression | Passed: authenticated bundle metadata must match the selected release |
| Local signing identity availability | Unavailable: zero valid identities |
| Signed/notarized/stapled acceptance pair and authenticated updater payload | Passed in the signing workflow |
| Older signed Applications app baseline and preferences | Passed on hosted runner: older version reported matching seeded app settings and persisted update preferences |
| Signed older-to-newer sandboxed Applications replacement, relaunch, settings and update-policy continuity | Failed during native installation: permission denial followed by failed administrator fallback; older version retained; no newer-version snapshot |
| Permission denial and administrator cancellation | Replacement permission denial observed on hosted runner; deliberate administrator cancellation remains unavailable pending a disposable native GUI account |
| Read-only media and actual App Translocation | Unavailable pending a disposable native account and native destination checks; not inferred from filesystem modes |
| Native release-page fallback after installation failure | Outstanding; shared-service fallback coverage is not native browser acceptance |
| Enabled login registration and new login-session launch | Outstanding separately; preserved false preference is insufficient |
| Real local/Sonos volume and mute synchronization after replacement | Outstanding separately; the hosted empty-device runtime is insufficient |

Website documentation review: no website change is needed for this acceptance
status update. User-visible update behavior and setup remain unchanged; the
existing release-page fallback and withheld production installation capability
remain the documented contract. Retain issue 165 open until its acceptance
contract is satisfied or an explicit no-go disposition is agreed.

### Probe target regression

Inspection of the pinned updater found a deterministic probe defect: without an
explicit target, the updater selects the `darwin-aarch64` manifest entry but
reports `Update.target` as `darwin`. The probe subsequently requires
`darwin-aarch64`, so a valid offer is rejected before download/installation.
The shared probe builder now explicitly selects `darwin-aarch64`, binding both
manifest selection and the reported target without relaxing edition, architecture,
version, signature or shared-policy guards.

`native_probe_builder_selects_the_exact_manifest_target` runs that same builder
and the real pinned updater check against a temporary HTTP manifest fixture. It
fails before the fix with reported target `darwin` and passes afterward. All four
probe regressions pass. This test runs in the existing macOS acceptance-feature
CI suite. It does not install an application. The signed run's redacted result
does not prove it failed at this guard; a fresh signed run containing the fix is
still required before claiming native replacement or relaunch success.

Website documentation review for the fix: no update is needed because this changes
only the opt-in test probe. Production update discovery, release-page opening and
installation capability remain unchanged.

### Failure investigation, 2026-10-10

The approved signing rerun containing the explicit-target fix again passed signed
package preparation but failed native acceptance. The retained summary reports
the older-version baseline and matching app/update preferences, then failure on
the older version, with no installed event or newer-version snapshot. Therefore
the target fix alone did not establish native installation feasibility.

The retained artifact discarded the actual error. The probe now reports structured
failure evidence for updater build, check, download and installation operations:
the error category and, where available, the numeric OS or HTTP status code.
Full native messages remain in the disposable account's private result only.
The runner exports only allowlisted operation/category values and integer codes,
and prints those safe fields in its job output. It never exports arbitrary native
message text, paths or request details. Errors from older probe builds remain
unrecoverable from their sanitized artifacts.

The runner regression enters its normal baseline/install sequence, injects a
typed installation I/O failure and verifies a failed result, private error detail
retention and public operation/OS-code retention without private text. It fails
against the former error-stripping implementation and passes after the fix, in
the normal CI suite. This repairs evidence capture; the actual native installer
cause still requires a signed run containing the change. No native cause fix or
replacement success is claimed yet. Issue 165 remains open.

Website review: no change needed for test-only failure evidence. Production update
behavior, sandbox protections and the release-page fallback remain unchanged.

Codex review identified the pinned updater's special download HTTP-error wrapper.
`native_download_failure_preserves_http_status` runs the shared probe builder,
real manifest check and real payload request returning 404. Before the fix the
error becomes a generic updater failure and loses the status; afterward the
retained category is HTTP with status 404. The parser accepts only the pinned
fixed prefix and a numeric HTTP code; arbitrary message text remains private.

### Typed signed replacement result, 2026-10-10

The approved run containing the diagnostic fix passed signed package preparation
and the older-version baseline. The native installation failed with operation
`install`, category `io`, I/O kind `PermissionDenied`, and fixed reason
`replacement_authorization_failed`. Both settings-preservation fields remain true
on the older version after failure. No installed event or newer-version snapshot
exists, so replacement, relaunch and post-upgrade preservation remain failed or
unverified. The overall workflow success is evidence retention, not acceptance.

Inspection of the pinned updater's macOS installation entry point maps this exact
reason to its custom error after the old-app backup rename returns permission
denied and the AppleScript administrator fallback fails. Download, updater
signature verification and authenticated archive validation precede this call and
completed. The plugin replaces the underlying script error with a generic I/O
error without a numeric OS code. Therefore the retained evidence cannot distinguish
sandbox rejection from unavailable interactive authorization on the hosted runner;
it does not prove that a different native replacement mechanism is impossible.

The existing failing-before/passing-after runner regression now retains the
observed failure category safely. It repairs diagnostics, not the installer's
authorization mechanism. No installer fix or successful native upgrade is claimed.
The next native investigation requires a disposable GUI session capable of
observing authorization and cancellation, or a narrowly scoped upstream diagnostic
change retaining the underlying script error. Repeating this same hosted probe
without either change cannot establish the missing cause. Do not change signing
protections, disable the sandbox, or replace the app externally to obtain a pass.

Permission denial during replacement is now observed; deliberate administrator
cancellation remains unavailable. Read-only/translocated destinations, native
release-page fallback, login-session launch and real synchronization remain
unverified separately. Issue 165 remains open. Website review: no update needed
because this records test evidence without changing product behavior or setup.


### Acceptance-only underlying AppleScript diagnostic

The pinned updater is locally patched behind the default-off acceptance feature
at the point where it masked administrator AppleScript errors. The existing
replacement command and privileges are unchanged. A try/on-error wrapper retains
the native script error number and message; compilation and main-thread dispatch
failures are distinguished from script execution failures. Raw messages remain
private, while only the integer script code and a fixed stage enter retained
public evidence. This is diagnostic capture, not an authorization bypass or an
installer cause fix.

The shared installer-orchestration regression failed with the former generic
permission-denied result and passes retaining the script code/message. The runner
regression likewise failed before numeric-code retention and passes afterward,
including rejection of injected stages and boolean codes. A real main-thread
osakit fixture raises a known script error and verifies the wrapper retains its
number and message. Restoring the original error masking makes this real-script
fixture fail; restoring the diagnostic makes it pass. Normal macOS CI executes it
without privileged operations.
Signed acceptance still requires the protected-branch diagnostic build and its
existing signing review. Native cause and replacement acceptance remain pending;
issue 165 stays open. Website review: no update needed for test-only diagnostics.


Vendored-source security analysis identified upstream optional TLS-validation
bypasses. The local patch removes all four bypass calls and rejects configuration
requesting invalid-certificate or invalid-hostname acceptance before networking.
A regression through the real probe builder fails with the former behavior and
passes with rejection. Signing controls are unchanged; no security alert is
suppressed or dismissed to permit merging.

### Sandbox-compatible replacement adapter, 2026-10-10

The preceding signed diagnostic run reached installation and returned AppleScript
execution error -60005, errAuthorizationDenied. No newer-version snapshot was
produced. Older-version settings and update preferences were retained; replacement,
relaunch and post-upgrade continuity did not pass.

Apple documents Authorization Services as unsupported inside App Sandbox. The
acceptance-only installer now uses NSWorkspace ReplaceFile authorization and the
FileManager created with it. It passes the existing destination intact, never
pre-deletes or pre-renames it, and does not fall back to administrator shell
execution. The original diagnostic fixture remains available for historical error
capture, but the new acceptance replacement path does not call it.

Automated shared-orchestration coverage exercises authorization denial and
cancellation fixtures with existing bundle bytes unchanged, dispatch failure,
missing destination and a successful completion callback. Reintroducing the old
pre-authorization rename makes the existing-destination regression fail; removing
it passes. These fixtures do not prove Cocoa replacement, OS permission dialogs,
read-only mounts, translocation, relaunch or hardware synchronization. The runner
retains only numeric native codes and fixed stages in public summaries; NSError
domains and descriptions remain private.

Native signed adapter acceptance is unavailable until Apple grants Privileged
File Operations and a matching direct-download profile is available. No entitlement
has been added and no signing protection changed. The request is prepared in
[the draft](apple-privileged-file-operations-request.md), not submitted. After that
prerequisite, rerun the existing acceptance matrix, including deliberately denied
and cancelled authorization, read-only/translocated destinations, release-page
fallback, and signed older-to-newer relaunch/settings/update-policy continuity.
Login launch and real synchronization still need separate GUI/hardware evidence.
Issue 165 stays open; production installation remains disabled.

#### Replacement review regressions

Preservation now runs through the real Update::install entry point, production
archive extraction and native-adapter routing, injecting only the native operation
and its main-thread dispatcher. Reintroducing a destination rename immediately
before adapter dispatch fails denial/cancellation preservation. Restoring the
routing passes. This supersedes the earlier helper-only preservation coverage.

Partial-replacement fixtures relocate the original inside staging, then return a
native failure. The shared recovery step restores it before returning the original
replacement error. Disabling recovery fails the installed-byte assertion; restoring
recovery passes. A denied recovery retains the relocated original and staging,
reports the recovery stage, and keeps recovery paths/details private. It does not
claim that the destination is preserved when recovery itself is denied. Actual OS
permission and recovery behavior still require signed native acceptance.

Missing-destination recovery also invokes the existing authorized replacement
operation; it never substitutes an ordinary filesystem rename. The fixture asserts
that this authorized operation is called even with no destination. Reintroducing
an unprivileged absent-destination bypass fails that assertion. The fixture mocks
the authorized operation and does not prove sandbox privileges or that macOS can
restore a missing destination; native failure still retains staging for recovery.

A real Foundation check on the development macOS host successfully replaced an
absent destination with a relocated original bundle, verified the destination's
original bytes and confirmed the recovery source was consumed. The production
installer/recovery now share the exact Cocoa replacement call with the automated
installer-entry regression; successful recovery uses FileManager itself rather
than a rename substitute. This supersedes the mock-only success coverage above.
The test uses an ordinary FileManager in disposable writable storage. It does not
prove an authorized manager's sandbox permissions, system-version portability or
signed installed-host recovery; those remain explicit native acceptance items.

Recovery retention context preserves the recovery NSError domain/code rather than
replacing it with an untyped error. The installer-entry reporting regression
failed with a missing numeric nativeCode and passes retaining the fixture's code
through both recovery and staging-retention wrappers. Public summaries retain the
numeric code and fixed recovery stage; domain, recovery path and raw details stay
private. The runner regression verifies recovery-code retention as well.

The installer-entry regression also covers an authorized recovery callback that
reports success while leaving the destination absent. The postcondition failure
retains staging and the original native error code/domain. This sequence failed
with the untyped postcondition error and passes with structured context retained.

### Cold-start update notification navigation

The normal shell regression activates an update notification before installing
the frontend observer, then consumes the pending destination through the shared
command implementation. It also checks schedule activation cannot overwrite it,
one-time consumption, and subsequent warm activation. A browser regression starts
with pending intent, verifies Updates is selected after subscription, and checks
a later navigation event still opens Updates. Both regressions fail when their
respective retention/consumption changes are removed and pass with the fix.
Native Windows acceptance:
quit the application completely, activate a previously delivered update toast,
and verify Settings opens Updates. Repeat with the app running and Settings hidden
on Devices. The automated test covers shared lifecycle orchestration; actual
Windows launch and WebView subscription timing still require this manual check.

## Core Audio listener registration regression, 2026-10-12

Native read-only probing reproduced illegal-operation status when adding the
same property, callback and context twice. Removing the first registration before
adding its replacement succeeded. The worker's original replacement order was
reintroduced temporarily; the regular reattachment regression failed with the
same status. The corrected ordering passes. Transactional registration tests fail
each registration position and verify complete rollback of successful additions.

Read-only native verification command:
`cargo test -p speaker-volume-bridge-platform-audio native_same_output_reattachment -- --ignored`.
An optional `SVB_NATIVE_AUDIO_DEVICE` environment variable selects a persistent
output UID; otherwise the default output must support writable software volume.
The test repeatedly executes the production replacement path and checks that every
replacement listener remains registered. It passed locally on the configured output
for three consecutive replacements. It does not change volume or mute.

The fixed source app and observer were restarted. Initial attachment and speaker
subscription succeeded; no listener-registration errors were present in either
captured stderr stream at that check. A subsequent user adjustment produced live volume callbacks with no
listener-registration errors. Separate false-reconnect handling is covered below.

Manual callback reproduction: launch the fixed native app, keep the same selected
output, trigger a normal device/default-output notification, then adjust system
volume. Verify callbacks still arrive, no listener-registration errors occur,
and the speaker follows. The native registration test does not establish USB
hardware stability or audible latency. Post-restart interactive acceptance remains
separate from registration coverage.

## False audio reconnect regression, 2026-10-12

The old runtime classified a successful output reattachment as device failure.
Core Audio also reattached unchanged fixed outputs after unrelated topology
notifications. Automated tests now cover unchanged healthy outputs, unreadable
outputs, actual replacement, preservation of coordinator subscription health and
both direction policies without replaying pending input from the former output.
The unchanged-output regression fails when unconditional reattachment is restored.

Native read-only command:
`cargo test -p speaker-volume-bridge-platform-audio native_unchanged_output_notifications -- --ignored`.
Select an optional writable output via `SVB_NATIVE_AUDIO_DEVICE`. It starts the
production controller and sends five topology notifications through the worker,
using FIFO state reads to verify completion. No lifecycle failure/change event
may be emitted for the unchanged output. No volume or mute is written.
Manual follow-up: keep a fixed output selected, change an unrelated default output
or device, and verify the speaker remains connected. Change the selected output
in follow-default mode and verify direction policy reconciles without backoff.
Physical unplug/replug and prolonged USB stability remain separate hardware checks.

## Diagnostics tray destination, 2026-10-12

Rust regression invokes the production Diagnostics menu action before frontend
subscription, consumes its retained destination once, and verifies warm delivery
and the newest explicit menu selection. Rendered browser tests verify the
Diagnostics heading becomes visible on macOS, Windows and Linux for both cold
and warm events. Manual native check: select Devices, close Settings, choose
Diagnostics from the tray/menu bar and verify Diagnostics opens. Repeat while
Settings is visible on another page. The user confirmed the rebuilt native
context-menu action opens Diagnostics directly.

## Windows and Ubuntu native build checks, 2026-10-12

The same committed source and built frontend were copied into isolated local
source directories in Windows 11 ARM64 and Ubuntu 26.04 ARM64 virtual machines.
Both passed `cargo fmt --check`, `cargo test --workspace`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo build -p speaker-volume-bridge --features tauri/custom-protocol`.
Windows passed 192 tests; Ubuntu passed 190. Platform-specific ignored hardware
tests were not counted as passed. Windows ARM64 required the installed Clang
compiler to be selected for the native cryptography dependency. Ubuntu package
fixture tests required the normal `022` umask.

The Windows production Core Audio probe started and read the active output state.
The rebuilt Windows application also started in the interactive desktop session
and remained responsive.
The Ubuntu application stayed running after launch in the logged-in Wayland
session, with PipeWire's PulseAudio interface available. These checks establish
native compilation, automated regressions and startup. The user subsequently
confirmed that Windows Diagnostics and Updates tray actions open correctly and
that Windows volume behavior works correctly. Physical output replacement and
end-to-end speaker reconnect acceptance remain unverified on both guests.
Ubuntu live follow-up and user-confirmed tray acceptance are recorded below.
Website review: no update needed for this verification-only addition; existing
user guidance and supported behavior are unchanged.


Ubuntu live follow-up: with the source app connected and a fixed output selected,
two small rapid volume sequences (24%, 25%, 24%, 26%) each returned to the starting
26% and remained there for all 30 post-gesture samples. A guest-local probe using
`LinuxAudioController::start` and its production subscription received all four
state callbacks in sequence, with no unavailable event. App logs showed no new
listener failure or session restart during these gestures. This verifies the
observed guest output settling and native callback delivery, not audible latency
or physical USB reconnection. Desktop automation could observe but could not
send clicks; the user subsequently confirmed that both Diagnostics and Updates
from the Ubuntu tray open their corresponding Settings pages correctly.
With the same fixed output selected, a temporary virtual output was created,
made default, then the original default was restored and the temporary output
removed. App logs recorded no audio failure, new attachment or speaker
subscription restart. This covers unrelated default-output topology changes;
it does not cover disappearance of the selected physical output.


## Runtime observation publication regressions

The production session delegates notification, polling and settling publication to
shared async orchestration. Runtime regressions start a real coordinator with a
speaker baseline, enqueue local input, dispatch it, and process observations both
before dispatch and during settling. Suppressed stale observations must not invoke
the snapshot publisher; after the final read, normal speaker events must publish
accepted state. Another regression completes local gestures with subscription
present, subscription absent with fallback enabled, and absent with fallback
disabled; each must publish the corresponding status and confirmed volume.
Both regressions fail when their original faulty publication behavior is restored.
These run in the normal workspace suite without native audio or a GUI and cover
shared production orchestration, rather than only the coordinator's decisions.


## Follow-up queue, cache, stream and cold-navigation regressions

The runtime queue regression sends a notification through the real callback HTTP
listener, waits for its acknowledgement, and executes the ready settling timer
before receiving the queued notification. The fresh read remains authoritative,
settings invalidations survive, and a later notification can still update volume.
The cache regression performs startup, a successful volume/mute write, a new local
gesture, a rejected differing external observation and a final gesture matching
the previous command; both desired values must be reasserted before settling.
The macOS regression supplies two stereo AudioBuffers, includes an unwritable
channel, and exercises unique cumulative elements through listener registration.
The tray regression invokes Diagnostics/Updates followed by ordinary Settings
without consuming the first request. No stale destination may remain.
Each test fails when its corresponding faulty behavior is restored. All run in
the normal suite; the Core Audio stream test runs on macOS CI without hardware.
Website review: existing behavior guidance remains accurate. These corrections
close race and device-layout gaps without changing supported setup or user flows.


## Fresh-read cutoff timing and output-change ordering

Production reconciliation uses the coordinator timestamp captured immediately
when the speaker read returns, before local-audio effects. A regression suspends
local application and, separately, the snapshot's local-state read, then delivers
a newer notification through the real HTTP callback queue. With fallback polling
disabled, that notification must survive the cutoff and update audio and published
state without a later poll. The output-change regression queues an older callback,
then executes production output reconciliation first; the old volume is fenced,
settings invalidations survive, and a later notification is accepted. Both tests
fail with the corresponding late cutoff or missing output-change cutoff restored.
These tests run in the regular workspace suite without native audio hardware.
Website review: no guide update needed; this corrects ordering guarantees without
changing the documented behavior, setup or user flow.


## Cold-start tray double-click navigation

The regression selects Diagnostics or Updates, leaves its destination unconsumed,
then invokes the production tray double-click action. Left double-click must clear
the pending request; right and middle double-clicks must retain it. The test fails
with the original direct window-showing path and passes with shared ordinary
Settings handling. It runs in the workspace suite with the mock Tauri runtime.
Manual coverage: before frontend initialization completes, select an explicit
tray destination and then left-double-click the tray. Ordinary Settings should
open without later navigation to the superseded destination. This precise native
startup interaction has automated orchestration coverage, not new manual acceptance.


## Notification-first settling deadline regression

With a real callback listener, the regression completes startup, dispatches local
input, advances to the settling deadline and queues a stale speaker notification.
It invokes the production notification orchestration before settling, reproducing
the opposite ordering to the timer-first regression. Waiting publication, local
volume and the settling deadline must remain intact. The production settling
operation must perform a fresh read and release authority; a later independent
notification must then update local audio and published state. Fallback polling
is disabled. The regression fails with the time-expiring authority check restored
and passes with latched authority. It runs in the normal workspace suite.
Website review: no additional guide changes needed; this repairs the documented
settling guarantee without changing setup or user-facing controls.


## Update-notification and tray navigation ordering

The production-action regression activates an update notification before frontend
subscription, then selects Diagnostics from the tray. Only Diagnostics may be
consumed, once. Reverse ordering selects Updates; ordinary Settings and tray
left-double-click clear an earlier notification destination. Existing update
activation regressions now exercise the same shared pending destination and event.
Browser tests reproduce notification-then-Diagnostics startup on macOS, Windows
and Linux layouts. These fail with the original independent pending consumers
and preview backend restored, and pass with the unified slot and serialized
consumer. Existing cold/warm notification and tray browser coverage remains.
Native notification delivery and OS startup scheduling are outside these tests;
this change has no new manual native acceptance claim.


## Socket acceptance versus delayed notification handling

The production listener timestamps acceptance before spawning its child handler.
A feature-gated acceptance observer, enabled only for tests, provides a deterministic
barrier on that same production path. The runtime regression opens a connection,
waits for observed acceptance, holds its request bytes across the real shared
settling/output-change reconciliation, and only then lets the handler read and
parse the stale notification. Its volume state must be fenced, independent
settings invalidations retained, and a later connection accepted with polling
disabled. The regression fails with the original handler-time timestamp restored.
The production constructor uses the same listener implementation with a no-op
observer. This is orchestration coverage without new native hardware acceptance.
Website review: no additional guide update needed; this restores the existing
settling/reconciliation guarantee without changing setup or user controls.


## Coordinated whole-flow repair, 2026-10-13

This supersedes the earlier completion-time fence: notifications inside a read
window are retained as invalidations, not discarded as old volume. Tests below
are permanent in the normal suites and use the production coordinator, native
port adapter, callback HTTP listener and runtime orchestration with mocked audio.

| Whole-flow race | Permanent regression | Required result |
| --- | --- | --- |
| Local input changes while a GET is in flight | `coordinated_local_input_during_read_remains_authoritative` | Settling, health and output reads retain 70 instead of writing sampled 60; queued input then reaches speaker and publication. |
| New speaker notification overlaps a GET | `coordinated_notifications_during_get_trigger_fresh_observation` | In all three read paths, sampled 60 is superseded by a fresh observation of notified 70 without periodic polling. |
| Older handler completes after newer handler | `coordinated_handlers_cannot_reverse_arrival_order` | Delayed 20 cannot overwrite delivered 70. |
| Health poll wins over an old queued callback | `coordinated_health_reads_fence_old_callbacks_and_retain_overlaps` | Fresh 60 is not replaced by queued 20. |
| Dropped session leaves sockets/tasks alive | `coordinated_listener_drop_releases_socket_and_pending_handler` | Accept socket can be rebound and a child blocked in read is closed. |
| Consumed navigation response outlives cancellation | `settings-navigation.test.mjs` and `navigation-ordering.spec.ts` | Ordinary Settings or newer Updates survives delayed startup Diagnostics on macOS, Windows and Linux layouts. |

The six original whole-flow reproductions failed on the pre-repair PR head.
Each permanent regression also fails when its corresponding protection is disabled;
those deliberate failures are distinct from the final fixed-code test results.
Additional coverage verifies SEQ replay, maximum-to-1 wrap, SID reset and stale
old-SID packets, and preserves the earlier timer-first/notification-first, local
apply/publication and delayed socket-handler tests. Assertions that previously
required an overlapping raw notification now require a retained invalidation
followed by the correct fresh state, which is the stronger behavioral contract.

The navigation browser fixture holds startup IPC after consumption and releases
it only after a newer revision is delivered; it uses no timing guess to choose
the ordering. Native actions and cancellation revisions also have Rust tests.
Website guides were reviewed and updated for newer-intent precedence. Existing
native acceptance records describe earlier builds: this coordinated repair has
portable orchestration and browser coverage, not a fresh Windows/Ubuntu hardware
run. Native OS reads/writes are not claimed to be one atomic hardware transaction.

### Warm navigation acknowledgement

Native regression `warm_navigation_acknowledgement_survives_frontend_restart`
checks warm delivery cleanup and an older acknowledgement racing a newer request.
Browser coverage repeats the startup consumer after warm delivery while keeping
the native preview backend alive on all three layouts. Manual reproduction: open
Diagnostics from the tray while Settings is running, navigate elsewhere, recreate
the WebView within the same native process and confirm Diagnostics is not replayed.
A full preview document reload resets its mock native state, so the regression
retains that backend explicitly; actual native WebView recreation is not automated.
