; Fork: per-machine install with machine-wide synchronization.
; See docs/fork/windows-machine-service.md.
;
; installer.nsi includes this file before its !defines, variables and
; languages, so anything that uses them stays inside the hook macros, which
; expand where the template inserts them. The work that runs elevated and
; touches files, permissions or the firewall is in the executable
; (`--install-service`), not here. The installer is 32-bit: $SYSDIR is
; SysWOW64, and the template has switched the registry view to 64-bit.

; The service name, kept for the failure handlers below.
Var /GLOBAL OasService

; Pushes 1 when $INSTDIR is inside Program Files (compared without case).
Function OasInsideProgramFiles
  Push $0
  Push $1
  StrLen $1 "$PROGRAMFILES64\"
  StrCpy $0 $INSTDIR $1
  StrCmp $0 "$PROGRAMFILES64\" inside
  Pop $1
  Pop $0
  Push 0
  Return
  inside:
  Pop $1
  Pop $0
  Push 1
FunctionEnd

; The service only runs from Program Files, which standard users cannot change.
Function .onVerifyInstDir
  Call OasInsideProgramFiles
  Pop $0
  StrCmp $0 1 +2
  Abort
FunctionEnd

; An aborted install must not leave the service disabled and stopped.
Function .onInstFailed
  StrCmp $OasService "" done
  nsExec::ExecToLog `"$SYSDIR\sc.exe" config "$OasService" start= auto`
  Pop $0
  nsExec::ExecToLog `"$SYSDIR\sc.exe" start "$OasService"`
  Pop $0
  done:
FunctionEnd

Function un.onUninstFailed
  StrCmp $OasService "" done
  nsExec::ExecToLog `"$SYSDIR\sc.exe" start "$OasService"`
  Pop $0
  done:
FunctionEnd

; Closes every account's tray (the service in session 0 is stopped separately).
!macro OasCloseTrays
  nsExec::ExecToLog `"$SYSDIR\taskkill.exe" /F /FI "IMAGENAME eq ${MAINBINARYNAME}.exe" /FI "SESSION ne 0"`
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; The directory page checks this, but /S and /P skip that page.
  Call OasInsideProgramFiles
  Pop $0
  ${If} $0 <> 1
    Abort "${PRODUCTNAME} installs only inside $PROGRAMFILES64."
  ${EndIf}
  StrCpy $OasService "${BUNDLEID}"
  ; Stop the service before its files are replaced, disabled first so that a
  ; pending crash restart cannot start it again mid-copy. --install-service
  ; makes it automatic again. Debug builds name it <id>-dev.
  nsExec::ExecToLog `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "$$s = Get-Service -Name '${BUNDLEID}','${BUNDLEID}-dev' -ErrorAction SilentlyContinue; foreach ($$x in $$s) { Set-Service -Name $$x.Name -StartupType Disabled -ErrorAction SilentlyContinue; if ($$x.Status -ne 'Stopped') { Stop-Service -Name $$x.Name -Force -ErrorAction SilentlyContinue; $$x.WaitForStatus('Stopped', '00:00:30') } }; Start-Sleep -Seconds 1"`
  Pop $0
  ; Restart Manager cannot close processes in other sessions, and would
  ; abort the install on another account's tray; they come back at the next
  ; sign-in or from the Start menu.
  !insertmacro OasCloseTrays
  ; The scheduled task from the console tests would hold the owner lock.
  nsExec::ExecToLog `"$SYSDIR\schtasks.exe" /End /TN "\oas-svc\console-localservice"`
  Pop $0
  nsExec::ExecToLog `"$SYSDIR\schtasks.exe" /Delete /TN "\oas-svc\console-localservice" /F`
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; A Start menu entry for every account; each account's tray adds its own
  ; with the toast activator the first time it runs.
  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"

  ; Prepares the data folder, imports this account's settings when there are
  ; none yet, adds the firewall rule, installs and starts the service, and
  ; only then makes every account's tray a client.
  ExecWait `"$INSTDIR\${MAINBINARYNAME}.exe" --install-service` $0
  ${If} $0 <> 0
    SetErrorLevel $0
    IfSilent +2
    MessageBox MB_ICONEXCLAMATION|MB_OK "The ${PRODUCTNAME} service did not start (code $0). Until it does, each account's tray synchronizes on its own."
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Only stop here: if the uninstall is cancelled at the next prompt, the
  ; service starts again (un.onUninstFailed). It is removed afterwards.
  StrCpy $OasService "${BUNDLEID}"
  ExecWait `"$INSTDIR\${MAINBINARYNAME}.exe" --stop-service`
  !insertmacro OasCloseTrays
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    nsExec::ExecToLog `"$SYSDIR\sc.exe" delete "${BUNDLEID}"`
    Pop $0
    nsExec::ExecToLog `"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="${PRODUCTNAME} (service)"`
    Pop $0
    DeleteRegValue HKLM "SOFTWARE\${BUNDLEID}" "MachineSync"
    DeleteRegKey /ifempty HKLM "SOFTWARE\${BUNDLEID}"
    ; The machine configuration and logs go only when asked to delete app data.
    ${If} $DeleteAppDataCheckboxState = 1
      ReadEnvStr $R9 PROGRAMDATA
      RMDir /r "$R9\${BUNDLEID}"
    ${EndIf}
  ${EndIf}
!macroend
