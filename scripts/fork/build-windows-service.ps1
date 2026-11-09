# Builds the per-machine OAS Volume Bridge installer with machine-wide synchronization: the fork
# identity overlay plus the machine-service overlay (feature, perMachine NSIS, service hooks).
# Extra arguments are passed to `tauri build`, for example `-- --debug`.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$manifest = Join-Path $root 'src-tauri\Cargo.toml'
Push-Location $root
# The Tauri CLI writes the build features into Cargo.toml; put back exactly what was there,
# including uncommitted changes.
$original = [System.IO.File]::ReadAllBytes($manifest)
try {
    pnpm --dir ui install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    pnpm dlx '@tauri-apps/cli@2' build --bundles nsis --config src-tauri/tauri.fork.conf.json `
        --config src-tauri/tauri.machine-service.conf.json @args
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    [System.IO.File]::WriteAllBytes($manifest, $original)
    Pop-Location
}
