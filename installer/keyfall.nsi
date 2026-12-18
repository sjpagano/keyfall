; Keyfall installer (NSIS). Installs for the current user only (no admin prompt), into
; %LOCALAPPDATA%\Programs\Keyfall, so the app can update itself in place.
; Build: makensis -DVERSION=1.2.3 -DSRC=path\to\folder\with\Keyfall.exe installer/keyfall.nsi

Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef SRC
  !define SRC "dist/Keyfall"
!endif
!ifndef OUT
  !define OUT "dist/Keyfall-setup.exe"
!endif

Name "Keyfall"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Keyfall"
InstallDirRegKey HKCU "Software\Keyfall" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Keyfall ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Keyfall"
VIAddVersionKey "FileDescription" "Keyfall installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "../assets/icon.ico"
!define MUI_UNICON "../assets/icon.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "This will install Keyfall ${VERSION}, a piano visualizer with a built-in grand piano.$\r$\n$\r$\nKeyfall installs just for you, so no administrator permission is needed. It updates itself from inside the app."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Keyfall.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Keyfall"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Keyfall"

Section "Keyfall" SecMain
  SectionIn RO
  ; close a running copy so its program file can be replaced
  nsExec::Exec 'taskkill /IM Keyfall.exe /F'
  Sleep 300
  SetOutPath "$INSTDIR"
  File "${SRC}\Keyfall.exe"
  File "${SRC}\README.md"
  File "${SRC}\CREDITS.md"
  File "${SRC}\LICENSE"
  File "${SRC}\demo-song.mid"
  CreateDirectory "$INSTDIR\soundfonts"
  SetOutPath "$INSTDIR\soundfonts"
  File "${SRC}\soundfonts\README.txt"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall Keyfall.exe"
  CreateShortcut "$SMPROGRAMS\Keyfall.lnk" "$INSTDIR\Keyfall.exe"
  WriteRegStr HKCU "Software\Keyfall" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Keyfall"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "Publisher" "Keyfall"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\Keyfall.exe"
  WriteRegStr HKCU "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\Uninstall Keyfall.exe"'
  WriteRegStr HKCU "${UNINST}" "URLInfoAbout" "https://github.com/sjpagano/keyfall"
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
  ; keyfall://join/... invite links open Keyfall and join the room
  WriteRegStr HKCU "Software\Classes\keyfall" "" "URL:Keyfall room"
  WriteRegStr HKCU "Software\Classes\keyfall" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\keyfall\DefaultIcon" "" "$INSTDIR\Keyfall.exe,0"
  WriteRegStr HKCU "Software\Classes\keyfall\shell\open\command" "" '"$INSTDIR\Keyfall.exe" "%1"'
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\Keyfall.lnk" "$INSTDIR\Keyfall.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "The app."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "A Keyfall icon on your desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  nsExec::Exec 'taskkill /IM Keyfall.exe /F'
  Sleep 300
  Delete "$SMPROGRAMS\Keyfall.lnk"
  Delete "$DESKTOP\Keyfall.lnk"
  Delete "$INSTDIR\Keyfall.exe"
  Delete "$INSTDIR\Keyfall.old"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\CREDITS.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\demo-song.mid"
  Delete "$INSTDIR\keyfall.log"
  Delete "$INSTDIR\soundfonts\README.txt"
  Delete "$INSTDIR\Uninstall Keyfall.exe"
  ; only ever wipe a folder that is Keyfall's own
  StrCpy $0 "$INSTDIR" "" -7
  StrCmp $0 "Keyfall" 0 keep
  MessageBox MB_YESNO|MB_ICONQUESTION "Also delete your Keyfall settings, looks, songs, recordings, clips and the piano sound?$\r$\n$\r$\nChoose No to keep them for next time." /SD IDNO IDNO keep
    RMDir /r "$INSTDIR"
  keep:
  RMDir "$INSTDIR\soundfonts"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\Keyfall"
  DeleteRegKey HKCU "Software\Classes\keyfall"
SectionEnd
