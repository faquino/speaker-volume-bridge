# ADR 0908: A speaker at volume 0 is silent, so its mute is not exchanged there

**Status:** Accepted (fork decision, 2026-12-06)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

On the target PC (Windows 11, a Sonos Ray over optical, two-way synchronization, **Synchronize
mute** on, the Balanced curve):

- Windows 11 mutes its output by itself when the level reaches 0, both with the volume keys and
  with the slider. **Mute speaker at zero volume** made no difference: the mute came from Windows.
  Windows does not mute its output when two-way synchronization lowers the level to 0 to follow
  the speaker (verification matrix K7, 2026-12-07).
- The volume keys arrive as `User` events (spike check G3 in
  [the session 0 spike](../fork/session0-spike.md)). So Windows' own mute at 0 cannot be told apart
  from the mute key. Only the level tells them apart.
- **Synchronize mute** forwarded that mute, so the Ray sat at volume 0 *and* muted. The Ray's
  status light does not show that: it is green at volume 0 whether or not the Ray is muted
  (verification matrix K1 and K10, 2026-12-07). The Sonos app shows the mute.
- The Ray's firmware treats that state differently. Measured on the target PC:
  - One touch of volume up while muted at 0 unmutes it and jumps to 15. With Balanced, two-way
    synchronization then took Windows to 45%.
  - From volume 0 unmuted, the same touch steps to 2 (Windows 8%).
  - A touch of volume down while muted at 0 unmutes it, and two-way synchronization copied that
    unmute to Windows: Windows stayed at 0 but lost its mute icon.
- The Windows endpoint volume does not attenuate the optical stream (spike check G2), so the
  Windows level cannot silence it. Windows' mute does not silence it either (verification matrix
  K13, 2026-12-07). At speaker volume 0 the speaker is assumed silent, and its mute adds nothing
  audible.

Turning **Synchronize mute** off does not help: in two-way mode every confirmation still applied
the speaker's mute to the computer (documented upstream in the guide's Devices page), so Windows'
own mute was undone about 0.5 s later by the read after the gesture.

## Decision

Mute is not exchanged at speaker volume 0, in either direction. Both rules live in
`Synchronizer` (`crates/synchronization/src/lib.rs`).

**(a) Computer to speaker** (`handle_local`). The mute request is sent under the same condition
as before (`synchronizeMute` or `muteSpeakerAtZeroVolume`), and its value becomes:

```text
muted = (local.muted && desired > 0) || (muteSpeakerAtZeroVolume && local.volume == 0)
```

`desired` is the speaker volume requested by the same change, after the curve and the cap. The
same value is recorded as the pending mute.
- At a computer volume that maps to speaker volume 0 (0% and 1% with Balanced), the computer's
  mute is not forwarded: the request says "not muted". It is sent rather than skipped, so a speaker
  left muted by an earlier step is unmuted. That happens when a muted computer is dragged down to
  0, or when Windows reports its mute one step before the level reaches 0.
- **Mute speaker at zero volume** keeps its meaning: computer volume 0% mutes the speaker. At
  computer 1% (speaker 0 with Balanced) it does not.
- The volume request is still sent before the mute request, as upstream does.

**(b) Speaker to computer** (`handle_confirmed`, two-way mode only). When the confirmed speaker
volume is 0 and the computer's state was observed with the confirmation, the computer keeps its
observed mute:

```text
applied mute = observed.muted    when confirmed.volume == 0 and the computer was observed
               confirmed.muted   otherwise
```

- The condition is the **confirmed speaker volume**, not the computer volume, its mapping or the
  cap. A rule keyed on the computer side would keep the computer muted while the speaker plays,
  for example with the highest speaker volume set to 0 or with an edited curve.
- It applies to every confirmation: the read after a gesture, startup and restarts, an output
  change, health reads, polls and events. It does not depend on **Synchronize mute** or **Mute
  speaker at zero volume**: at speaker volume 0 the computer's mute is inaudible, and overwriting
  it only undoes Windows' own mute.
- An output that cannot be observed still takes the speaker's mute, as before.
- The synchronizer still records the speaker's real mute as its confirmed state.

**(a) and (b) ship together.** Every speaker read goes through `handle_confirmed`. With (a)
alone, the read after each gesture would apply "not muted" and undo Windows' own mute at 0.

**Plumbing.** `SyncEvent::SonosConfirmed.observed_local` becomes `Option<LocalAudioState>`. The
coordinator already had that state (`LocalAudioPort::observe`) and passes it whole. The volume
part still uses only its volume (ADR 0024's fork section).

**No new setting.** There is no configuration, schema, IPC or UI change.

**Rejected:**
- **Sending the mute request before the volume request.** It would close the case in Consequences
  ("raising a muted computer from 0") only if the Ray's `SetVolume` leaves its mute alone, which
  nobody has checked. If `SetVolume` unmutes, the reorder would break the mute key at every level.
- **Correcting a speaker found at volume 0 and muted.** That would write the speaker in response to
  a speaker reading. Two-way startup never writes the speaker (ADR 0008), and the correction would
  also undo a deliberate mute at 0 from the Sonos app.

## Consequences

**Behavior changes.**
- At speaker volume 0, a mute or unmute from the Sonos app, or from a touch on the speaker, no
  longer reaches the computer, and the computer's mute no longer reaches the speaker.
- Confirmed on the target PC (verification matrix K1-K4, 2026-12-07): the keys or the slider to 0
  leave the Ray at volume 0 and not muted, as the Sonos app shows, while Windows stays muted. One
  touch of volume up gives Ray 2 and Windows 8%, unmuted. A touch of volume down at 0 changes
  nothing. The Ray's status light cannot tell this from the earlier behavior: it is green at
  volume 0 whether or not the Ray is muted.
- With the highest speaker volume at 0%, the computer's mute is never sent, except through **Mute
  speaker at zero volume** at computer 0%.
- With **Mute speaker at zero volume** on, the speaker is muted at computer 0% by choice, and the
  Ray's jump to 15 on a touch of volume up remains. A touch of volume down at 0 unmutes the speaker,
  and the app does not mute it again until the computer next changes. New: the read after a
  gesture no longer mutes the computer at 0; it keeps its own mute.

**Known limits.**
- **A speaker already at volume 0 and muted stays so** across a two-way start or a restart (a
  settings save), with the jump to 15, until the computer's volume or mute next changes. That
  covers a speaker left so by an earlier build, by the Sonos app, or by switching
  **Mute speaker at zero volume** while at 0. A one-way start corrects it at once, because it
  sends the computer's state. Both corrections need **Synchronize mute** or **Mute speaker at zero
  volume** on. With both off no mute is ever sent: the speaker stays muted until the Sonos app or
  its own controls unmute it (one touch on the Ray does). If the computer raises the speaker volume
  first, two-way mode then mutes the computer as well, assuming `SetVolume` leaves the speaker's
  mute alone (unchecked, see Rejected).
- **Diagnostics "Mute"** shows the speaker's mute after each read and the computer's while a change
  is in progress. Expected with **Mute speaker at zero volume** off: at Windows 0 it shows "Muted",
  then "On" about 0.5 s later, while Windows shows muted. Seen on the target PC (K1, 2026-12-07):
  "On" while Windows showed muted; whether "Muted" showed first was not noted. Labelling the row
  "Speaker mute" is a possible follow-up.
- **Raising a muted computer from 0 without unmuting it**, if some control allows it: the volume
  request reaches the speaker one round trip before the mute request. A short burst is possible,
  because Windows' mute does not silence the optical stream (K13). Not reproduced on the target
  PC: the quick-settings slider and the Volume mixer both unmute Windows when raised from 0 (K8,
  2026-12-07). Not mitigated (see Rejected).
- **If Windows reports its mute one step before the level reaches 0**, the speaker is muted at
  volume 1 and unmuted at 0 a moment later. Whether Windows does that was not determined: the
  Ray's status light cannot show it, because it turns green at volume 0 anyway (K9, 2026-12-07).
- **Assumption:** speaker volume 0 is silent. Measured on the Ray only.

**Platforms.** The rules are platform-independent. Whether macOS or Ubuntu mute their output by
themselves at 0 has not been measured. Where they do not, nothing changes except that a mute set
at speaker volume 0 is no longer exchanged.

**Tests.** Each file fails without the change, except the guards noted:
- `crates/synchronization/tests/speaker_zero_mute.rs`: the mute request for each computer state,
  including computer 1% and a highest speaker volume of 0; **Mute speaker at zero volume** with
  **Synchronize mute** on and off; and a table of confirmations at and above speaker volume 0, with
  and without an observed computer state, for every observation source, both mute settings and
  both modes.
- `crates/integration/tests/speaker_zero_mute.rs`: the coordinator against a speaker modelled on the
  measured Ray and an output modelled on Windows 11. It covers three callback orders for Windows'
  mute at 0, the touch up after it, the speaker's mute at 0 never reaching the computer at startup
  or by event (a mute from the Sonos app, then a touch down), a muted computer dragged through 0, **Mute speaker at zero volume**, and one-way
  mode. Guards: mute above speaker volume 0 still travels both ways, and an output that cannot be
  observed takes the speaker's mute.
- `runtime::lifecycle::tests` (fork section "ADR 0908"): the production supervisor against the
  loopback speaker, which now keeps a mute, applies `SetMute` and sends real NOTIFY requests to the
  session's callback. It covers Windows' own mute at 0, a start and a settings restart at 0 in both
  mute combinations, a one-way start at 0, and the measured touches at 0. Guard: a start above
  speaker volume 0 still takes the speaker's mute.
- Mutated versions of both rules and of the two coordinator call sites were each caught by these
  tests, including a version that drops rule (b) for events only. The pending mute value is not read anywhere, so a mutant there cannot be observed.

Manual checks on the target PC are in the verification matrix.

**Relations.**
- ADR 0008: two-way startup still reads only; (b) narrows what it applies.
- ADR 0017: the local adapter skips properties that are already equal, so (b) never writes the
  local mute.
- ADR 0024: the read after a gesture; its fork section defines `observed_local`.
- ADR 0902 and the session 0 spike: checks G2 and G3.

**Upstream-file hooks:**
- `crates/synchronization/src/lib.rs`: the `observed_local` type; the mute expression in
  `handle_local`; the mute at speaker volume 0 in `handle_confirmed`; two test edits that build
  `observed_local` from a full local state.
- `crates/integration/src/lib.rs`: `observed_local: baseline` in `read_confirmation` and
  `on_sonos_event`.
- Docs: `docs/architecture.md`, `docs/how-it-works.md`, `docs/state-machine.md`, the fork section
  of ADR 0024, `docs/decisions/README.md`, and the guide pages `Devices.md`, `Volume-Settings.md`,
  `Diagnostics-and-Troubleshooting.md` and `Settings.md`.
