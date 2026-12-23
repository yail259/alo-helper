; Alo's installer steps (Tauri NSIS hooks).

!macro NSIS_HOOK_PREINSTALL
  ; Alo locks its own files while it runs: pause the keep-alive task and close every Alo first.
  nsExec::Exec 'schtasks.exe /Change /TN "Alo keep-alive" /DISABLE'
  nsExec::Exec 'schtasks.exe /End /TN "Alo keep-alive"'
  nsExec::Exec 'taskkill.exe /IM Alo.exe /F'
  Sleep 800
  nsExec::Exec 'taskkill.exe /IM Alo.exe /F'
  ; the old Python Alo: remove its program files (her settings and history in %APPDATA%\Alo stay)
  IfFileExists "$LOCALAPPDATA\Programs\Alo\unins000.exe" 0 alo_old_gone
    DetailPrint "Removing the old Alo..."
    ExecWait '"$LOCALAPPDATA\Programs\Alo\unins000.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
    ; Inno's uninstaller hands over to a copy of itself and returns at once; the copy deletes the old
    ; Startup and Start menu shortcuts (the same paths we create). Wait until it is done (up to 30 s).
    StrCpy $R9 0
    alo_old_wait:
      IfFileExists "$LOCALAPPDATA\Programs\Alo\unins000.exe" 0 alo_old_gone
      IntOp $R9 $R9 + 1
      IntCmp $R9 60 alo_old_gone
      Sleep 500
      Goto alo_old_wait
  alo_old_gone:
  Delete "$SMSTARTUP\Alo.lnk"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; start Alo when she signs in
  CreateShortCut "$SMSTARTUP\Alo.lnk" "$INSTDIR\Alo.exe" "--startup"
  ; remote help (RustDesk, kept off until the family is let in), on a full install: needs Windows' OK, so
  ; never during a silent update
  IfSilent alo_rd_done
  IfFileExists "$INSTDIR\rustdesk\rustdesk.msi" 0 alo_rd_done
  IfFileExists "$PROGRAMFILES64\Alo Remote Help\gate.ps1" alo_rd_setup
  IfFileExists "$PROGRAMFILES64\RustDesk\rustdesk.exe" 0 alo_rd_setup
    ; somebody already uses RustDesk here: Alo would change how it works, so ask
    MessageBox MB_YESNO|MB_ICONQUESTION "RustDesk is already on this computer. Shall Alo look after it?$\r$\n$\r$\nYes: it stays off, and the family connects from the Alo app after someone here says yes. The RustDesk password set before stops working.$\r$\nNo: Alo leaves it alone, and can't offer remote help." IDYES alo_rd_setup
    Goto alo_rd_done
  alo_rd_setup:
    DetailPrint "Setting up remote help, so your family can help from afar. Windows will ask if this is OK: press Yes."
    ReadEnvStr $0 USERDOMAIN
    ReadEnvStr $1 USERNAME
    ExecShellWait "runas" "powershell.exe" '-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$INSTDIR\rustdesk\setup_rustdesk.ps1" -Owner "$0\$1" -Msi "$INSTDIR\rustdesk\rustdesk.msi"' SW_HIDE
  alo_rd_done:
  ; started here so Alo also starts after a silent update
  Exec '"$INSTDIR\Alo.exe"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'schtasks.exe /Delete /TN "Alo keep-alive" /F'
  nsExec::Exec 'taskkill.exe /IM Alo.exe /F'
  Delete "$SMSTARTUP\Alo.lnk"
  ; "Delete the application data" ticked (never during an update): unlink the PC from the family first
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ExecWait '"$INSTDIR\Alo.exe" --forget'
  ${EndIf}
  ; remote help goes with Alo (Windows asks once). If they say no, it stays switched off.
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\Alo Remote Help\gate.ps1"
    ExecShellWait "runas" "powershell.exe" '-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PROGRAMFILES64\Alo Remote Help\gate.ps1" -Do remove' SW_HIDE
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; ...then her history, notes, settings and the PC's key (Alo keeps them in %APPDATA%\Alo)
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RmDir /r "$APPDATA\Alo"
  ${EndIf}
!macroend
