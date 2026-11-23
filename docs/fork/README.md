# OAS Volume Bridge (fork)

OAS Volume Bridge ("optically attached speaker") is a personal fork of
[MiguelTVMS/speaker-volume-bridge](https://github.com/MiguelTVMS/speaker-volume-bridge) for one
Windows PC that feeds a Sonos Ray through a USB audio interface and TOSLINK, shared by several local
accounts through fast user switching.

The fork keeps merging upstream `develop`. Fork changes therefore live in new files wherever possible,
and upstream-owned files are edited only where a seam is unavoidable.

## Identity

The fork never ships under the upstream identity. Every fork build applies the overlay
`src-tauri/tauri.fork.conf.json`, which Tauri merges over `tauri.conf.json` and
`tauri.windows.conf.json`:

| Setting | Upstream | Fork |
|---|---|---|
| `productName` | Speaker Volume Bridge | OAS Volume Bridge |
| `identifier` | `ms.miguel.sonosvolumebridge.desktop` | `io.github.faquino.oasvolumebridge` |
| `mainBinaryName` | `speaker-volume-bridge` | `oas-volume-bridge` |
| Bundles | all | NSIS only |
| `distribution.json` | `direct_windows`, upstream publisher | not bundled |

The new identifier also gives the fork its own settings and log directories
(`%APPDATA%\io.github.faquino.oasvolumebridge`, `%LOCALAPPDATA%\io.github.faquino.oasvolumebridge`),
its own toast identity and its own single-instance namespace.

Without `distribution.json` the installed app resolves as the `unknown` edition
(`src-tauri/src/distribution.rs`), so it never queries the upstream GitHub Releases API and never
offers an upstream installer. Update checks are unsupported in the fork.

Identities that upstream code and the installer still hard-code are left unchanged: the legacy
`sonos-volume-bridge` HKCU Run value migration and the `Sonos Volume Bridge` uninstall key in
`installer.nsi`, the toast activator CLSID in `schedule_notifications/windows/activation.rs`, and the
Core Audio event context GUID in `crates/platform-audio/src/windows.rs`. They only matter when the upstream app is installed on the same PC,
which is not supported by this fork.

## Building and running

```powershell
./scripts/fork/build-windows.ps1                # release NSIS installer
./scripts/fork/build-windows.ps1 --debug        # debug installer
```

```sh
pnpm dlx @tauri-apps/cli@2 dev --config src-tauri/tauri.fork.conf.json
```

Toolchain requirements are those of upstream (`CLAUDE.md`, `docs/development.md`): Rust from
`rust-toolchain.toml`, Visual Studio Build Tools, Node LTS and pnpm.

## Machine-wide synchronization

The `machine-service` feature (Windows only) moves synchronization out of the per-account tray into
one Windows service, installed per machine by `./scripts/fork/build-windows-service.ps1`. Each
account's tray is a client of the service. See [windows-machine-service.md](windows-machine-service.md),
and ADRs 0902 to 0907 in [`docs/decisions`](../decisions/README.md).

Merging upstream: see [merging-upstream.md](merging-upstream.md).

## GitHub Actions

Upstream workflows (release candidates, store and website publication) do not apply to the fork, and
upstream CI runs only on pull requests to upstream. The fork's own checks are in
`.github/workflows/fork-windows-service.yml`: on every push to a fork branch it lints and tests the
workspace and the `machine-service` and `ui-demo` features on Windows, builds the per-machine
installer, checks how its hooks close the trays, and checks the frontend. It only reads the repository and publishes nothing.

Keep Actions enabled for the fork and disable the upstream workflows one by one, rather than deleting
their files, so upstream merges stay conflict-free:

```sh
gh workflow list --all
gh workflow disable <workflow file>   # for each upstream workflow
```

GitHub keeps that setting, so a merge does not turn them back on; a merge that adds a new upstream
workflow needs the same step.
