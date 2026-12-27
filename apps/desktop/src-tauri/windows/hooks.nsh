; Removes a copy that an older MSI put in. Tauri's own setup program does it as well, but
; - not if there is a copy of the setup program too. Removing one later would then delete the
;   app of the other. So once more right before the files are written.
; - with a question from Windows, also in an update that the user has confirmed in the app. So
;   there it is done before the first page.
!define RR_LIST "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define MUI_CUSTOMFUNCTION_GUIINIT rrBeforeTheFirstPage

!macro RR_REMOVE_MSI
  Push $R0
  Push $R1
  Push $R2
  StrCpy $R0 0
  rr_msi_next:
    EnumRegKey $R1 HKLM "${RR_LIST}" $R0
    StrCmp $R1 "" rr_msi_done
    IntOp $R0 $R0 + 1
    ; An MSI has a GUID for a name
    StrCpy $R2 $R1 1
    StrCmp $R2 "{" 0 rr_msi_next
    ReadRegStr $R2 HKLM "${RR_LIST}\$R1" "DisplayName"
    StrCmp $R2 "${PRODUCTNAME}" 0 rr_msi_next
    ReadRegStr $R2 HKLM "${RR_LIST}\$R1" "Publisher"
    StrCmp $R2 "${MANUFACTURER}" 0 rr_msi_next
    ReadRegDWORD $R2 HKLM "${RR_LIST}\$R1" "WindowsInstaller"
    StrCmp $R2 1 0 rr_msi_next
    Push $R1
    ; A file in use would be deleted at the next start of Windows, and that is then the new one
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    Pop $R1
    ExecWait '"$SYSDIR\msiexec.exe" /x $R1 /qn /norestart' $R2
  rr_msi_done:
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

; Only this one is put in where a function may stand and the names are known
!macro NSIS_HOOK_PREFINISHPAGE
  Function rrBeforeTheFirstPage
    ${If} $PassiveMode = 1
      !insertmacro RR_REMOVE_MSI
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro RR_REMOVE_MSI
  ; It takes an empty folder along
  SetOutPath $INSTDIR
!macroend
