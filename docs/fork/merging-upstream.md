# Merging upstream

Fork-only. This is the checklist for merging upstream
[MiguelTVMS/speaker-volume-bridge](https://github.com/MiguelTVMS/speaker-volume-bridge) `develop`
into the fork's `develop`. It was checked against the code on 2026-11-16.

Fork code lives in new files where possible. Upstream-owned files carry small hooks. Each fork ADR
lists its hooks in the last bullet of its Consequences. This page groups those hooks by file and
says what to check after a merge.

## 1. Prepare

Once per clone:
- Add the remote: `git remote add upstream https://github.com/MiguelTVMS/speaker-volume-bridge.git`.
- Run `gh repo set-default` and choose the fork, so `gh pr` and `gh workflow` never act on upstream.

For each merge, in Git Bash:

```sh
git fetch upstream
git switch develop
git pull --ff-only origin develop
git switch -c chore/merge-upstream-<upstream version>
```

Before merging, look at what upstream changed:

```sh
git log --oneline HEAD..upstream/develop                        # upstream commits to take
git diff --diff-filter=M --name-only upstream/develop...HEAD     # upstream files the fork changed
comm -12 <(git diff --name-only HEAD...upstream/develop | sort) \
         <(git diff --diff-filter=M --name-only upstream/develop...HEAD | sort)  # changed by both
git diff --diff-filter=A --name-only HEAD...upstream/develop -- .github/workflows  # new workflows
git diff --diff-filter=A --name-only HEAD...upstream/develop -- docs/decisions     # new ADRs
```

- Compare the second list with section 3. Add any file that section 3 misses.
- Files changed by both sides are where conflicts and silent breaks are likely. Read upstream's
  change to each one: `git diff HEAD...upstream/develop -- <file>`.
- Read every new upstream ADR. Section 8 says when one affects a fork ADR.

## 2. Merge

```sh
git merge --no-ff upstream/develop
```

- Resolve each conflict by taking upstream's code and re-applying the fork hook from section 3.
  Do not keep the fork's older copy of the upstream code around a hook.
- `Cargo.lock`: take upstream's file, then let cargo add the fork's dependencies back. During this
  merge, `--theirs` is upstream.
  ```sh
  git checkout --theirs Cargo.lock
  cargo check -p speaker-volume-bridge --features machine-service
  git add Cargo.lock
  ```
- `ui/package.json` and `ui/pnpm-lock.yaml`: the fork does not change them. Take upstream's.
- Finish the merge commit, then run the checks in section 6. Fix failures in separate commits on the
  same branch.

## 3. Upstream files the fork changes

This is the output of `git diff --diff-filter=M --name-only upstream/develop...HEAD` on 2026-11-16.

### Shell (`src-tauri/src`)

- `lib.rs`
  - Fork: `mod host` and `mod session_gate`; `mod machine_service`, behind
    `cfg(all(windows, feature = "machine-service"))`; a `compile_error!` for `machine-service` off
    Windows; `machine_service::run_from_args` in `run()`, after `configure_identity` and before
    `run_normal`; `host::start_sync_workers` in `setup`, in place of `start_runtime` and
    `night_schedule::start`; `host::route` around `tauri::generate_handler!`.
  - Check: anything upstream adds to `setup` that synchronizes or touches the speaker belongs in
    `host::start_sync_workers` (`src-tauri/src/host.rs`). That function also installs the session
    gate. When the tray is a client, it returns before the gate and the workers. Code anywhere else
    in `setup` also runs in a tray client. A new command needs a classification (section 4). Keep
    the `generate_handler!` list as plain names separated by commas: the classification test reads
    it from the source up to the first `]`.
- `runtime.rs`
  - Fork: `restart`, `run_supervisor`, `run_session` and `update_snapshot` take any `SyncHost`
    instead of an `AppHandle`. They use `app.app_state()`, `app.refresh_tray()` and
    `app.refresh_speaker_controls()`. `SpeakerSetting` derives `Serialize`. `status_name` has arms
    for `SessionPaused` and `ServiceUnavailable`.
  - Fork, lifecycle hooks from `src-tauri/src/runtime/lifecycle.rs`
    ([ADR 0904](../decisions/0904-reconnect-and-subscription-release.md)):
    - `mod lifecycle;`;
    - in `run_supervisor`, `lifecycle::Backoff` replaces the doubling delay, and a `SessionTrace`
      is released after every session, including a cancelled one;
    - in `run_session`, the `trace` parameter, `trace.subscribe` in place of both
      `gena.subscribe` calls (the first SUBSCRIBE and the one after a lost subscription), and
      `trace.in_loop` at the top of each event loop pass;
    - `lifecycle::attach_audio` in place of `create_audio`. Outside tests it only calls
      `create_audio`; a test host uses it to replace the output.
  - Fork, address hooks from `src-tauri/src/runtime/address.rs`
    ([ADR 0905](../decisions/0905-speaker-address-and-pipe-flow.md)):
    - `pub(crate) mod address;`;
    - in `run_session`, `address::with_saved` before resolving the speaker and
      `address::remember` after it;
    - `resolve_located` holds what `resolve_device` did and returns the `DiscoveredDevice`;
      `resolve_device` maps it to the device;
    - `resolve_network_device` returns the `DiscoveredDevice` and discovers through
      `address::discover`.
  - Check: if upstream changes how the speaker is resolved, the session still learns the address
    the speaker answered at and passes it to `address::remember`. The test
    `a_speaker_found_at_a_new_address_is_saved_without_a_restart` must pass.
  - Fork, session checks from `src-tauri/src/runtime/session_check.rs`
    ([ADR 0907](../decisions/0907-session-speaker-identity-and-callback.md)):
    - `mod session_check;`, and the "runtime generation started" line in `RuntimeManager::restart`;
    - in `run_session`, the `SpeakerIdentity` built after the synchronizer and passed to
      `DeviceSonosPort`, and the `CallbackRoute` built after the listener;
    - in the event loop, `route.ensure` at the top of the health branch, an idle branch on
      `identity.next_at()`, a guard on the renewal branch so that a new SUBSCRIBE waits for a key
      gesture to be sent, `renew_at = Instant::now()` after a refused renewal, and
      `session_check::may_subscribe` before a SUBSCRIBE after a lost subscription;
    - `DeviceSonosPort` has an `identity` field: `before_request` before each request,
      `after_read` after a read;
    - `From<IntegrationError> for RuntimeError` maps the port's `OTHER_SPEAKER` error to
      `SonosUnavailable`.
  - Check: every speaker read and write a session makes still goes through `DeviceSonosPort`; GENA
    requests do not. If upstream adds another read or write path from `run_session`, it calls
    `identity.before_request` first; another SUBSCRIBE path calls `session_check::may_subscribe`
    first. The tests in `runtime::lifecycle::tests` must pass.
  - Check: new code in these functions calls the `SyncHost` methods, not `AppHandle`, `Manager`
    or `tray::`. The compiler flags most of it. If upstream restructures either loop, keep the
    release before the next attempt or return, every SUBSCRIBE going through `trace.subscribe`,
    `trace.in_loop` at the top of the event loop, and the wait from `backoff.after(uptime)`. `lifecycle::Backoff` reuses `INITIAL_RECONNECT_DELAY` and
    `MAX_RECONNECT_DELAY` from `runtime.rs`. If upstream changes the reconnect delays itself,
    reconcile them with `lifecycle::Backoff`. The tests in `runtime::lifecycle::tests` must pass.
- `night_schedule.rs`
  - Fork: `start`, `publish` and `notify_saved` take any `SyncHost`. Notifications go through
    `app.notifications_permitted` and `app.notify`. Each tick skips while `app.session_paused()`,
    checked after taking the speaker gate
    ([ADR 0901](../decisions/0901-session-gated-runtime.md)). `start` hands the worker to
    `host::abort_on_stop`. `ScheduleStatus` derives `Deserialize`, `PartialEq` and `Eq`.
  - Check: the paused check stays right after `state.speaker_gate.lock()` in the tick loop.
    `abort_on_stop` still receives the spawned worker. New `ScheduleStatus` fields deserialize.
- `state.rs`
  - Fork: `UiStatus::SessionPaused` and `UiStatus::ServiceUnavailable`; `Deserialize` on `UiStatus`
    and `UiSnapshot`; the `stopping` notifier, woken by `stop_runtime`; `start_runtime` takes any
    `SyncHost` and returns early while `app.session_paused()`; `pause_runtime`.
  - Check: a new `UiStatus` variant needs arms in `runtime::status_name` and
    `tray::connection_state`, which the compiler finds, and a label decision in
    `ui/src/connection.ts`, which it does not. A new `UiSnapshot` field must deserialize, because
    trays mirror the snapshot. If upstream changes `start_runtime` or `stop_runtime`, keep the
    paused guard and `stopping.notify_waiters()`.
- `tray.rs`
  - Fork: the Night schedule toggle, the speaker switches and the speaker settings go through
    `host::enable_night_schedule`, `host::set_speaker_setting` and `host::speaker_settings`. These
    forward to the service in client mode. The status line shows `session_gate::PAUSED_MESSAGE` and
    `host::SERVICE_UNAVAILABLE`. `connection_state` maps both statuses to disconnected.
  - Check: a new tray action that reads or writes the speaker, or calls a command, needs a wrapper
    in `host.rs`. Without one, a tray client acts on the speaker by itself.
- `commands.rs`
  - Fork: most commands the service runs are split into the Tauri wrapper and a `pub(crate)` `*_on`
    or `*_of` function that takes a `SyncHost` or an `&AppState`.
    `src-tauri/src/machine_service/dispatch.rs` calls the same functions. `snapshot_of` and
    `build_diagnostics` are `pub(crate)`. `save_configuration_on` takes the autostart update as a
    closure; the service passes one that does nothing.
  - Check: upstream changes to a forwarded command's body go into its `*_on` or `*_of` function,
    not into the wrapper. `discover_sonos`, `list_audio_outputs` and `export_diagnostics` have no
    such function: `dispatch.rs` repeats their short bodies. A changed parameter also changes in
    `dispatch.rs`, and in `machine_service/client.rs` for `save_configuration` and
    `set_schedule_notifications`, whose arguments the tray reads, and for the requests the tray
    builds itself (`enable_night_schedule`, `set_speaker_setting`). `reset_configuration` has its
    own service version in `dispatch.rs`, which keeps the speaker and the fixed output; mirror
    upstream changes to `reset_configuration` there.
  - Fork ([ADR 0905](../decisions/0905-speaker-address-and-pipe-flow.md)):
    `save_configuration_on` calls `runtime::address::keep_learned` after it copies the Night Mode
    fields, so a save keeps the speaker address the runtime learned.
  - Check: if upstream reworks `save_configuration_on`, the call stays after the configuration is
    built from the form and before it is persisted. The tests
    `a_save_keeps_the_learned_address_of_the_same_speaker` and
    `a_save_keeps_the_address_the_service_learned` must pass.
- `logging.rs`
  - Fork: the appender comes from `tracing_appender::rolling::Builder`, so an unopenable log file is
    an error, not a panic. `max_log_files` keeps the newest 14 daily files. Two tests. The service
    uses the same `initialize`.
  - Check: if upstream changes the appender, keep both properties and the
    `speaker-volume-bridge.log` prefix, which the runbook names.
- `demo.rs`
  - Fork: the simulated speaker gives each SUBSCRIBE its own SID. A renewal with another SID gets
    412. Only an UNSUBSCRIBE with the current SID ends the subscription. One test.
  - Check: keep per-subscription SIDs if upstream changes the demo's GENA handling. The runtime
    releases every session's subscription, and with one shared SID a stopped generation's
    UNSUBSCRIBE would end its replacement's subscription.

### Build

- `src-tauri/Cargo.toml`
  - Fork: the `machine-service` feature (`dep:windows-service`, `tokio/signal` and the `windows`
    features `Win32_System_Console`, `Win32_Security`, `Win32_Security_Authorization` and
    `Win32_System_Pipes`); the optional `windows-service = "0.8.1"`; `Win32_System_RemoteDesktop`
    and `Win32_System_Threading` in the always-on `windows` features, added for the session gate;
    `if-addrs = "0.15"`, the version `crates/sonos` uses, for the list of this computer's addresses
    ([ADR 0905](../decisions/0905-speaker-address-and-pipe-flow.md)).
  - Check: re-add the two always-on features if upstream rewrites that line. If upstream moves
    `crates/sonos` to another `if-addrs` version, move this one with it. `windows` and
    `windows-core` stay on the same 0.62.x version: the root `Cargo.toml` requires both as
    `"0.62.2"`, and `src-tauri/Cargo.toml` requires `windows-core = "0.62.2"`. `windows-service`
    0.8.1 uses `windows-sys` 0.61.2, not the `windows` crate, so that rule does not apply to it. The
    Tauri CLI writes build features into this file; `scripts/fork/build-windows-service.ps1`
    restores it.
- `Cargo.lock`
  - Fork: adds `windows-service` 0.8.1 and `widestring` 1.2.1. Some crates resolve different
    `windows-sys` and `windows-core` versions than upstream's file.
  - Check: resolve it as in section 2, then run the `cargo tree` check in section 6.

### Installer

- `src-tauri/windows/installer.nsi`
  - Fork: both `CheckIfAppIsRunning` calls, in `Section Install` and `Section Uninstall`, pass
    `"$INSTDIR\${MAINBINARYNAME}.exe"` instead of the bare file name. With the bare name, a running
    app could go undetected and the file copy then failed.
  - Check: both call sites still pass the full path. Section 5 lists what `service-hooks.nsh` needs
    from the template.

### Crates

- `crates/synchronization/src/lib.rs` and `crates/integration/src/lib.rs`
  - Fork: the snap-back fix, recorded in a fork section of upstream's
    [ADR 0024](../decisions/0024-volume-gesture-settling.md). `SyncEvent::SonosConfirmed` carries
    `observed_local`. The coordinator fills it from `LocalAudioPort::observe`.
    `Synchronizer::local_volume_for` keeps an observed local volume that already maps to the
    confirmed speaker volume, ignoring the cap. Tests:
    `regression_quantized_confirmation_does_not_snap_local_volume_back` (integration),
    `confirmation_keeps_an_observed_local_volume_that_already_maps_to_it` and
    `cap_correction_still_applies_to_an_observed_local_volume` (synchronization).
  - Check: a new `SonosConfirmed` construction needs `observed_local`; the compiler finds it. If
    upstream changes two-way confirmation or the mapping, the three tests must still pass. If
    upstream fixes the same bug its own way, take upstream's fix, keep the tests that still apply,
    and merge the ADR 0024 section into upstream's text.
  - Fork: no mute exchange at speaker volume 0
    ([ADR 0908](../decisions/0908-speaker-zero-mute.md)). `observed_local` is an
    `Option<LocalAudioState>`, and the coordinator passes its whole `baseline`. In
    `Synchronizer::handle_local` the mute request is
    `(local.muted && desired > 0) || (mute_at_zero_volume && local.volume == 0)`, also for the
    pending mute. In `handle_confirmed`, two-way `ApplyLocal` keeps the observed local mute when the
    confirmed speaker volume is 0. Both are marked `Fork (ADR 0908)`. Tests:
    `crates/synchronization/tests/speaker_zero_mute.rs`,
    `crates/integration/tests/speaker_zero_mute.rs` and the ADR 0908 section of
    `src-tauri/src/runtime/lifecycle/tests.rs`.
  - Check: if upstream changes how the mute request is built, how two-way confirmation applies
    mute, or the mute settings, keep both rules and run the three test files. A new mute source
    (another setting or platform rule) must still leave mute alone at speaker volume 0.
- `crates/domain/src/audio.rs` and `crates/domain/src/mapping.rs`
  - Fork: the range check on stored volumes. It has no fork ADR: it restores the 0..=100 rule the
    types already state. `NormalizedVolume` and `SonosVolume` deserialize through `new`
    (`serde(try_from = "u8", into = "u8")` in place of `serde(transparent)`), so a volume above 100
    in a configuration file or a pipe request is a read error. Before, such a curve point or
    `capped_linear` maximum passed `VolumeMapping::validate` and `VolumeMapping::to_sonos`
    panicked, which ends the machine service. `to_sonos` now returns an error instead of calling
    `expect`. Tests: `regression_a_stored_volume_above_100_is_refused` (domain) and
    `regression_a_stored_mapping_above_100_is_refused_not_a_panic` (`src-tauri/src/config.rs`).
  - Check: both types still refuse a value above 100 when deserialized, also a volume type that
    upstream adds. If upstream adds the range check itself, take upstream's and keep the tests.
- `crates/sonos/src/discovery.rs`
  - Fork: `discovery_bind_addresses` uses `map_or_else` in place of `map(..).unwrap_or_default()`.
    Clippy 1.100, which the fork's CI runs as stable, refuses the old form (`map_unwrap_or`).
  - Check: take upstream's version if upstream changes these lines. The fork's CI must pass clippy.
- `crates/sonos/src/client.rs`
  - Fork: `Deserialize` on `FeatureAvailability`, `SpeakerCapabilities` and `SpeakerSettings`, so a
    tray can read them from the pipe.
  - Check: a type that upstream adds inside `SpeakerSettings` also derives `Deserialize`. The
    compiler finds a missing one.

### Frontend (`ui/src`)

- `connection.ts` and `connection.test.mjs`
  - Fork: the labels for `sessionPaused` ("Paused: another user session is active") and
    `serviceUnavailable` ("Synchronization service unavailable"), and a test for each.
  - Check: the labels still match `session_gate::PAUSED_MESSAGE` and `host::SERVICE_UNAVAILABLE`,
    which the tray shows.
- `main.ts`
  - Fork: the optional `configurationRevision` on `Snapshot`. `save_configuration` sends
    `baseRevision`, the revision the form was rendered from. `refreshConfiguration` redraws the form
    on `configuration-changed` unless the form is busy. A busy form is marked stale instead, and the
    next save reloads all settings.
  - Check: if upstream adds form state that means busy (a drag, a pending timer, a write in flight),
    add it to the `busy` check in `refreshConfiguration`. A new `save_configuration` call sends
    `baseRevision` too. Without it, the tray uses its own latest revision and cannot detect a stale
    form. Run the Playwright suite when this file conflicted.
  - Fork ([ADR 0905](../decisions/0905-speaker-address-and-pipe-flow.md)): `schedulePushRefresh`
    does not raise `editRevision`; `refreshSpeakerSettings` runs one reading at a time and applies
    it with `canApplySpeakerReading`; `refreshAllSettings` numbers its speaker reading with
    `speakerReadRequest` and draws `newerConfiguration(next, snapshot)`.
  - Check: a new path that reads the speaker settings numbers its reading and applies it the same
    way. A new `editRevision++` belongs to user edits and writes only, never to notices. A new path
    that draws a snapshot read before an await keeps the newer configuration the same way. The
    Playwright tests in `settings-refresh.spec.ts` must pass.
- `refresh-state.ts` and `refresh-state.test.mjs`
  - Fork: `canApplySpeakerReading`, `newerConfiguration` and their tests.
- `demo-backend.ts` and `preview.ts`
  - Fork: the `readDelay` option, which makes each device read of the browser preview slow; the
    `revisions` option, which gives the preview's settings a revision and refuses a save against an
    older one; and the `preview_change_elsewhere` command, which makes a change from elsewhere.
  - Check: the preview's reads of the snapshot return `shown()`, and every command that changes the
    configuration and returns the snapshot returns `changed()`, also commands that upstream adds.

### Docs

- `docs/architecture.md`, `docs/how-it-works.md`, `docs/state-machine.md` and `docs/development.md`
  - Fork: paragraphs on `SyncHost`, the machine service, the session gate, subscription release and
    reconnect delays, log retention, the snap-back fix, the saved speaker address and the
    settings-window refresh (ADR 0905, in `architecture.md` and `how-it-works.md`), the
    session's speaker and callback checks (ADR 0907, in the same two files), the refusal of stored volumes above
    100 (in the same two files), and no mute exchange
    at speaker volume 0 (ADR 0908, in `architecture.md`, `how-it-works.md` and
    `state-machine.md`).
  - Check: each fork paragraph stays next to the upstream text it qualifies. If upstream rewrites
    that text, rewrite the fork paragraph against the new text.
- `docs/decisions/0024-volume-gesture-settling.md`
  - Fork: the section "Quantized confirmations keep the observed local volume" (with its ADR 0908
    sentence) and the changed sentence on mapping quantization.
  - Check: as for the crates above.
- `pages/guide/`
  - Fork: `Diagnostics-and-Troubleshooting.md` (the speaker's volume dip when audio starts, the
    live input format of ADR 0906, and the Mute row and mute at speaker volume 0 of ADR 0908);
    `Speaker-Settings.md` (ADR 0906); `Devices.md`, `Volume-Settings.md` and `Settings.md`
    (ADR 0908).
  - Check: each fork sentence stays next to the upstream text it qualifies. Guide edits need no
    regeneration: the Markdown alternates are built from `pages/*.html` only, and the sitemap lists
    page addresses without dates.
- `docs/decisions/README.md`
  - Fork: the "Fork decisions" section at the end.
  - Check: it stays last, after upstream's list.
- `docs/verification-matrix.md`
  - Fork: dated fork sections at the top.
  - Check: keep every section from both sides. Many upstream sections have no date. Keep the dated
    sections, upstream's and the fork's, at the top, newest first.

## 4. Upstream changes that break fork-only code

These need attention even when the merge has no conflict.

- **A new command.** `every_registered_command_is_classified_once` in
  `src-tauri/src/machine_service/client.rs` fails until the command is in exactly one list:
  - `ipc::FORWARDED` in `machine_service/ipc.rs`, with an access level in `ipc::access` and an arm
    in `machine_service/dispatch.rs`, for a command that reads or changes the speaker, the local
    output or the machine configuration;
  - `LOCAL` in that test, for per-account and window concerns, and for reads the tray answers from
    its mirror.

  Update the expected count in the test (33 today). A forwarded command that returns the snapshot
  also goes into `SNAPSHOT_RESULTS` in `machine_service/client.rs`. For a forwarded command, also
  update the count of forwarded commands in the runbook.
- **Configuration.** `machine_service/config.rs` reads the machine file with `serde_json` and
  `AppConfiguration::validate`, not with `ConfigStore`. A new `SCHEMA_VERSION` or a migration in
  `src-tauri/src/config.rs` must also apply there. Otherwise the service refuses the existing
  machine configuration with exit code 3. A new setting is machine-wide unless the client treats it
  as per-account: review `machine_settings_differ` and the `start_at_login` handling in
  `machine_service/client.rs`.
- **Something new the workers need from the host.** The runtime, the Night Mode worker and the
  `*_on` command functions reach the host only through `SyncHost`.
  - A new event goes through `SyncHost::emit`, and the service forwards it to the trays. A tray
    client passes on only the events that `relay` in `machine_service/client.rs` names. Add an arm
    there for each new event that the window or the tray needs.
  - Host access that no method covers, such as a new tray call, becomes a new `SyncHost` method. It
    is implemented four times: for `AppHandle` and the test host in `host.rs`, for `ServiceHost` in
    `machine_service/host_impl.rs`, and for the test host in `runtime/lifecycle/tests.rs`.
- **State used by the session gate.** `session_gate.rs` calls `AppState::pause_runtime` and
  `start_runtime` and sets `schedule_reconcile`. A rename is a compile error.
- **Sonos or platform-audio API.** `crates/sonos/examples/gena_probe.rs` and
  `crates/platform-audio/examples/windows_session0_probe.rs` are fork-only. They build under
  `--all-targets`. The service also calls `runtime::available_audio_outputs` and
  `runtime::discover_available` directly.
- **Distribution.** The fork relies on a missing `distribution.json` resolving as `unknown` in
  `src-tauri/src/distribution.rs`, with update checks unsupported. If upstream changes that
  fallback, the fork must still never query upstream releases.

## 5. Identity overlay and installer

`src-tauri/tauri.fork.conf.json` sets the fork identity ([README.md](README.md#identity)).
`src-tauri/tauri.machine-service.conf.json` adds the feature, `perMachine` and the NSIS hooks. Tauri
merges `tauri.conf.json`, then `tauri.windows.conf.json`, then each `--config` file in order.

Upstream changes that break this:
- **Bundle resources.** The overlay removes exactly the key `distribution/direct-windows.json`,
  which `tauri.windows.conf.json` adds. If upstream renames that file, adds another manifest, or
  bundles one from `tauri.conf.json`, the fork ships it. The app then resolves as an upstream
  edition and checks upstream releases. Set the new key to `null` in the overlay.
- **Bundle targets and settings.** The overlay sets `"targets": ["nsis"]`, and both build scripts
  pass `--bundles nsis`. Settings that upstream adds under `bundle`, `bundle.windows` or
  `bundle.windows.nsis` still apply to fork builds. Override or remove each one that does not fit
  the fork, such as signing or store settings.
- **The installer template.** `bundle.windows.nsis.template` in `tauri.conf.json` points at
  upstream's `src-tauri/windows/installer.nsi`; the overlays do not replace it. After a template
  change, check that it still:
  - passes the full path to both `CheckIfAppIsRunning` calls;
  - calls `CheckIfAppIsRunning` in `Section Install` and `Section Uninstall` right after
    `NSIS_HOOK_PREINSTALL` and `NSIS_HOOK_PREUNINSTALL`, with nothing in between (fork CI checks
    the generated script). The hooks close every account's tray and wait until Restart Manager has
    seen nothing use the program file for 2 s; a check that ran first would find the trays, and
    Restart Manager cannot close a tray in another session. Anything slow in between gives another
    program time to open the file again;
  - includes `{{installer_hooks}}` and inserts `NSIS_HOOK_PREINSTALL`, `NSIS_HOOK_POSTINSTALL`,
    `NSIS_HOOK_PREUNINSTALL` and `NSIS_HOOK_POSTUNINSTALL`;
  - declares `$UpdateMode` and `$DeleteAppDataCheckboxState`, and includes `utils.nsh` (for
    `SetLnkAppUserModelId`), which `service-hooks.nsh` uses;
  - does not define `.onVerifyInstDir`, `.onInstFailed` or `un.onUninstFailed`. `service-hooks.nsh`
    defines them, and NSIS refuses a second definition.

  If upstream stops using its own template, the full-path fix needs a new place.
- **Installer hooks.** If upstream sets `installerHooks` itself, the machine-service overlay
  replaces it. Move upstream's hook content into `service-hooks.nsh`.
- **Identity in code.** Upstream renames of `productName`, `identifier` or `mainBinaryName` have no
  effect on fork builds, because the overlay sets all three. A plain `cargo build` still uses
  upstream's identifier. New identities that upstream hard-codes in code or in the template are not
  covered. Add them to the Identity section of [README.md](README.md).
  `run_from_args` receives the identifier after `configure_identity` in `lib.rs`. A change there
  moves the service name, the pipe, the `HKLM` key and the ProgramData folder.

## 6. Checks

Run these from the repository root, in a shell with the Visual Studio Build Tools environment
(`docs/development.md`). They are the commands of `.github/workflows/fork-windows-service.yml`.

```powershell
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked -p speaker-volume-bridge --all-targets --features machine-service -- -D warnings
cargo clippy --locked -p speaker-volume-bridge --all-targets --features ui-demo -- -D warnings
cargo test --locked --workspace
cargo test --locked -p speaker-volume-bridge --features machine-service
cargo test --locked -p speaker-volume-bridge --features ui-demo
pnpm --dir ui install --frozen-lockfile
pnpm --dir ui run format
pnpm --dir ui run lint
pnpm --dir ui test
pnpm --dir ui run build
pnpm --dir ui exec playwright install chromium   # once
pnpm --dir ui run test:ui
```

The workflow runs the browser tests on Linux. On Windows, a few layout tests fail with fonts that
differ from Linux; compare with a run on `develop` before reading a failure as a regression.

Upstream's pull request checks (`.github/workflows/ci.yml` and `pr.yml`) run clippy on Linux and
macOS, not on Windows. Windows clippy can therefore fail in upstream's Windows-only code after a
merge. Fix it with the smallest change.

Check the Windows crates the shell resolves:

```powershell
cargo tree --locked -p speaker-volume-bridge --features machine-service --depth 1
```

The output lists `windows`, `windows-core` and `windows-service`. `windows` and `windows-core`
show the same version, 0.62.2 today.

Build the per-machine installer and check it. CI runs these checks too, except the
`CheckIfAppIsRunning` count:

```powershell
./scripts/fork/build-windows-service.ps1 --debug
git diff --exit-code -- src-tauri/Cargo.toml   # the script restored the manifest
$nsi = (Get-ChildItem target/debug -Recurse -Filter installer.nsi | Select-Object -First 1).FullName
Select-String -Path $nsi -SimpleMatch 'service-hooks.nsh' -Quiet                    # True
Select-String -Path $nsi -SimpleMatch '!define INSTALLMODE "perMachine"' -Quiet     # True
(Select-String -Path $nsi -SimpleMatch 'CheckIfAppIsRunning "$INSTDIR\').Count      # 2
Select-String -Path $nsi -SimpleMatch 'distribution.json' -Quiet                    # False
./scripts/tests/test-windows-service-hooks.ps1   # the hooks wait until nothing uses the program file
```

Also build the per-user installer (`./scripts/fork/build-windows.ps1 --debug`) when the merge
changed bundle settings.

The Playwright suite in the list above matters most when `ui/src/main.ts` or other settings UI
changed in the merge, with or without a conflict.

Test on the target PC when the merge changed the runtime, Night Mode, the installer, the Windows
audio adapter or Sonos subscriptions:
- Install the release build of `./scripts/fork/build-windows-service.ps1`.
- Check that the service runs and that each account's tray mirrors it
  ([windows-machine-service.md](windows-machine-service.md)).
- Add a dated section at the top of `docs/verification-matrix.md`.

## 7. GitHub Actions

- Push the branch with `git push -u origin chore/merge-upstream-<upstream version>`.
  `fork-windows-service.yml` runs on pushes to `chore/**`.
- Upstream workflows stay disabled across merges ([README.md](README.md#github-actions)). A merge
  that adds a workflow needs the same step:
  ```sh
  gh workflow list --all
  gh workflow disable <workflow file>   # for each new upstream workflow
  ```
  A new workflow that runs on `push` or `pull_request` can run on the merge branch or its pull
  request until it is disabled. Read its triggers before pushing.
- If upstream changes tool versions in its workflows (pnpm, Node, actions), make the same change in
  `fork-windows-service.yml`. If upstream adds a check that applies to Windows or the frontend, add
  it there too. The upstream workflows are disabled in the fork, so nothing else runs it.

## 8. When a fork ADR changes

A merge that only re-applies the same hooks needs no ADR change. Amend a fork ADR when upstream
changes what it decides or where its hooks sit:
- **A hook moved, was added or was removed.** Update the last Consequences bullet of the ADR that
  owns it, and section 3 of this page.
- **The runtime lifecycle** (the supervisor or session loop, reconnect delays, subscriptions, or
  generations as in ADR 0007): [ADR 0904](../decisions/0904-reconnect-and-subscription-release.md),
  [ADR 0907](../decisions/0907-session-speaker-identity-and-callback.md) if requests to the speaker
  or new subscriptions change,
  and [ADR 0901](../decisions/0901-session-gated-runtime.md) if pausing or the generation reset
  changes.
- **The Night Mode worker or its write gate** (ADR 0013): ADR 0901 for the paused ticks, ADR 0904
  for the stop.
- **Commands, the snapshot or the configuration:**
  [ADR 0902](../decisions/0902-windows-machine-service.md) and
  [ADR 0903](../decisions/0903-service-ipc-authorization.md) (forwarded commands, access levels,
  revisions), and the runbook.
- **Logs:** ADR 0902 for the service's log location, ADR 0904 for retention, and the runbook.
- **Mute policy or two-way confirmation** (the synchronizer's mute request, `ApplyLocal`, the mute
  settings): [ADR 0908](../decisions/0908-speaker-zero-mute.md).
- **The installer template or bundle settings:** ADR 0902 and the runbook's installer section.
- **Upstream solves a problem the fork solves** (subscription release, reconnect delays, the
  snap-back), **or adds its own session or service handling.** Take upstream's version where it
  covers the case. Remove the fork code it replaces. Change the status of the fork ADR concerned to
  name what replaced it. The snap-back has no fork ADR; handle it as the crates entry in section 3
  says.

A new fork decision takes the next free number from 0900 and goes under "Fork decisions" in
`docs/decisions/README.md`. A behavior change also updates the docs that `AGENTS.md` names and the
runbook.

## 9. Finish

- Open the pull request in the fork, against its `develop`: `gh pr create --base develop`. Follow
  the data-sanitization rules in `AGENTS.md` in the title, the description and any pasted output.
- Merge it with a merge commit. A squash or rebase merge drops upstream's commits as parents, so the
  next merge conflicts again on everything this one resolved.
- After the merge lands on `develop`, run `gh workflow list --all` once more.
- If the merge added or removed a hook in an upstream-owned file, update section 3.
