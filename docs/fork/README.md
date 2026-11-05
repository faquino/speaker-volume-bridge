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
one machine-wide process. The console core exists today; the Windows service, the tray client and the
per-machine installer come next. See [windows-machine-service.md](windows-machine-service.md).

## GitHub Actions

Upstream workflows (release candidates, store and website publication) do not apply to the fork.
Disable Actions for the fork repository in GitHub settings rather than deleting the workflow files, so
upstream merges stay conflict-free.
