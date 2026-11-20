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

; How long to wait for other programs to let go of the program file, and how
; long it must then stay free (scripts/tests/test-windows-service-hooks.ps1
; shortens the first), and how the wait reports in the installer's details (the
; test sends it to a file).
!define /ifndef OAS_RELEASE_SECONDS 30
!define /ifndef OAS_SETTLE_SECONDS 2
!define /ifndef OasDetail "DetailPrint"

; Closes every account's tray (the service in session 0 is stopped separately),
; then waits until no program uses the program file. Right after this hook the
; installer asks Restart Manager what uses that file; when anything does, it
; offers to close it and aborts with "Failed to kill" if it cannot. On the
; target PC that happened twice, and both times the only program it tried to
; close was Windows' Inventory and Compatibility Appraisal service
; (InventorySvc), which had the file open, and it could not close it. How long
; InventorySvc keeps the file is not known. A tray that is still exiting after
; taskkill, which does not wait, would stop the install the same way.
;
; So ask Restart Manager the same question until nothing has used the file for
; OAS_SETTLE_SECONDS in a row: both times the installer's check came less than
; about 1 s and 2 s after taskkill, and found the file in use, so one free
; answer right after taskkill proves little. After the bound, carry on as
; before. The bound counts rounds, not the clock. Do not leave out session 0:
; InventorySvc runs there. Nothing may run between this wait and the
; installer's check. A Restart Manager session keeps listing a program after
; it exits, so each round asks in a new one; each logs its start and end, and a
; listing for which Restart Manager reports a reason it could not close a
; program (another session, no permission, a critical service) also logs
; "restart required" (10005). When Restart Manager cannot be asked four times
; in a row, stop waiting: the installer's own check then most likely cannot
; ask either.
;
; Sets $0 to how many programs used the file at the last answer, or -1 when
; Restart Manager could not be asked.
!macro OasCloseTrays
  !ifndef OAS_RELEASE_SECONDS | OAS_SETTLE_SECONDS
    !error "OasCloseTrays needs OAS_RELEASE_SECONDS and OAS_SETTLE_SECONDS."
  !endif
  !define /redef /math OAS_RELEASE_ROUNDS ${OAS_RELEASE_SECONDS} * 2
  !define /redef /math OAS_SETTLE_ROUNDS ${OAS_SETTLE_SECONDS} * 2
  nsExec::ExecToLog `"$SYSDIR\taskkill.exe" /F /FI "IMAGENAME eq ${MAINBINARYNAME}.exe" /FI "SESSION ne 0"`
  Pop $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  ; $2: rounds so far; $R3: 1 once a program was named; $R8: free answers in
  ; a row; $R9: answers in a row that Restart Manager could not give.
  StrCpy $2 0
  StrCpy $R3 0
  StrCpy $R8 0
  StrCpy $R9 0
  ${Do}
    StrCpy $0 -1
    System::Call 'RSTRTMGR::RmStartSession(*i .r1, i 0, w) i .r3'
    ${If} $3 = 0
      System::Call 'RSTRTMGR::RmRegisterResources(i r1, i 1, *ws, i 0, p 0, i 0, p 0) i .r3' "$INSTDIR\${MAINBINARYNAME}.exe"
      ${If} $3 = 0
        System::Call 'RSTRTMGR::RmGetList(i r1, *i .r4, *i 0, p 0, *i .r5) i .r3'
        ${If} $3 = 0
          StrCpy $0 0
        ${ElseIf} $3 = 234 ; ERROR_MORE_DATA: $4 programs use it
          StrCpy $0 $4
          ; Name them when the wait starts, when one comes back after the file
          ; was free, and when the wait gives up.
          StrCpy $R2 ""
          ${If} $R3 = 0
            StrCpy $R2 "Waiting up to ${OAS_RELEASE_SECONDS} s for these to stop using ${MAINBINARYNAME}.exe:"
          ${ElseIf} $2 >= ${OAS_RELEASE_ROUNDS}
            StrCpy $R2 "Still in use after ${OAS_RELEASE_SECONDS} s, by:"
          ${ElseIf} $R8 > 0
            StrCpy $R2 "In use again, by:"
          ${EndIf}
          ${If} $R2 != ""
            StrCpy $R3 1
            ${OasDetail} "$R2"
            ; RM_PROCESS_INFO is 668 bytes: process id and start time (12),
            ; strAppName (256 WCHAR), strServiceShortName (64 WCHAR),
            ; ApplicationType, AppStatus, TSSessionId, bRestartable.
            IntOp $6 $4 * 668
            System::Alloc $6
            Pop $6
            ${If} $6 P<> 0
              StrCpy $7 $4
              System::Call 'RSTRTMGR::RmGetList(i r1, *i .r4, *i r7 r7, p r6, *i .r5) i .r3'
              ${If} $3 = 0
                ${If} $7 > 8
                  StrCpy $7 8
                ${EndIf}
                StrCpy $8 0
                ${DoWhile} $8 < $7
                  IntOp $5 $8 * 668
                  IntPtrOp $5 $6 + $5
                  System::Call '*$5(i .R6, i, i, &w256 .R4, &w64 .R5, i, i, i .R7)'
                  ${If} $R5 == ""
                    ${OasDetail} "  $R4 (process $R6, session $R7)"
                  ${Else}
                    ${OasDetail} "  $R4, service $R5 (process $R6, session $R7)"
                  ${EndIf}
                  IntOp $8 $8 + 1
                ${Loop}
              ${EndIf}
              System::Free $6
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
      System::Call 'RSTRTMGR::RmEndSession(i r1)'
    ${EndIf}
    ${If} $0 < 0
      StrCpy $R8 0
      IntOp $R9 $R9 + 1
      ${If} $R9 >= 4
        ${OasDetail} "Restart Manager could not be asked (error $3); not waiting."
        ${Break}
      ${EndIf}
    ${ElseIf} $0 = 0
      StrCpy $R9 0
      IntOp $R8 $R8 + 1
      ${If} $R8 > ${OAS_SETTLE_ROUNDS}
        ${Break}
      ${EndIf}
    ${Else}
      StrCpy $R8 0
      StrCpy $R9 0
    ${EndIf}
    ${If} $2 >= ${OAS_RELEASE_ROUNDS}
      ${Break}
    ${EndIf}
    IntOp $2 $2 + 1
    Sleep 500
  ${Loop}
  ${If} $0 = 0
  ${AndIf} $R3 = 1
    ; The file has been free since round $2 - $R8 + 1, half a second each.
    IntOp $3 $2 - $R8
    IntOp $3 $3 + 1
    IntOp $5 $3 % 2
    IntOp $5 $5 * 5
    IntOp $3 $3 / 2
    ${OasDetail} "No longer in use after about $3.$5 s."
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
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
  ; The scheduled task from the console tests would hold the owner lock.
  nsExec::ExecToLog `"$SYSDIR\schtasks.exe" /End /TN "\oas-svc\console-localservice"`
  Pop $0
  nsExec::ExecToLog `"$SYSDIR\schtasks.exe" /Delete /TN "\oas-svc\console-localservice" /F`
  Pop $0
  ; Restart Manager cannot close processes in other sessions, and would
  ; abort the install on another account's tray; they come back at the next
  ; sign-in or from the Start menu. Last, so that the installer's own check
  ; follows the wait at once.
  !insertmacro OasCloseTrays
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
