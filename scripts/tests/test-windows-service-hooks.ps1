# Fork: checks how the machine-service installer hooks close the trays
# (src-tauri/windows/service-hooks.nsh, ADR 0902). Right after the hook the
# installer asks Restart Manager what uses the program file, and aborts with
# "Failed to kill" when it cannot close it. So nothing may use that file when
# the hook returns: not a tray that is slow to exit after taskkill, and not
# another program that has the file open, as Windows' inventory service did on
# the target PC, even one that opens it a moment after the trays are gone.
#
# Stand-ins are small NSIS programs. The trays have a unique name. A "slow" one
# keeps taskkill out with an empty process DACL, as a tray that is still exiting
# would stay, and ends on its own. A "holder" has another name and keeps the
# program file open for a while; the late one opens it 1 s after its tray has
# gone, when the file has already been free. Holders write the tick count at
# which they let go. The test reads the hook's details, which carry the hook's
# own tick counts, to check what it named and how long it waited. It also
# checks that the wait comes last in both hooks: the installer's check must
# follow it at once. Not covered here: Restart Manager failures, and a service
# in session 0 as the holder.
#
# An administrator's taskkill gets past such a DACL with the debug privilege,
# so the test first removes that privilege from its own token; the stand-ins
# and the hook inherit the token. That removal cannot be undone, so the test
# runs in a child process and the caller's shell keeps its privileges.
param(
    [string]$MakeNsis,
    [string]$Hooks,
    [switch]$InChild
)
$ErrorActionPreference = 'Stop'
# The NSIS that the Tauri CLI downloaded. Its folder was "NSIS" and now carries
# the version, as in "NSIS-3.13"; take the newest.
if (-not $MakeNsis) {
    $found = Get-ChildItem -Path "$env:LOCALAPPDATA/tauri" -Directory -Filter 'NSIS*' -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        ForEach-Object { Join-Path $_.FullName 'makensis.exe' } |
        Where-Object { Test-Path -LiteralPath $_ } |
        Select-Object -First 1
    $MakeNsis = if ($found) { $found } else { "$env:LOCALAPPDATA/tauri/NSIS/makensis.exe" }
}
if (-not $InChild) {
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-InChild', '-MakeNsis', $MakeNsis)
    if ($Hooks) { $arguments += @('-Hooks', $Hooks) }
    & (Get-Process -Id $PID).Path @arguments
    exit $LASTEXITCODE
}
$root = Split-Path (Split-Path $PSScriptRoot)
if (-not $Hooks) { $Hooks = Join-Path $root 'src-tauri/windows/service-hooks.nsh' }
$hooksText = Get-Content -LiteralPath $Hooks -Raw
$macro = [regex]::Match($hooksText, '(?ms)^!macro OasCloseTrays\s*$.*?^!macroend').Value
if (-not $macro) { throw "$Hooks has no OasCloseTrays macro." }
# The hooks file's own defaults, such as how long the file must stay free; the
# stub sets the bound first, so its shorter one wins.
$defaults = ([regex]::Matches($hooksText, '(?m)^!define /ifndef OAS_\w+ .*$') | ForEach-Object Value) -join "`n"
# The installer's check runs right after each of these hooks, so the wait must be their last step.
foreach ($hookName in 'NSIS_HOOK_PREINSTALL', 'NSIS_HOOK_PREUNINSTALL') {
    $body = [regex]::Match($hooksText, '(?ms)^!macro ' + $hookName + '\s*$(.*?)^!macroend').Groups[1].Value
    $last = @($body -split '\r?\n' | ForEach-Object Trim | Where-Object { $_ -and -not $_.StartsWith(';') }) | Select-Object -Last 1
    if ($last -ne '!insertmacro OasCloseTrays') { throw "$hookName must end with the wait, not '$last'." }
}
if (-not (Test-Path -LiteralPath $MakeNsis)) { throw "makensis not found at $MakeNsis. Build the installer once first." }

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
public static class OasHooksTest {
    [StructLayout(LayoutKind.Sequential)] struct Luid { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] struct Privileges { public uint Count; public Luid Id; public uint Attributes; }
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern bool LookupPrivilegeValue(string system, string name, out Luid id);
    [DllImport("advapi32.dll", SetLastError = true)] static extern bool AdjustTokenPrivileges(IntPtr token, bool disableAll, ref Privileges state, uint length, IntPtr previous, IntPtr returned);
    [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)] static extern int RmStartSession(out uint session, int flags, StringBuilder key);
    [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)] static extern int RmRegisterResources(uint session, uint files, string[] names, uint applications, IntPtr unique, uint services, string[] serviceNames);
    [DllImport("rstrtmgr.dll")] static extern int RmGetList(uint session, out uint needed, ref uint count, IntPtr list, out uint reasons);
    [DllImport("rstrtmgr.dll")] static extern int RmEndSession(uint session);

    // Removes the privilege from this process's token for good, so it cannot be enabled
    // again. Returns false when the token did not hold it.
    public static bool RemovePrivilege(string name) {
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

    // How many programs Restart Manager sees using the file: the installer's own check.
    public static int Users(string path) {
        uint session;
        int error = RmStartSession(out session, 0, new StringBuilder(33));
        if (error != 0) throw new Win32Exception(error);
        try {
            error = RmRegisterResources(session, 1, new[] { path }, 0, IntPtr.Zero, 0, null);
            if (error != 0) throw new Win32Exception(error);
            uint needed, count = 0, reasons;
            error = RmGetList(session, out needed, ref count, IntPtr.Zero, out reasons);
            if (error == 0) return 0;
            if (error == 234) return (int)needed; // ERROR_MORE_DATA
            throw new Win32Exception(error);
        } finally {
            RmEndSession(session);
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

# The hook as the installer runs it, with a test name and bound. It writes the
# lines meant for the installer's details, each after the tick count of the
# moment, to details.txt in its install folder, which each run sets with /D=.
# The stub is 32-bit like the installer, so $SYSDIR is SysWOW64 here too.
function New-Hook([int]$seconds) {
    $base = Join-Path $directory "hook-$seconds"
    $source = @'
Unicode true
!include LogicLib.nsh
!define MAINBINARYNAME "@NAME@"
!define OAS_RELEASE_SECONDS @SECONDS@
@DEFAULTS@
!define OasDetail "!insertmacro OasTestDetail"
!macro OasTestDetail text
  Push $R9
  Push $R8
  System::Call 'kernel32::GetTickCount() i .R8'
  FileOpen $R9 "$INSTDIR\details.txt" a
  FileSeek $R9 0 END
  FileWrite $R9 "$R8 ${text}$\r$\n"
  FileClose $R9
  Pop $R8
  Pop $R9
!macroend
Name "Service hooks regression"
OutFile "@OUTPUT@"
InstallDir "$TEMP\oas-hooks-test-unused"
RequestExecutionLevel user
SilentInstall silent
@MACRO@
Section
  !insertmacro OasCloseTrays
  SetErrorLevel $0
SectionEnd
'@
    Build $base $source.Replace('@NAME@', $name).Replace('@SECONDS@', "$seconds").Replace('@OUTPUT@', "$base.exe").Replace('@DEFAULTS@', $defaults).Replace('@MACRO@', $macro)
    "$base.exe"
}

# A stand-in that lives $milliseconds, as $file in its own folder. A slow one
# gives its own process an empty DACL first, so taskkill cannot end it. With
# $hold it keeps that file open: at once, or with $waitFor, only once that file
# exists, $after ms later. It writes its ready file before any such wait, and
# when it ends it closes what it holds and writes the tick count to gone.txt.
# Both files go under a temporary name first, so they are never read half
# written.
function New-StandIn([string]$kind, [string]$file, [int]$milliseconds, [bool]$slow, [string]$hold = '', [string]$waitFor = '', [int]$after = 0) {
    $folder = Join-Path $directory $kind
    New-Item -ItemType Directory -Force $folder | Out-Null
    $prepare = ''
    $later = ''
    if ($slow) {
        $prepare = @'
  System::Alloc 8
  Pop $1
  System::Call 'advapi32::InitializeAcl(p r1, i 8, i 2) i .r2'
  System::Call 'kernel32::GetCurrentProcess() p .r0'
  System::Call 'advapi32::SetSecurityInfo(p r0, i 6, i 4, p 0, p 0, p r1, p 0) i .r3'
  StrCpy $4 $3
'@
    }
    $open = @'
  FileOpen $6 "@HOLD@" r
  StrCmp $6 "" 0 +2
  StrCpy $4 "could not open the file to hold"
'@.Replace('@HOLD@', $hold)
    if ($hold -and -not $waitFor) { $prepare = $open }
    if ($hold -and $waitFor) {
        # Waits at most 30 s, in steps of 50 ms.
        $later = @'
  StrCpy $8 0
  wait_for:
  IfFileExists "@WAITFOR@" waited
  IntOp $8 $8 + 1
  IntCmp $8 600 waited
  Sleep 50
  Goto wait_for
  waited:
  Sleep @AFTER@
@OPEN@
'@.Replace('@WAITFOR@', $waitFor).Replace('@AFTER@', "$after").Replace('@OPEN@', $open)
    }
    $source = @'
Unicode true
Name "Stand-in"
OutFile "@OUTPUT@"
RequestExecutionLevel user
SilentInstall silent
Section
  StrCpy $4 0
  StrCpy $6 ""
@PREPARE@
  FileOpen $5 "@FOLDER@\ready.txt.tmp" w
  FileWrite $5 $4
  FileClose $5
  Rename "@FOLDER@\ready.txt.tmp" "@FOLDER@\ready.txt"
@LATER@
  Sleep @MILLISECONDS@
  StrCmp $6 "" +2
  FileClose $6
  System::Call 'kernel32::GetTickCount() i .r7'
  FileOpen $5 "@FOLDER@\gone.txt.tmp" w
  FileWrite $5 $7
  FileClose $5
  Rename "@FOLDER@\gone.txt.tmp" "@FOLDER@\gone.txt"
SectionEnd
'@
    $exe = Join-Path $folder $file
    Build (Join-Path $folder 'stand-in') $source.Replace('@OUTPUT@', $exe).Replace('@PREPARE@', $prepare).Replace('@LATER@', $later).Replace('@FOLDER@', $folder).Replace('@MILLISECONDS@', "$milliseconds")
    [pscustomobject]@{ Exe = $exe; Folder = $folder; Ready = (Join-Path $folder 'ready.txt'); Gone = (Join-Path $folder 'gone.txt') }
}

$started = [Collections.Generic.List[Diagnostics.Process]]::new()

function Start-StandIn($standIn) {
    Remove-Item -LiteralPath $standIn.Ready, $standIn.Gone -ErrorAction SilentlyContinue
    $process = Start-Process -FilePath $standIn.Exe -PassThru
    # The handle from the start keeps full access, so the clean-up can wait for a slow one.
    $started.Add($process)
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path -LiteralPath $standIn.Ready)) {
        if ($watch.Elapsed.TotalSeconds -gt 10) { throw 'The stand-in did not start.' }
        Start-Sleep -Milliseconds 50
    }
    $result = (Get-Content -LiteralPath $standIn.Ready -Raw).Trim()
    if ($result -ne '0') { throw "The stand-in could not get ready (error $result)." }
    $process
}

# Runs the hook on a folder, as the installer runs it on $INSTDIR.
function Invoke-Hook([string]$hook, [string]$folder) {
    $details = Join-Path $folder 'details.txt'
    Remove-Item -LiteralPath $details -ErrorAction SilentlyContinue
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $hook -ArgumentList "/D=$folder" -Wait -PassThru
    # Ask at once: the installer's own check runs right after the hook.
    $users = [OasHooksTest]::Users((Join-Path $folder "$name.exe"))
    $seconds = $watch.Elapsed.TotalSeconds
    $text = ''
    if (Test-Path -LiteralPath $details) { $text = Get-Content -LiteralPath $details -Raw }
    [pscustomobject]@{ Code = $process.ExitCode; Seconds = $seconds; Users = $users; Details = $text }
}

# Each expected line is a regular expression for one line of the details, after its tick count.
function Assert-Details($run, [string[]]$expected) {
    foreach ($line in $expected) {
        if ($run.Details -notmatch "(?m)^-?\d+ $line") { throw "The installer's details lack '$line'. They were:`n$($run.Details)" }
    }
}

# A heading of the details followed by a list that names $process, among others.
function Get-Listing([string]$heading, $process) {
    "$heading(?:\r?\n-?\d+   [^\r\n]*)*?\r?\n-?\d+   [^\r\n]*" + [regex]::Escape("(process $($process.Id), session $session)")
}

function Get-Tick($run, [string]$line) {
    $match = [regex]::Match($run.Details, "(?m)^(-?\d+) $line")
    if (-not $match.Success) { throw "The installer's details lack '$line'. They were:`n$($run.Details)" }
    [int64]$match.Groups[1].Value
}

# Milliseconds from one tick count to a later one. GetTickCount wraps after
# 2^32 ms, and the stub writes it as a signed number.
function Get-Gap([int64]$from, [int64]$to) { (($to - $from) % 4294967296 + 4294967296) % 4294967296 }

# The file must have stayed free for 2 s after the stand-in let go, by the hook's own clock.
function Assert-Settled($run, $standIn) {
    $gone = [int64](Get-Content -LiteralPath $standIn.Gone -Raw).Trim()
    $gap = Get-Gap $gone (Get-Tick $run 'No longer in use after about \d+\.[05] s\.')
    if ($gap -lt 1900 -or $gap -gt 3500) { throw "The hook ended its wait $gap ms after the file was let go; it must stay free for 2 s." }
}

$completed = $false
try {
    $hook = New-Hook 20
    $bounded = New-Hook 2
    $probe = New-StandIn 'probe' "$name.exe" 5000 $true
    $slow = New-StandIn 'slow' "$name.exe" 4000 $true
    $stuck = New-StandIn 'stuck' "$name.exe" 15000 $true
    $plain = New-StandIn 'plain' "$name.exe" 60000 $false
    $heldFile = Join-Path $directory "held\$name.exe"
    $holder = New-StandIn 'held' 'holder.exe' 4000 $false $heldFile
    Copy-Item -LiteralPath $plain.Exe -Destination $heldFile
    $lateTray = New-StandIn 'late' "$name.exe" 4000 $true
    $lateHolder = New-StandIn 'late-holder' 'holder.exe' 3000 $false $lateTray.Exe $lateTray.Gone 1000

    $session = (Get-Process -Id $PID).SessionId
    $removed = [OasHooksTest]::RemovePrivilege('SeDebugPrivilege')
    Write-Output "Session $session; debug privilege removed: $removed."

    # The slow stand-ins only model a tray that is still exiting if taskkill cannot end them.
    $process = Start-StandIn $probe
    # Its "Access denied" is expected; a hidden window keeps it out of the output.
    Start-Process -FilePath $taskkill -ArgumentList '/F', '/PID', $process.Id -WindowStyle Hidden -Wait
    Start-Sleep -Milliseconds 300
    # taskkill /F leaves exit code 1; a stand-in that ran its course exits with 0.
    if ($process.HasExited -and $process.ExitCode -ne 0) {
        throw 'taskkill ended a protected stand-in, so the slow cases would prove nothing.'
    }
    # The hook and the check below see a running stand-in through Restart Manager.
    if ([OasHooksTest]::Users($probe.Exe) -lt 1) { throw 'Restart Manager does not see a running stand-in.' }
    $process.WaitForExit()

    # A tray that taskkill ends at once. The hook's taskkill leaves session 0 to
    # the service, so this case cannot run there.
    if ($session -ne 0) {
        $null = Start-StandIn $plain
        $run = Invoke-Hook $hook $plain.Folder
        if ($run.Users -ne 0 -or $run.Code -ne 0) { throw "The program file was still in use (by $($run.Users), exit $($run.Code))." }
        if ($run.Seconds -gt 15) { throw "Closing a tray took $([int]$run.Seconds) s." }
    } else {
        Write-Output 'Skipped the case where taskkill ends a tray: this runs in session 0.'
    }

    # A tray that is still exiting, then, once the file has been free, another
    # program that opens it, as Windows' inventory service may have: the hook
    # names it when it comes back, and waits until the file has stayed free.
    $tray = Start-StandIn $lateTray
    $process = Start-StandIn $lateHolder
    $run = Invoke-Hook $hook $lateTray.Folder
    if ($run.Users -ne 0) { throw 'The hook returned while a program that came later still had the program file open.' }
    if ($run.Code -ne 0) { throw "The hook failed while waiting for the file (exit $($run.Code))." }
    if ($process.HasExited -and $process.ExitCode -ne 0) { throw 'The hook ended a program that only had the file open.' }
    Assert-Details $run @((Get-Listing "Waiting up to 20 s for these to stop using $name\.exe:" $tray), (Get-Listing 'In use again, by:' $process))
    Assert-Settled $run $lateHolder

    # Another program that has the program file open, and that taskkill leaves alone.
    $process = Start-StandIn $holder
    $run = Invoke-Hook $hook $holder.Folder
    if ($run.Users -ne 0) { throw 'The hook returned while another program still had the program file open.' }
    if ($run.Code -ne 0) { throw "The hook failed while waiting for the file (exit $($run.Code))." }
    if ($process.HasExited -and $process.ExitCode -ne 0) { throw 'The hook ended a program that only had the file open.' }
    Assert-Details $run @(Get-Listing "Waiting up to 20 s for these to stop using $name\.exe:" $process)
    Assert-Settled $run $holder

    # A tray that is still there seconds after taskkill: the hook waits for it.
    $process = Start-StandIn $slow
    $run = Invoke-Hook $hook $slow.Folder
    if ($run.Users -ne 0) { throw 'The hook returned while a tray was still exiting.' }
    if ($run.Code -ne 0) { throw "The hook failed while waiting for a tray (exit $($run.Code))." }
    Assert-Details $run @(Get-Listing "Waiting up to 20 s for these to stop using $name\.exe:" $process)
    Assert-Settled $run $slow

    # A tray that never goes: the hook gives up after its bound, names it again, and carries on.
    $process = Start-StandIn $stuck
    $run = Invoke-Hook $bounded $stuck.Folder
    if ($run.Code -ne 1) { throw "The hook did not report the file still in use (exit $($run.Code))." }
    if ($run.Seconds -lt 1.9) { throw "The hook gave up after $($run.Seconds) s with a 2 s bound." }
    if ($run.Seconds -gt 10) { throw "The hook waited $([int]$run.Seconds) s with a 2 s bound." }
    Assert-Details $run @(Get-Listing 'Still in use after 2 s, by:' $process)
    # Timed by the hook itself: process start-up and the shell add time around it.
    $gap = Get-Gap (Get-Tick $run 'Waiting up to 2 s') (Get-Tick $run 'Still in use after 2 s')
    if ($gap -lt 1900 -or $gap -gt 3500) { throw "The hook gave up $gap ms after it started waiting, with a 2 s bound." }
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
if ($completed) {
    Write-Output 'The hook waits until nothing has used the program file for 2 s, and stops waiting after its bound.'
}
