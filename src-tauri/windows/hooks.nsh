; File Explorer's right-click menu on image files gets "Annotate with KeenShot", which opens the file in
; KeenShot's editor (`--edit <file>`). Windows 11 lists it under "Show more options".
!define KEENSHOT_ANNOTATE "Software\Classes\SystemFileAssociations\image\shell\KeenShot.Annotate"

!macro NSIS_HOOK_POSTINSTALL
  StrCpy $0 "Annotate with KeenShot"
  StrCmp $LANGUAGE 1036 0 +2
    StrCpy $0 "Annoter avec KeenShot"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}" "" "$0"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}" "Icon" "$INSTDIR\${MAINBINARYNAME}.exe"
  WriteRegStr SHCTX "${KEENSHOT_ANNOTATE}\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" --edit "%1"'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey SHCTX "${KEENSHOT_ANNOTATE}"
  ; KeenShot registers its keenshot:// links for the user at each launch (`shell::register_links`).
  DeleteRegKey HKCU "Software\Classes\keenshot"
!macroend
