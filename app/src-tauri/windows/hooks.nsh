; Grace's steps in Tauri's Windows installer (bundle.windows.nsis.installerHooks).

; Before uninstalling: take Grace's hook entries out of every project's Claude
; Code settings, so no block outlives the app. They run Grace's copy of the CLI
; in ~/.grace/bin, which uninstalling leaves in place.
;
; An installer updating Grace runs this uninstaller in place, as
; "$INSTDIR\uninstall.exe" with "_?=", and then installs the new version, which
; keeps that copy up to date. The entries stay then. Uninstalling from Windows'
; settings runs a copy of the uninstaller from the temporary folder instead.
!macro NSIS_HOOK_PREUNINSTALL
  Push $0
  StrCpy $0 $EXEPATH "" -13
  ${If} $0 != "uninstall.exe"
  ${AndIf} ${FileExists} "$INSTDIR\grace.exe"
    ; Hidden, and waits. If it fails, each entry left fails open: Claude Code
    ; goes ahead when a hook's program is missing.
    nsExec::Exec '"$INSTDIR\grace.exe" hook remove --all --yes'
    Pop $0
  ${EndIf}
  Pop $0
!macroend
