; Hooks for the Tauri NSIS installer, see bundle.windows.nsis.installerHooks in tauri.conf.json.
;
; Uninstalling keeps Remote's data by default: %APPDATA%\dev.remote.host (settings, dashboard address, device name,
; backups) and the pairing credential in Credential Manager, so a reinstall reconnects without pairing again.
; Ticking "Delete the application data" (or passing /DELETEAPPDATA) unpairs first, which tells the dashboard, then
; removes the folders, which Tauri does, and the credential, which POSTUNINSTALL does. An update never deletes anything.
; %ProgramData%\Remote\host-policy.json always stays: an administrator set it for everyone on the computer, and
; without it a reinstall would allow more than they chose.
;
; Nothing here asks for an administrator unless the level page chose Administrative, which installer-level.ps1 saves
; in the machine file after one UAC prompt. Nothing is written into a profile either, since the installer may run as
; another account: the choice waits in host-level.pending beside the program, and Remote Connect applies it as the
; signed-in user (src/level.rs), a lower level at once and a higher one after that user confirms, as in Settings.
; Administrative is left there only once the machine file says it; declined or failed, nothing changes.
;
; Virtual Display Driver (MIT, signed) is bundled but not installed here. Remote Connect settings install it on demand
; with its own UAC prompt: Remote Connect starts itself as administrator and runs installer-vdd.ps1, compiled into it, so
; no script file is read from a folder the user can write (src/elevation.rs). The script copies the bundled files into an
; admin-only folder, checks their SHA-256 there against hashes fixed at build time and installs them with pnputil, or
; stops at the first mismatch. Uninstalling removes the driver and its settings folder the same way, once Remote put it there. /NOVDD is still
; accepted and does nothing.

!define REMOTE_VDD_DIR "Remote Virtual Display Driver"

; Runs one administrator step (src/elevation.rs), after a UAC prompt that names Remote Connect. Leaves its exit code in
; $R0: 0 done, 1223 declined.
!macro RemoteAsAdmin VERB SRC
  nsExec::Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --as-admin ${VERB} "${SRC}"'
  Pop $R0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  Push $R2
  ; remote-host:// pairing links open Remote Connect (src/deeplink.rs), for this user like the install itself.
  WriteRegStr HKCU "Software\Classes\remote-host" "" "URL:Remote Connect pairing link"
  WriteRegStr HKCU "Software\Classes\remote-host" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\remote-host\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\remote-host\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  ; remote-connect and remote-engine work in new terminals: bin goes on this user's PATH. Rust edits it, because NSIS
  ; strings are too short for a long PATH (cli/src/path.rs). installer.nsi takes it off again when uninstalling.
  nsExec::Exec /TIMEOUT=60000 '"$INSTDIR\bin\remote-connect.exe" --setup-path add'
  Pop $R0
  ${If} $R0 != 0
    DetailPrint "Could not add the remote-connect command to PATH ($R0). It is in $INSTDIR\bin."
  ${EndIf}
  ; What people may do on this computer, as the level page chose (nothing when it was skipped: updates, passive and
  ; silent installs, or a machine file already there). An earlier unanswered choice goes: going never raises anything.
  ${If} $RemoteLevel != ""
    Delete "$INSTDIR\host-level.pending"
    StrCpy $R1 "$RemoteLevel"
    ${If} $RemoteLevel == "administrative"
      DetailPrint "Saving Administrative for this computer (Windows asks for permission)..."
      !insertmacro RemoteAsAdmin level "$RemoteLevel"
      ${If} $R0 == 0
        DetailPrint "Saved: Administrative for this computer."
      ${ElseIf} $R0 == 1223
        StrCpy $R1 ""
        DetailPrint "Not saved, so nothing changed. You can raise the level later in Remote Connect settings."
      ${Else}
        StrCpy $R1 ""
        DetailPrint "Could not save the level (code $R0), so nothing changed."
      ${EndIf}
    ${EndIf}
    ${If} $R1 != ""
      ClearErrors
      FileOpen $R0 "$INSTDIR\host-level.pending" w
      ${If} ${Errors}
        DetailPrint "Could not save the level. Choose it in Remote Connect settings."
      ${Else}
        FileWrite $R0 "$R1"
        FileClose $R0
        DetailPrint "Remote Connect applies the level when it opens."
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

; While Remote Connect is still here to do it.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ; The driver, only if Remote's installer put it there.
    ${If} ${FileExists} "$PROGRAMFILES64\${REMOTE_VDD_DIR}\*.*"
      Push $R0
      DetailPrint "Removing Virtual Display Driver (Windows asks for permission)..."
      !insertmacro RemoteAsAdmin uninstall ""
      DetailPrint "Virtual Display Driver removal: $R0"
      Pop $R0
    ${EndIf}
    ; The helper for Windows permission prompts, once Remote Connect settings put it there. It runs as SYSTEM and is of no
    ; use without Remote Connect. The folder itself: only administrators can look inside.
    ${If} ${FileExists} "$PROGRAMFILES64\Remote UAC Helper"
      Push $R0
      DetailPrint "Removing the helper for Windows permission prompts (Windows asks for permission)..."
      !insertmacro RemoteAsAdmin uac-remove ""
      DetailPrint "Helper removal: $R0"
      Pop $R0
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\remote-host"
    Delete "$INSTDIR\host-level.pending"
    ; Forget the remembered install folder, so a later install does not default to a folder that is gone.
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    ${If} $DeleteAppDataCheckboxState = 1
      ; Every saved pairing: Credential Manager entries whose target starts with "Remote host/".
      nsExec::Exec `powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "cmdkey /list | ForEach-Object { if ($$_ -match 'target=(Remote host/\S+)') { cmdkey /delete:$$($$Matches[1]) | Out-Null } }"`
      Pop $0
    ${EndIf}
  ${EndIf}
!macroend
