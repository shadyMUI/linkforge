; LinkForge installer steps: stop both programs before their files change (the
; one beside the clock first, because it starts the other one again), and start
; LinkForge without a window at sign-in for the current user.
!define LINKFORGE_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM linkforge-desktop.exe'
  Pop $0
  nsExec::Exec 'taskkill /F /IM linkforge-daemon.exe'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "${LINKFORGE_RUN_KEY}" "LinkForge" '"$INSTDIR\${MAINBINARYNAME}.exe" --background'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /F /IM linkforge-desktop.exe'
  Pop $0
  nsExec::Exec 'taskkill /F /IM linkforge-daemon.exe'
  Pop $0
  DeleteRegValue HKCU "${LINKFORGE_RUN_KEY}" "LinkForge"
!macroend
