; Installs SlothBar for the current user, without administrator rights.
; packaging/package.py passes VERSION, NUMBERS, SOURCE, ICON and OUTPUT.

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user
ManifestDPIAware true

!include "MUI2.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "WinVer.nsh"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SlothBar"
!define EXPLORER_KEY "Software\Microsoft\Windows\CurrentVersion"
; Every running copy holds this mutex.
!define MUTEX "Local\SlothBar.Instance"

Name "SlothBar"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\SlothBar"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
BrandingText "SlothBar ${VERSION}, unsigned"

VIProductVersion "${NUMBERS}.0"
VIAddVersionKey "ProductName" "SlothBar"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${NUMBERS}"
VIAddVersionKey "FileDescription" "SlothBar installer"
VIAddVersionKey "LegalCopyright" "Licensed under the Apache License 2.0"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\slothbar.exe"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Asks the user to quit SlothBar, because Windows cannot replace a running program. A silent run
; stops with exit code 2 instead, so that monitoring never ends without notice.
!macro WaitUntilClosed
  check:
    System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "${MUTEX}") p .r0'
    ${If} $0 P<> 0
      System::Call 'kernel32::CloseHandle(p r0)'
      MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION \
        "SlothBar is running. Right-click its icon near the clock, choose Quit SlothBar, and then choose Retry." \
        /SD IDCANCEL IDRETRY check
      SetErrorLevel 2
      Quit
    ${EndIf}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "SlothBar needs 64-bit Windows 10 or later." /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
  !insertmacro WaitUntilClosed
FunctionEnd

Function un.onInit
  !insertmacro WaitUntilClosed
FunctionEnd

Section "SlothBar"
  SetOutPath "$INSTDIR"
  File "${SOURCE}\slothbar.exe"
  File "${SOURCE}\slothbar-cli.exe"
  File "${SOURCE}\slothbar-traffic-helper.exe"
  File "${SOURCE}\LICENSE.txt"
  File "${SOURCE}\THIRD-PARTY-LICENSES.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\SlothBar.lnk" "$INSTDIR\slothbar.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "SlothBar"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\slothbar.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "SlothBar contributors"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://github.com/Hashamjavedofficial/slothbar"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
  ; Only what was installed. The folder stays if the user keeps anything else in it.
  Delete "$INSTDIR\slothbar.exe"
  Delete "$INSTDIR\slothbar-cli.exe"
  Delete "$INSTDIR\slothbar-traffic-helper.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\SlothBar.lnk"
  ; Starting at sign-in, and the switch that Task Manager keeps for it.
  DeleteRegValue HKCU "${EXPLORER_KEY}\Run" "SlothBar"
  DeleteRegValue HKCU "${EXPLORER_KEY}\Explorer\StartupApproved\Run" "SlothBar"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"

  ${If} ${FileExists} "$LOCALAPPDATA\SlothBar\*.*"
    ; A silent run keeps the data, unless it was started with /DELETEDATA.
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/DELETEDATA" $1
    ${If} ${Errors}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
        "Also delete SlothBar's settings, usage history and backups? This cannot be undone. Reports that SlothBar saved are kept." \
        /SD IDNO IDNO keep
    ${EndIf}
    Delete "$LOCALAPPDATA\SlothBar\settings.toml"
    ; Files that SlothBar could not read, such as settings.unreadable-1.toml.
    Delete "$LOCALAPPDATA\SlothBar\settings.*.toml"
    Delete "$LOCALAPPDATA\SlothBar\history.db"
    Delete "$LOCALAPPDATA\SlothBar\history.db-shm"
    Delete "$LOCALAPPDATA\SlothBar\history.db-wal"
    ; Copies such as history.backup.db.
    Delete "$LOCALAPPDATA\SlothBar\history.*.db"
    Delete "$LOCALAPPDATA\SlothBar\instance.lock"
    RMDir "$LOCALAPPDATA\SlothBar"
    keep:
  ${EndIf}
SectionEnd
