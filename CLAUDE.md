# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

`AGENTS.md` (loaded automatically) holds the contribution rules: crate boundary constraints, mandatory
regression tests for bug fixes, Gitflow branch naming, PR/issue hygiene, data-sanitization rules for
anything posted to GitHub, and which docs to read before and update after a behavior change. This file
does not repeat those; it adds commands and the architecture map.

## What this is

Speaker Volume Bridge (formerly Sonos Volume Bridge): a Tauri 2 tray/menu-bar app for Windows, macOS
and Ubuntu that keeps one Sonos speaker's volume/mute in sync with one local audio output over the local
network (SSDP + SOAP + GENA). Rust workspace (edition 2024, toolchain pinned in `rust-toolchain.toml`)
plus a vanilla TypeScript/Vite frontend in `ui/`. The public website (Jekyll) lives in `pages/`.

## Commands

Toolchain: Rust 1.98.1 with clippy/rustfmt, Node LTS 24, pnpm 12. Root `package.json` scripts wrap cargo
and pnpm in `scripts/local/with-env.sh`, which loads `.env.development` (copy from `.env.example`); the
wrappers need a bash shell (Git Bash on Windows). On Windows, Rust builds of the shell need the Visual
Studio Build Tools environment (the VS Code tasks call `vsDevCmd` first).

```sh
pnpm --dir ui install --frozen-lockfile   # once per clone
pnpm run ci:all                           # everything CI runs: rust + frontend + frontend build
pnpm run ci:rust                          # cargo fmt --check, clippy -D warnings, cargo test --workspace
pnpm run ci:frontend                      # prettier --check, eslint --max-warnings=0, node --test
pnpm precommit                            # same checks, scoped to staged files (also the .githooks hook)
git config core.hooksPath .githooks       # enable the pre-commit hook once
```

Raw equivalents and narrower runs:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p speaker-volume-bridge-integration                 # one crate
cargo test -p speaker-volume-bridge-sonos --test protocol        # one integration-test file
cargo test -p speaker-volume-bridge-synchronization <test_name>  # one test by name substring
cargo clippy -p speaker-volume-bridge --all-targets --features ui-demo -- -D warnings  # CI also lints/tests the demo feature
cargo test -p speaker-volume-bridge --features ui-demo

pnpm --dir ui test                                   # node --test src/*.test.mjs (unit tests, no browser)
pnpm --dir ui exec node --test src/connection.test.mjs   # one UI unit test file
pnpm --dir ui exec playwright install chromium       # once
pnpm --dir ui run test:ui                            # Playwright suite against the real settings renderer
pnpm --dir ui exec playwright test tests/night-schedule.spec.ts
pnpm --dir ui run build                              # tsc --noEmit && vite build

python3 -m unittest discover -s scripts/tests -p 'test_*.py'   # release/packaging/website script tests
node --test scripts/tests/consent.test.cjs                      # website consent loader tests
```

Running the app:

```sh
cargo tauri dev                                         # normal app (needs real Sonos + audio device)
pnpm dlx @tauri-apps/cli@2 dev --features ui-demo       # hardware-free: loopback simulated Sonos speaker
pnpm dlx @tauri-apps/cli@2 build --debug --no-bundle --features ui-windows   # force one platform's styling (ui-windows|ui-macos|ui-ubuntu); debug only
pnpm --dir ui dev                                       # browser-only layout preview at /preview.html?platform=macos|windows|linux[&appearance=dark]
cargo run -p speaker-volume-bridge-platform-audio --example windows_audio_probe   # or macos_audio_probe
```

Clippy runs at `pedantic` deny level and `unsafe_code` is denied workspace-wide (see `[workspace.lints]`
in `Cargo.toml`), so expect pedantic lints to fail CI. Line endings are LF everywhere (`.gitattributes`).

## Architecture map

Dependency direction is strictly inward; the crate names are `speaker-volume-bridge-<name>`.

| Crate / dir | Role | Depends on |
|---|---|---|
| `crates/domain` | Pure values and policies: volume mapping (`linear`/`capped_linear`/`piecewise`), `SyncState`, night-schedule calendar math. No I/O, no Tauri. | jiff, serde |
| `crates/synchronization` | `Synchronizer`: the source-of-truth state machine. Consumes `SyncEvent` (LocalChanged, SonosConfirmed, ...) and returns `Effect`s. Pure, synchronous. | domain |
| `crates/integration` | `Coordinator<S, A>`: async orchestration over the `SonosPort` and `LocalAudioPort` traits. Debounces local volume (45 ms), dedups Sonos writes, settles gestures (500 ms), tracks `Health` (Healthy / SubscriptionDegraded / PollingFallback). `night_mode` module holds the Night Mode controller. | domain, synchronization, tokio |
| `crates/sonos` | Local UPnP client: SSDP discovery, SOAP RenderingControl, GENA subscribe/renew/unsubscribe, callback listener, XML parsing, per-model capability detection. `test-support` feature exposes mocks. | domain, reqwest, quick-xml |
| `crates/platform-audio` | `SystemAudioController` adapters: Windows Core Audio (`windows.rs`), macOS Core Audio listeners (`macos.rs`), Linux `pactl` (`linux.rs`). `expected_writes.rs` suppresses echo of the app's own writes. | domain |
| `crates/test-support` | Mock RenderingControl server and recorded XML fixtures used by `sonos` tests and the shell. | domain |
| `crates/updater-artifact` | Standalone binary used by release CI to verify macOS updater signatures. | none |
| `src-tauri` | Composition root (package `speaker-volume-bridge`). `runtime.rs` is the `RuntimeManager` that owns a supervised runtime *generation* (stop old, resolve Sonos by UDN, attach output, seed synchronizer, subscribe). Also: `config.rs` (atomic `.json.tmp` writes + schema validation), `commands.rs` (the only IPC surface the frontend may call), `tray.rs`, `updates.rs` (GitHub Releases API update checks, distribution-aware), `distribution.rs` (which edition is installed: direct / MS Store / Mac App Store / deb), `night_schedule.rs` + `schedule_notifications.rs` + `schedule_wake.rs`, `autostart.rs`, `demo.rs` (the `ui-demo` loopback speaker). | everything above |
| `ui/` | Frontend. `main.ts`/`bootstrap.ts` entry; `command-bridge.ts` wraps Tauri `invoke`; `platform.ts` + `windows.css`/`linux.css`/`platform.css` select per-OS presentation; `user-writes.ts` serializes user-initiated writes; `demo-backend.ts` mocks commands for the browser preview. Unit tests are `src/*.test.mjs` (plain `node --test`), browser tests are `tests/*.spec.ts` (Playwright). | `@tauri-apps/api` only |

Key invariants that span files (read the linked docs before touching them):

- **The frontend never touches filesystem, network or Sonos directly.** Everything goes through
  commands in `src-tauri/src/commands.rs`, and URLs/callback targets are validated in `sonos` before use.
- **Sonos confirmation is authoritative; local intent is deduplicated.** In two-way mode a confirmed
  Sonos state is applied locally; in one-way mode local stays authoritative and only pushes. During a
  local gesture and for 500 ms after, speaker events cannot reverse local audio. See
  `docs/state-machine.md` and ADRs 0017/0024.
- **Runtime generations.** Every config change restarts the runtime as a new generation; old
  generations must be fully stopped. See ADR 0007 and `runtime.rs`.
- **Night Mode is a separate controller**, not part of the volume state machine, sharing only a
  config/Night Mode write gate with it (ADR 0013).
- **Update checks never touch the Sonos adapter** and never block synchronization; Store editions are
  `store_managed` and never query GitHub (ADRs 0019, 0021).
- **Platform-specific code lives in `platform-audio` and `src-tauri` only**, behind `cfg(target_os)`/
  `cfg(windows)`. Feature flags: `ui-demo` (and `ui-windows`/`ui-macos`/`ui-ubuntu`, which imply it) are
  debug-only; `native-updater-acceptance` is a macOS CI probe.

Docs are the source of truth for behavior: `docs/architecture.md`, `docs/how-it-works.md`,
`docs/state-machine.md`, and `docs/decisions/NNNN-*.md` (ADRs, indexed in `docs/decisions/README.md`).
Behavior changes add or amend an ADR and update those docs; user-visible changes also update the
website guide in `pages/guide/` (regenerate Markdown alternates with
`python3 scripts/generate-page-markdown.py` and the sitemap with `python3 scripts/generate-sitemap.py`).
`docs/verification-matrix.md` records manual checks for hardware/native behavior CI cannot cover.

## Dependency pins worth knowing

- `windows` and `windows-core` must stay at the same 0.62.x version and be upgraded together;
  `windows-core` 0.100 breaks the published `windows` 0.62 bindings.
- `patches/` vendors `glib`, `tauri-plugin-single-instance` and `tauri-plugin-updater` via
  `[patch.crates-io]`; the updater plugin is pinned `=2.10.0`.
- `ui/package.json` aliases `typescript` to `@typescript/typescript6` (for typescript-eslint) and
  `@typescript/native` to TypeScript 7 (provides `tsc`). Keep both.
- CI sets `RUSTUP_TOOLCHAIN=stable`, so code must build on both the local pin and latest stable.
