# Fork: checks how the machine-service installer hooks close the trays
# (src-tauri/windows/service-hooks.nsh, ADR 0902). The installer checks for a
# running copy (Restart Manager) right after the hook, and aborts with "Failed
# to kill" when it cannot close one. So no tray may be left when the hook
# returns, even one that is slow to exit after taskkill.
#
# Stand-in trays are small NSIS programs with a unique name. A "slow" one keeps
# taskkill out with an empty process DACL, as a tray that is still exiting
# would stay, and ends on its own. An administrator's taskkill gets past such a
# DACL with the debug privilege, so the test first removes that privilege from
# its own token; the stand-ins and the hook inherit the token. That removal
# cannot be undone, so the test runs in a child process and the caller's shell
# keeps its privileges.
param(
    [string]$MakeNsis = "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe",
    [string]$Hooks,
    [switch]$InChild
)
$ErrorActionPreference = 'Stop'
if (-not $InChild) {
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-InChild', '-MakeNsis', $MakeNsis)
    if ($Hooks) { $arguments += @('-Hooks', $Hooks) }
    & (Get-Process -Id $PID).Path @arguments
    exit $LASTEXITCODE
}
$root = Split-Path (Split-Path $PSScriptRoot)
if (-not $Hooks) { $Hooks = Join-Path $root 'src-tauri/windows/service-hooks.nsh' }
$macro = [regex]::Match((Get-Content -LiteralPath $Hooks -Raw), '(?ms)^!macro OasCloseTrays\s*$.*?^!macroend').Value
if (-not $macro) { throw "$Hooks has no OasCloseTrays macro." }
if (-not (Test-Path -LiteralPath $MakeNsis)) { throw "makensis not found at $MakeNsis. Build the installer once first." }

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class OasHooksTestToken {
    [StructLayout(LayoutKind.Sequential)] struct Luid { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] struct Privileges { public uint Count; public Luid Id; public uint Attributes; }
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool LookupPrivilegeValue(string system, string name, out Luid id);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool AdjustTokenPrivileges(IntPtr token, bool disableAll, ref Privileges state, uint length, IntPtr previous, IntPtr returned);
    // Removes the privilege from this process's token for good, so it cannot be enabled
    // again. Returns false when the token did not hold it.
    public static bool Remove(string name) {
        IntPtr token;
        if (!OpenProcessToken(GetCurrentProcess(), 0x0020 | 0x0008, out token)) throw new Win32Exception();
        try {
            Privileges state = new Privileges();
            state.Count = 1;
            state.Attributes = 0x00000004; // SE_PRIVILEGE_REMOVED
            if (!LookupPrivilegeValue(null, name, out state.Id)) throw new Win32Exception();
            if (!AdjustTokenPrivileges(token, false, ref state, 0, IntPtr.Zero, IntPtr.Zero)) throw new Win32Exception();
            return Marshal.GetLastWin32Error() != 1300; // ERROR_NOT_ALL_ASSIGNED
        } finally {
            CloseHandle(token);
        }
    }
}
'@

$name = "oas-hooks-test-$PID"
$directory = Join-Path $root "target/service-hooks-regression/run-$PID"
New-Item -ItemType Directory -Force $directory | Out-Null
$taskkill = Join-Path $env:WINDIR 'SysWOW64\taskkill.exe'

function Build([string]$base, [string]$source) {
    # With a BOM, makensis reads the file as UTF-8 under Windows PowerShell and pwsh alike.
    [IO.File]::WriteAllText("$base.nsi", $source, [Text.UTF8Encoding]::new($true))
    & $MakeNsis /V2 "$base.nsi" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makensis failed for $base.nsi." }
}

# The hook as the installer runs it, with a test name and bound. The stub is
# 32-bit like the installer, so $SYSDIR is SysWOW64 here too.
function New-Hook([int]$seconds) {
    $base = Join-Path $directory "hook-$seconds"
    $source = @'
Unicode true
!define MAINBINARYNAME "@NAME@"
!define OAS_TRAY_EXIT_SECONDS @SECONDS@
Name "Service hooks regression"
OutFile "@OUTPUT@"
RequestExecutionLevel user
SilentInstall silent
@MACRO@
Section
  !insertmacro OasCloseTrays
  SetErrorLevel $0
SectionEnd
'@
    Build $base $source.Replace('@NAME@', $name).Replace('@SECONDS@', "$seconds").Replace('@OUTPUT@', "$base.exe").Replace('@MACRO@', $macro)
    "$base.exe"
}

# A stand-in tray that lives $milliseconds. A slow one gives its own process an
# empty DACL first, so taskkill cannot end it. It writes its ready file only
# then, under a temporary name first, so the file is never read half written.
function New-Tray([string]$kind, [int]$milliseconds, [bool]$slow) {
    $folder = Join-Path $directory $kind
    New-Item -ItemType Directory -Force $folder | Out-Null
    $protect = ''
    if ($slow) {
        $protect = @'
  System::Alloc 8
  Pop $1
  System::Call 'advapi32::InitializeAcl(p r1, i 8, i 2) i .r2'
  System::Call 'kernel32::GetCurrentProcess() p .r0'
  System::Call 'advapi32::SetSecurityInfo(p r0, i 6, i 4, p 0, p 0, p r1, p 0) i .r3'
  StrCpy $4 $3
'@
    }
    $source = @'
Unicode true
Name "Stand-in tray"
OutFile "@OUTPUT@"
RequestExecutionLevel user
SilentInstall silent
Section
  StrCpy $4 0
@PROTECT@
  FileOpen $5 "@READY@.tmp" w
  FileWrite $5 $4
  FileClose $5
  Rename "@READY@.tmp" "@READY@"
  Sleep @MILLISECONDS@
SectionEnd
'@
    $exe = Join-Path $folder "$name.exe"
    $ready = Join-Path $folder 'ready.txt'
    Build (Join-Path $folder 'tray') $source.Replace('@OUTPUT@', $exe).Replace('@PROTECT@', $protect).Replace('@READY@', $ready).Replace('@MILLISECONDS@', "$milliseconds")
    [pscustomobject]@{ Exe = $exe; Ready = $ready }
}

$started = [Collections.Generic.List[Diagnostics.Process]]::new()

function Start-Tray($tray) {
    Remove-Item -LiteralPath $tray.Ready -ErrorAction SilentlyContinue
    $process = Start-Process -FilePath $tray.Exe -PassThru
    # The handle from the start keeps full access, so the clean-up can wait for a slow one.
    $started.Add($process)
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path -LiteralPath $tray.Ready)) {
        if ($watch.Elapsed.TotalSeconds -gt 10) { throw 'The stand-in tray did not start.' }
        Start-Sleep -Milliseconds 50
    }
    $result = (Get-Content -LiteralPath $tray.Ready -Raw).Trim()
    if ($result -ne '0') { throw "The stand-in tray could not protect itself (error $result)." }
    $process
}

function Invoke-Hook([string]$hook) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $hook -Wait -PassThru
    # Read at once: the installer's own check runs right after the hook.
    $left = @(Get-Process -Name $name -ErrorAction SilentlyContinue).Count
    [pscustomobject]@{ Code = $process.ExitCode; Seconds = $watch.Elapsed.TotalSeconds; Left = $left }
}

$completed = $false
try {
    $hook = New-Hook 20
    $bounded = New-Hook 2
    $probe = New-Tray 'probe' 5000 $true
    $slow = New-Tray 'slow' 4000 $true
    $stuck = New-Tray 'stuck' 15000 $true
    $plain = New-Tray 'plain' 60000 $false

    $session = (Get-Process -Id $PID).SessionId
    $removed = [OasHooksTestToken]::Remove('SeDebugPrivilege')
    Write-Output "Session $session; debug privilege removed: $removed."
    if ($session -eq 0) {
        # The hook leaves session 0 to the service, so it would find nothing here.
        Write-Output 'Compiled the hook. Skipped the tray checks: this runs in session 0.'
        $completed = $true
        return
    }

    # The slow stand-ins only model a tray that is still exiting if taskkill cannot end them.
    $process = Start-Tray $probe
    # Its "Access denied" is expected; a hidden window keeps it out of the output.
    Start-Process -FilePath $taskkill -ArgumentList '/F', '/PID', $process.Id -WindowStyle Hidden -Wait
    Start-Sleep -Milliseconds 300
    # taskkill /F leaves exit code 1; a stand-in that ran its course exits with 0.
    if ($process.HasExited -and $process.ExitCode -ne 0) {
        throw 'taskkill ended a protected stand-in, so the slow cases would prove nothing.'
    }
    $process.WaitForExit()

    # A tray that taskkill ends at once.
    $null = Start-Tray $plain
    $run = Invoke-Hook $hook
    if ($run.Left -ne 0 -or $run.Code -ne 0) { throw "A running tray was left behind (left $($run.Left), exit $($run.Code))." }
    if ($run.Seconds -gt 15) { throw "Closing a tray took $([int]$run.Seconds) s." }

    # A tray that is still there seconds after taskkill: the hook waits for it.
    $null = Start-Tray $slow
    $run = Invoke-Hook $hook
    if ($run.Left -ne 0) { throw 'The hook returned while a tray was still exiting.' }
    if ($run.Code -ne 0) { throw "The hook failed while waiting for a tray (exit $($run.Code))." }
    if ($run.Seconds -lt 2) { throw "The hook returned after $($run.Seconds) s, before the tray could exit." }

    # A tray that never goes: the hook gives up after its bound and carries on.
    $null = Start-Tray $stuck
    $run = Invoke-Hook $bounded
    if ($run.Code -ne 1) { throw "The hook did not report a tray still running (exit $($run.Code))." }
    if ($run.Seconds -gt 10) { throw "The hook waited $([int]$run.Seconds) s with a 2 s bound." }
    $completed = $true
} finally {
    foreach ($process in $started) {
        if (-not $process.HasExited) {
            # A plain one can be ended; a slow one ends by itself.
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
            $null = $process.WaitForExit(20000)
        }
    }
    Remove-Item -LiteralPath $directory -Recurse -Force -ErrorAction SilentlyContinue
}
if ($completed -and $session -ne 0) {
    Write-Output 'The hook waits for closed trays to exit, and stops waiting after its bound.'
}
