; Per-user installer: no administrator password, nothing outside the person's profile.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef BIN
  !error "BIN (folder with takeo-app.exe and takeo.exe) is required"
!endif
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Takeo"

Name "Takeo"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Takeo"
InstallDirRegKey HKCU "Software\Takeo" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Takeo"
VIAddVersionKey "FileDescription" "Instalador do Takeo"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Andrey Quadros"

!define MUI_ICON "takeo.ico"
!define MUI_UNICON "takeo.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Takeo.exe"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "English"

Section
  SetOutPath "$INSTDIR"
  ; An app that is still open keeps its file locked: ask instead of failing half way.
  retry:
  ClearErrors
  File "/oname=Takeo.exe" "${BIN}\takeo-app.exe"
  IfErrors 0 +3
    MessageBox MB_RETRYCANCEL "Feche o Takeo para continuar." IDRETRY retry
    Abort
  SetOutPath "$INSTDIR\cli"
  File "${BIN}\takeo.exe"
  SetOutPath "$INSTDIR\scenery"
  File "${BIN}\scenery\*.webp"
  SetOutPath "$INSTDIR"
  File "..\..\THIRD-PARTY-NOTICES.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Takeo.lnk" "$INSTDIR\Takeo.exe"
  WriteRegStr HKCU "Software\Takeo" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Takeo"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Takeo.exe"
  WriteRegStr HKCU "${KEY}" "Publisher" "Andrey Quadros"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" "$0"
SectionEnd

; Recordings, settings and voice models belong to the person and are left alone.
Section Uninstall
  ; The programs go first: without this, an open one would stay on the disk with nothing left to uninstall it.
  retry:
  ClearErrors
  Delete "$INSTDIR\Takeo.exe"
  Delete "$INSTDIR\cli\takeo.exe"
  IfErrors 0 +3
    MessageBox MB_RETRYCANCEL "Feche o Takeo para continuar." /SD IDCANCEL IDRETRY retry
    Abort
  RMDir "$INSTDIR\cli"
  Delete "$INSTDIR\scenery\*.webp"
  RMDir "$INSTDIR\scenery"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Takeo.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\Takeo"
SectionEnd
