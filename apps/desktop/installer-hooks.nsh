; Hooks for the Tauri NSIS installer, see bundle.windows.nsis.installerHooks in tauri.conf.json.
;
; Uninstalling keeps Remote's data by default: %APPDATA%\dev.remote.host (settings, dashboard address, device name,
; backups) and the pairing credential in Credential Manager, so a reinstall reconnects without pairing again.
; Ticking "Delete the application data" (or passing /DELETEAPPDATA) removes the folders, which Tauri does, and the
; credential, which POSTUNINSTALL does. An update never deletes anything.
;
; Virtual Display Driver (MIT, signed) is installed with Remote Host, unless the installer gets /NOVDD. Only this step
; is elevated: one UAC prompt for Windows PowerShell from System32, which runs installer-vdd.ps1 inline as an
; -EncodedCommand built in memory, so no script file is read from a folder the user can write. The script copies
; the bundled files into an admin-only folder, checks their SHA-256 there against hashes fixed at build time and
; installs them with pnputil, or stops at the first mismatch. Declining the prompt still installs Remote; Settings
; then shows the driver missing, and running the installer again offers it again. Silent installs (/S) prompt
; too. Uninstalling removes the driver the same way, once Remote put it there. Remote settings uses the same
; embedded script and prompts separately when the user chooses Install or Remove.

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
  ; What people may do on this computer, when the level page chose something other than Control (the default without
  ; a policy). Its own UAC prompt; declining leaves Control.
  ${If} $RemoteLevel != ""
    DetailPrint "Saving what people may do on this computer (Windows asks for permission)..."
    !insertmacro RemoteLevelRun "$RemoteLevel"
    ${If} $R0 == 0
      DetailPrint "Saved: $RemoteLevel."
    ${ElseIf} $R0 == "cancelled"
      DetailPrint "Not saved, so people get Control. An administrator can change it in Remote Host settings."
    ${Else}
      DetailPrint "Could not save the level (code $R0). People get Control."
    ${EndIf}
  ${EndIf}
  ClearErrors
  ${GetOptions} $InstallerArgs "/NOVDD" $R0
  ${If} ${Errors}
  ${AndIf} ${IsNativeAMD64}
    ; An existing driver can still be missing its configuration.
    StrCpy $R1 0
    StrCpy $R2 ""
    ${Do}
      EnumRegKey $R0 HKLM "SYSTEM\CurrentControlSet\Enum\ROOT\DISPLAY" $R1
      ${IfThen} $R0 == "" ${|} ${ExitDo} ${|}
      ReadRegStr $R2 HKLM "SYSTEM\CurrentControlSet\Enum\ROOT\DISPLAY\$R0" "DeviceDesc"
      ${StrLoc} $R2 $R2 "Virtual Display Driver" ">"
      ${If} $R2 != ""
        ReadRegStr $R2 HKLM "SYSTEM\CurrentControlSet\Enum\ROOT\DISPLAY\$R0" "Driver"
        ${IfThen} $R2 != "" ${|} ${ExitDo} ${|}
      ${EndIf}
      IntOp $R1 $R1 + 1
    ${Loop}
    ${If} $R2 != ""
      DetailPrint "Virtual Display Driver is already installed."
      ${IfNot} ${FileExists} "C:\VirtualDisplayDriver\vdd_settings.xml"
        !insertmacro RemoteVddRun settings ""
        ${If} $R0 != 0
          DetailPrint "Could not create virtual display settings ($R0)."
        ${EndIf}
      ${EndIf}
    ${Else}
      DetailPrint "Installing Virtual Display Driver (Windows asks for permission)..."
      !insertmacro RemoteVddRun install "$INSTDIR\vdd"
      ${If} $R0 == 0
      ${OrIf} $R0 == 3010
        DetailPrint "Installed Virtual Display Driver. It stays off until you turn it on in Remote Host."
      ${ElseIf} $R0 == "cancelled"
        DetailPrint "Skipped Virtual Display Driver. Run this installer again to add it."
      ${Else}
        DetailPrint "Virtual Display Driver was not installed (code $R0)."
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
    DeleteRegKey HKCU "Software\Classes\remote-host"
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
