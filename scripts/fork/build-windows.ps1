# Builds the OAS Volume Bridge fork installer (NSIS, per-user) with the fork identity overlay.
# Extra arguments are passed to `tauri build`, for example `-- --debug`.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Push-Location $root
try {
    pnpm --dir ui install --frozen-lockfile
    pnpm dlx '@tauri-apps/cli@2' build --bundles nsis --config src-tauri/tauri.fork.conf.json @args
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}
