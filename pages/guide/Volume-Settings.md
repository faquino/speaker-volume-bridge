---
layout: guide
---

# Volume settings

The **Volume** page controls synchronization direction, safety limits, and how computer volume maps to Sonos volume.

## Two-way synchronization

When enabled, confirmed Sonos volume changes can update the computer output. Confirmed Sonos mute is applied as well, except while the speaker volume is 0. On the first successful connection, Sonos state is applied locally.

When disabled, the bridge runs computer to Sonos only. Sonos observations still confirm connection health, but they do not change the computer output. On the first successful connection, the computer state is sent to Sonos.

The current treatment of computer output volume is being discussed in [issue #74](https://github.com/MiguelTVMS/speaker-volume-bridge/issues/74).

## Repeated callbacks and volume feedback

In v{{ site.data.release.version }}, repeated or overlapping notifications from the app's own computer-volume writes are kept from becoming new Sonos commands on macOS and Ubuntu. The app also skips computer volume and mute writes when the requested property already matches. This protection is automatic and does not pause listening for other volume changes.

A computer-volume change at connection time remains expected with two-way synchronization enabled. If volume keeps moving after you stop adjusting it, follow [Diagnostics and troubleshooting](/guide/Diagnostics-and-Troubleshooting.html).

## Mute speaker at zero volume

When enabled, moving computer volume to 0% also mutes the speaker. Raising the computer volume to a level that still maps to speaker volume 0 (1% with **Balanced**) unmutes the speaker. Above that, it is unmuted through normal synchronization, provided the computer itself is not muted.

When disabled, the speaker is not muted at computer volumes that map to speaker volume 0, even when the computer mutes itself there, as Windows 11 may do. The difference matters on a speaker's own controls. Measured on a Sonos Ray: muted at volume 0, one touch of volume up jumps to 15 (the computer follows to 45% with **Balanced**); unmuted at 0, it steps to 2. With this option on, a touch of volume down at 0 unmutes the speaker, and it stays unmuted until the computer's volume or mute next changes.

If the speaker is already muted at volume 0 when the app connects in two-way mode, for example after you turn this option off at 0, it stays muted until the computer's volume or mute next changes, provided **Synchronize mute** or this option is on. With both off, the app sends no mute at all, so unmute the speaker in the Sonos app or with the speaker's own controls. Until then, if the computer raises the speaker volume, two-way synchronization may also mute the computer.

In v{{ site.data.release.version }}, this option also sends the computer's mute state with local changes even when **Synchronize mute** is off, except at computer volumes that map to speaker volume 0, as described above. Turn both options off to stop computer-to-Sonos mute commands. Sonos-to-computer mute follows **Two-way synchronization**, except while the speaker volume is 0. See [Devices](/guide/Devices.html).

## Highest speaker volume

This is a safety cap for volume commands sent by the bridge to Sonos. The default is 55%. It does not prevent another controller or the speaker itself from setting a higher volume.

Start conservatively, especially with powerful speakers, amplifiers, or unfamiliar volume mappings. Raising the computer volume to 100% never authorizes the bridge to exceed this cap.

## Volume feel

| Choice | Behavior | Good starting point |
| --- | --- | --- |
| Balanced | Gives more control at lower levels and rises more gently | Normal desktop listening |
| Direct | Keeps Sonos volume close to the computer percentage, subject to the cap | Users who want similar numbers on both sides |
| Scaled | Maps the full 0% to 100% computer range across 0% to the selected maximum | Using the full range of keyboard or system controls |

In v{{ site.data.release.version }}, the Balanced curve reaches 55% Sonos volume when the computer reaches 100%. The highest-volume setting can lower that result, but raising the cap above 55% does not raise the Balanced curve. Choose Direct or Scaled if you need the selected maximum to be reachable above 55%.

## Test speaker volume

The test reads the speaker's current volume and writes the same value back. It verifies that the selected device accepts a volume command without intentionally making the speaker louder or quieter.

If the test fails, check [Diagnostics and troubleshooting](/guide/Diagnostics-and-Troubleshooting.html).

## Rapid adjustments

During rapid keyboard or slider adjustments, the bridge sends the latest volume
instead of replaying every intermediate value. In two-way mode, delayed speaker
updates are deferred while the computer adjustment settles. A final speaker read
then reconciles both sides, including the selected mapping and volume cap. Mute
changes take effect immediately. A simultaneous adjustment from another speaker
controller may therefore appear after a brief settling interval.

If you adjust volume again while the bridge is checking the speaker, the newer
adjustment takes priority. Overlapping speaker notifications cause a fresh check
so an older read does not become the final state.
