; Preserve the existing startup choice and Windows Startup Apps approval.
; An install or update repairs only an existing per-user Run value.
!macro NSIS_HOOK_POSTINSTALL
  Push $0
  ClearErrors
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}"
  IfErrors +2
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${PRODUCTNAME}" '$\"$INSTDIR\${MAINBINARYNAME}.exe$\"'
  Pop $0
!macroend
