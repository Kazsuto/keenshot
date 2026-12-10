; File Explorer's right-click menu on image files gets "Annotate with KeenShot", which opens the file in
; KeenShot's editor (`--edit <file>`). Windows 11 lists it under "Show more options".
!define KEENSHOT_ANNOTATE "Software\Classes\SystemFileAssociations\image\shell\KeenShot.Annotate"
; A KeenShot project (`.keenshot`) opens in the editor on a double-click.
!define KEENSHOT_PROJECT "Software\Classes\KeenShot.Project"
!define KEENSHOT_EXTENSION "Software\Classes\.keenshot"

; Tauri's template closes a running keenshot.exe only, while an agent keeps `keenshot-cli.exe mcp` open for its
; whole session: the same question for it, so its file can be replaced or deleted. The agent starts it again. The
; question names it by what the user knows, an AI agent using KeenShot, not by the file's name.
!macro KEENSHOT_CLOSE_CLI
  StrCpy $R9 "KeenShot (in use by an AI agent)"
  StrCmp $LANGUAGE 1036 0 +2
    StrCpy $R9 "KeenShot (utilisé par un agent IA)"
  !insertmacro CheckIfAppIsRunning "$INSTDIR\keenshot-cli.exe" "$R9"
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro KEENSHOT_CLOSE_CLI
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro KEENSHOT_CLOSE_CLI
  ; Takes its folder out of the user's PATH, if "Add to PATH" put it there, and KeenShot out of the agents connected
  ; to it, whose entry would point to a file gone; an update keeps both. An update made by hand uninstalls first,
  ; without saying it is one: both are noted for the installation that follows (POSTINSTALL).
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$INSTDIR\keenshot-cli.exe"
    nsExec::Exec '"$INSTDIR\keenshot-cli.exe" path --remove'
    Pop $0
    nsExec::Exec '"$INSTDIR\keenshot-cli.exe" agents --disconnect'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  StrCpy $0 "Annotate with KeenShot"
  StrCpy $1 "KeenShot project"
  StrCmp $LANGUAGE 1036 0 +3
    StrCpy $0 "Annoter avec KeenShot"
    StrCpy $1 "Projet KeenShot"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}" "" "$0"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}" "Icon" "$INSTDIR\${MAINBINARYNAME}.exe"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --edit "%1"'
  WriteRegStr SHCTX "${KEENSHOT_PROJECT}" "" "$1"
  WriteRegStr SHCTX "${KEENSHOT_PROJECT}\DefaultIcon" "" '"$INSTDIR\${MAINBINARYNAME}.exe",0'
  WriteRegStr SHCTX "${KEENSHOT_PROJECT}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --edit "%1"'
  WriteRegStr SHCTX "${KEENSHOT_EXTENSION}" "" "KeenShot.Project"
  ; SHCNE_ASSOCCHANGED: File Explorer shows the new icon and handler without a restart.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ; What the uninstaller of a version just replaced took out (PREUNINSTALL): the agents and the PATH entry, put back.
  nsExec::Exec '"$INSTDIR\keenshot-cli.exe" agents --reconnect'
  Pop $0
  nsExec::Exec '"$INSTDIR\keenshot-cli.exe" path --restore'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri's own uninstaller removes the start with Windows (`shell::set_autostart`) unless given `/UPDATE`, which an
  ; installer run by hand over an older version does not pass: KeenShot writes it again at launch from its settings.
  DeleteRegKey SHCTX "${KEENSHOT_ANNOTATE}"
  DeleteRegKey SHCTX "${KEENSHOT_PROJECT}"
  ; `.keenshot` only while it still opens with KeenShot: another application may have taken it since.
  ReadRegStr $0 SHCTX "${KEENSHOT_EXTENSION}" ""
  ${If} $0 == "KeenShot.Project"
    DeleteRegKey SHCTX "${KEENSHOT_EXTENSION}"
  ${EndIf}
  ; KeenShot registers its keenshot:// links for the user at each launch (`shell::register_links`).
  DeleteRegKey HKCU "Software\Classes\keenshot"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
