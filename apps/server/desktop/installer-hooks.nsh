; Remote Server's additions to Tauri's installer. The server is a separate node.exe inside the install folder, so it
; is stopped before files change and started again after an upgrade. Accounts and backups are outside the install
; folder, in %LOCALAPPDATA%\Remote\dashboard: they are removed only when someone at the uninstaller says so, never by
; a silent or passive run.

!define REMOTE_DATA "$LOCALAPPDATA\Remote\dashboard"
!define REMOTE_CLI '"$INSTDIR\node\node.exe" "$INSTDIR\server\apps\server\cli\main.ts"'

; --remember lets the next install start it again (resume). A copy from before that option is stopped without it.
!macro REMOTE_STOP_SERVER
  ${If} ${FileExists} "$INSTDIR\node\node.exe"
  ${AndIf} ${FileExists} "$INSTDIR\server\apps\server\cli\main.ts"
    DetailPrint "Stopping Remote Server"
    nsExec::ExecToLog /TIMEOUT=90000 '${REMOTE_CLI} stop --remember --json'
    Pop $0
    ${If} $0 != 0
      nsExec::ExecToLog /TIMEOUT=90000 '${REMOTE_CLI} stop --json'
      Pop $0
    ${EndIf}
    ${If} $0 != 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "Remote Server couldn't be stopped. Restart this computer, then try again." /SD IDOK
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro REMOTE_STOP_SERVER
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Not nsExec: the server it starts would keep nsExec's output pipe open.
  ExecShellWait "open" "$INSTDIR\node\node.exe" '"$INSTDIR\server\apps\server\cli\main.ts" resume --json' SW_HIDE
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro REMOTE_STOP_SERVER
  ${If} $UpdateMode <> 1
    ; The firewall rule was added with administrator approval, so removing it needs that too.
    nsExec::Exec '"$SYSDIR\netsh.exe" advfirewall firewall show rule name="Remote Server"'
    Pop $0
    ${If} $0 = 0
      ${If} ${Silent}
      ${OrIf} $PassiveMode = 1
        ; Works when already elevated; otherwise the rule stays, and nothing listens behind it.
        nsExec::Exec '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="Remote Server"'
        Pop $0
      ${Else}
        MessageBox MB_OK|MB_ICONINFORMATION "Remote Server added a Windows Firewall rule so your other devices could reach it. Windows asks once to remove it. Choose Yes."
        ExecShellWait "runas" "$SYSDIR\netsh.exe" 'advfirewall firewall delete rule name="Remote Server"' SW_HIDE
      ${EndIf}
    ${EndIf}

    ${IfNot} ${Silent}
    ${AndIf} $PassiveMode <> 1
    ${AndIf} ${FileExists} "${REMOTE_DATA}\*.*"
      MessageBox MB_YESNO|MB_ICONQUESTION "Keep your accounts and backups? Choose Yes if you might install Remote Server again.$\n$\nThey are in ${REMOTE_DATA}" /SD IDYES IDYES remote_keep_data
      RMDir /r "${REMOTE_DATA}"
      remote_keep_data:
    ${EndIf}
  ${EndIf}
!macroend
