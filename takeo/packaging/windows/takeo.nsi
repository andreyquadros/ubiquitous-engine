; Per-user installer: no administrator password, nothing outside the person's profile.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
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

; Written next to its place, which it takes in one step: there is always a whole program there.
!macro Program FROM TO
  File "/oname=${TO}.new" "${FROM}"
  StrCpy $0 0
  ${Do}
    System::Call 'kernel32::MoveFileEx(t "$INSTDIR\${TO}.new", t "$INSTDIR\${TO}", i 1) i .r1'
    ${If} $1 <> 0
      ${ExitDo}
    ${EndIf}
    ; A program that is open keeps its file locked. Takeo updates itself with nobody to ask, after its own end:
    ; the system only needs a moment more.
    IntOp $0 $0 + 1
    ${If} ${Silent}
    ${AndIf} $0 < 40
      Sleep 250
    ${ElseIf} ${Cmd} `MessageBox MB_RETRYCANCEL "Feche o Takeo para continuar." /SD IDCANCEL IDCANCEL`
      Delete "$INSTDIR\${TO}.new"
      Abort
    ${EndIf}
  ${Loop}
!macroend

Section
  SetOutPath "$INSTDIR"
  !insertmacro Program "${BIN}\takeo-app.exe" "Takeo.exe"
  CreateDirectory "$INSTDIR\cli"
  !insertmacro Program "${BIN}\takeo.exe" "cli\takeo.exe"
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
  ; New versions that were waiting.
  RMDir /r "$LOCALAPPDATA\Takeo\updates"
  Delete "$INSTDIR\scenery\*.webp"
  RMDir "$INSTDIR\scenery"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Takeo.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\Takeo"
SectionEnd
