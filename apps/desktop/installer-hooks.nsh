; Hooks for the Tauri NSIS installer, see bundle.windows.nsis.installerHooks in tauri.conf.json.
;
; Uninstalling keeps Remote's data by default: %APPDATA%\dev.remote.host (settings, dashboard address, device name,
; backups) and the pairing credential in Credential Manager, so a reinstall reconnects without pairing again.
; Ticking "Delete the application data" (or passing /DELETEAPPDATA) removes the folders, which Tauri does, and the
; credential, which POSTUNINSTALL does. An update never deletes anything.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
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
