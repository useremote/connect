; Hooks for the Tauri NSIS installer, see bundle.windows.nsis.installerHooks in tauri.conf.json.

!macro NSIS_HOOK_PREUNINSTALL
  ; The uninstaller can delete %APPDATA%\dev.remote.host (dashboard address and device name; the pairing credential is in Credential Manager) when
  ; the "delete app data" box is ticked or /DELETEAPPDATA is passed. This installer never does that:
  ; the box is forced off here, so removing the app keeps the pairing and a reinstall reconnects.
  StrCpy $DeleteAppDataCheckboxState 0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Forget the remembered install folder, so a later install does not default to a folder that is gone.
  ; An update (a newer installer replacing this one) keeps it.
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
!macroend
