!define LEDGERLIT_BACKUP_HOOK_DIR "${__FILEDIR__}"

!macro NSIS_HOOK_PREINSTALL
  ; Tauri's pre-install hook runs before its normal running-app check.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File /oname=ledgerlit-update-backup.exe "${LEDGERLIT_BACKUP_HOOK_DIR}\..\target\release\examples\update_backup.exe"
  DetailPrint "Checking for LedgerLit books to back up"
  nsExec::ExecToStack '"$PLUGINSDIR\ledgerlit-update-backup.exe" "$LOCALAPPDATA\in.ledgerlit.desktop"'
  Pop $0
  Pop $1
  SetOutPath "$INSTDIR"
  ${If} $0 != "0"
    DetailPrint "The pre-update backup failed. $1"
    IfSilent +2
    MessageBox MB_OK|MB_ICONSTOP "LedgerLit could not verify a backup of your books. The update has stopped.$\r$\n$\r$\n$1"
    SetErrorLevel 1
    Abort
  ${EndIf}
  ${If} $1 != ""
    DetailPrint "Verified update backup saved to $1"
  ${EndIf}
!macroend
