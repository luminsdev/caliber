; Windows keeps whether a startup app is on or off apart from its command. The uninstaller
; already deletes the command, and this deletes the rest. An update keeps both.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${PRODUCTNAME}"
  ${EndIf}
!macroend
