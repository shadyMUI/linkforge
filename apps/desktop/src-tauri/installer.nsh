; LinkForge installer steps: stop the daemon before its file changes, and
; start it at sign-in for the current user.
!define LINKFORGE_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM linkforge-daemon.exe'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "${LINKFORGE_RUN_KEY}" "LinkForge" '"$INSTDIR\${MAINBINARYNAME}.exe" --start-daemon'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /F /IM linkforge-daemon.exe'
  Pop $0
  DeleteRegValue HKCU "${LINKFORGE_RUN_KEY}" "LinkForge"
!macroend
