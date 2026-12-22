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
; another account: the choice waits in host-level.pending beside the program, and Remote Host applies it as the
; signed-in user (src/level.rs), a lower level at once and a higher one after that user confirms, as in Settings.
; Administrative is left there only once the machine file says it; declined or failed, nothing changes.
;
; Virtual Display Driver (MIT, signed) is bundled but not installed here. Remote Host settings install it on demand
; with its own UAC prompt: Windows PowerShell from System32 runs installer-vdd.ps1 inline as an -EncodedCommand built
; in memory, so no script file is read from a folder the user can write. The script copies the bundled files into an
; admin-only folder, checks their SHA-256 there against hashes fixed at build time and installs them with pnputil, or
; stops at the first mismatch. Uninstalling removes the driver and its settings folder the same way, once Remote put it there. /NOVDD is still
; accepted and does nothing.

!include "${TAURIDIR}\installer-vdd.nsh"
!include "${TAURIDIR}\installer-level.nsh"
!define REMOTE_VDD_DIR "Remote Virtual Display Driver"

; Runs installer-vdd.ps1 elevated with $verb = VERB and $src = SRC.
!macro RemoteVddRun VERB SRC
  !insertmacro RemoteElevatedRun RemoteVddScript "${VERB}" "${SRC}"
!macroend

; Saves the capability level (src/level.rs) with installer-level.ps1, run the same way.
!macro RemoteLevelRun LEVEL
  !insertmacro RemoteElevatedRun RemoteLevelScript level "${LEVEL}"
!macroend

; Runs the script that macro SCRIPT builds elevated with $verb = VERB and $src = SRC. SRC reaches PowerShell only as
; base64 of its UTF-16, so no character in a folder name can end the string or add code. Leaves its exit code in $R0,
; or "cancelled" when it never started (UAC declined). Uses $R1-$R9 and puts them back.
!macro RemoteElevatedRun SCRIPT VERB SRC
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  ; The script, as UTF-16, in a zeroed buffer.
  System::Alloc 65536
  Pop $R1
  StrCpy $R0 "$$verb='${VERB}';$$src='';"
  System::Call 'kernel32::lstrcatW(p R1, t R0)'
  StrCpy $R0 "${SRC}"
  ${If} $R0 != ""
    System::Call 'kernel32::lstrlenW(t R0) i.R2'
    IntOp $R2 $R2 * 2
    StrCpy $R3 0
    System::Call 'crypt32::CryptBinaryToStringW(t R0, i R2, i 0x40000001, p 0, *i R3 R3)'
    IntOp $R4 $R3 * 2
    System::Alloc $R4
    Pop $R6
    System::Call 'crypt32::CryptBinaryToStringW(t R0, i R2, i 0x40000001, p R6, *i R3 R3)'
    StrCpy $R0 "$$src=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String('"
    System::Call 'kernel32::lstrcatW(p R1, t R0)'
    System::Call 'kernel32::lstrcatW(p R1, p R6)'
    StrCpy $R0 "'));"
    System::Call 'kernel32::lstrcatW(p R1, t R0)'
    System::Free $R6
  ${EndIf}
  StrCpy $R0 "$\n"
  System::Call 'kernel32::lstrcatW(p R1, t R0)'
  !insertmacro ${SCRIPT}
  System::Call 'kernel32::lstrlenW(p R1) i.R2'
  IntOp $R2 $R2 * 2
  ; Base64 of it: CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF.
  StrCpy $R3 0
  System::Call 'crypt32::CryptBinaryToStringW(p R1, i R2, i 0x40000001, p 0, *i R3 R3)'
  IntOp $R4 $R3 + 128
  IntOp $R4 $R4 * 2
  System::Alloc $R4
  Pop $R5
  StrCpy $R0 "-NoLogo -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand "
  System::Call 'kernel32::lstrcpyW(p R5, t R0)'
  IntOp $R4 $R3 * 2
  System::Alloc $R4
  Pop $R6
  System::Call 'crypt32::CryptBinaryToStringW(p R1, i R2, i 0x40000001, p R6, *i R3 R3) i.R4'
  System::Call 'kernel32::lstrcatW(p R5, p R6)'
  System::Free $R6
  System::Free $R1
  System::Alloc 64
  Pop $R7
  System::Call 'kernel32::lstrcpyW(p R7, t "runas")'
  System::Alloc 1040
  Pop $R8
  StrCpy $R0 "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
  System::Call 'kernel32::lstrcpyW(p R8, t R0)'
  ; SHELLEXECUTEINFOW: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC, SW_HIDE.
  System::Call '*(i 60, i 0x140, p $HWNDPARENT, p R7, p R8, p R5, p 0, i 0, p 0, p 0, p 0, p 0, i 0, p 0, p 0) p.R9'
  StrCpy $R0 "cancelled"
  ${If} $R4 <> 0
    System::Call 'shell32::ShellExecuteExW(p R9) i.R2'
    ${If} $R2 <> 0
      System::Call '*$R9(i, i, p, p, p, p, p, i, p, p, p, p, i, p, p .R3)'
      System::Call 'kernel32::WaitForSingleObject(p R3, i -1)'
      System::Call 'kernel32::GetExitCodeProcess(p R3, *i 0 R0)'
      System::Call 'kernel32::CloseHandle(p R3)'
    ${EndIf}
  ${EndIf}
  System::Free $R9
  System::Free $R8
  System::Free $R7
  System::Free $R5
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  Push $R2
  ; remote-host:// pairing links open Remote Host (src/deeplink.rs), for this user like the install itself.
  WriteRegStr HKCU "Software\Classes\remote-host" "" "URL:Remote Host pairing link"
  WriteRegStr HKCU "Software\Classes\remote-host" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\remote-host\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\remote-host\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  ; What people may do on this computer, as the level page chose (nothing when it was skipped: updates, passive and
  ; silent installs, or a machine file already there). An earlier unanswered choice goes: going never raises anything.
  ${If} $RemoteLevel != ""
    Delete "$INSTDIR\host-level.pending"
    StrCpy $R1 "$RemoteLevel"
    ${If} $RemoteLevel == "administrative"
      DetailPrint "Saving Administrative for this computer (Windows asks for permission)..."
      !insertmacro RemoteLevelRun "$RemoteLevel"
      ${If} $R0 == 0
        DetailPrint "Saved: Administrative for this computer."
      ${ElseIf} $R0 == "cancelled"
        StrCpy $R1 ""
        DetailPrint "Not saved, so nothing changed. You can raise the level later in Remote Host settings."
      ${Else}
        StrCpy $R1 ""
        DetailPrint "Could not save the level (code $R0), so nothing changed."
      ${EndIf}
    ${EndIf}
    ${If} $R1 != ""
      ClearErrors
      FileOpen $R0 "$INSTDIR\host-level.pending" w
      ${If} ${Errors}
        DetailPrint "Could not save the level. Choose it in Remote Host settings."
      ${Else}
        FileWrite $R0 "$R1"
        FileClose $R0
        DetailPrint "Remote Host applies the level when it opens."
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; The driver, only if Remote's installer put it there.
    ${If} ${FileExists} "$PROGRAMFILES64\${REMOTE_VDD_DIR}\*.*"
      Push $R0
      DetailPrint "Removing Virtual Display Driver (Windows asks for permission)..."
      !insertmacro RemoteVddRun uninstall ""
      DetailPrint "Virtual Display Driver removal: $R0"
      Pop $R0
    ${EndIf}
    ; The helper for Windows permission prompts, once Remote Host settings put it there. It runs as SYSTEM and is of no
    ; use without Remote Host. The folder itself: only administrators can look inside.
    ${If} ${FileExists} "$PROGRAMFILES64\Remote UAC Helper"
      Push $R0
      DetailPrint "Removing the helper for Windows permission prompts (Windows asks for permission)..."
      !insertmacro RemoteElevatedRun RemoteLevelScript uac-remove ""
      DetailPrint "Helper removal: $R0"
      Pop $R0
    ${EndIf}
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
