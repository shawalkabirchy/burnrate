; Burnrate installer hooks.
; Before uninstalling (which also happens during an update), put back the Claude Code
; statusline that Burnrate's live feed replaced, so Claude Code is never left pointing
; at a missing program. Burnrate turns the live feed back on after an update.

!macro NSIS_HOOK_PREUNINSTALL
  IfFileExists "$INSTDIR\burnrate-statusline.exe" 0 +2
    nsExec::Exec '"$INSTDIR\burnrate-statusline.exe" --uninstall'
!macroend
