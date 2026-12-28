; The Windows installer, for the current user only. It has both apps and installs one: the native one
; where WinUI runs (Windows 11 24H2 or later), else the Tauri one.
;
;   makensis -NOCD -DVERSION=1.2.3-alpha1 -DNUMBERS=1.2.3 -DNATIVE=<exe> -DTAURI=<exe> -DICON=<ico> -DOUTPUT=<setup.exe> \
;     -DAPP_RUNTIME=<WindowsAppRuntimeInstall-x64.exe> -DWEBVIEW2=<MicrosoftEdgeWebview2Setup.exe> \
;     windows.nsi
;
; The folder, the executable and the registry keys are those of the Tauri app's own installer, so
; this one replaces that app, and a login entry made by either app still works.

Unicode true
ManifestDPIAware true
ManifestSupportedOS all
RequestExecutionLevel user
SetCompressor lzma

!include LogicLib.nsh
!include MUI2.nsh
!include WinVer.nsh

!define NAME "Resty Desktop"
!define PUBLISHER "Nic Raboy"
!define HOMEPAGE "https://www.github.com/nraboy/resty-desktop"
!define EXE "resty-desktop.exe"
!define PRODUCT_KEY "Software\${PUBLISHER}\${NAME}"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "${PRODUCT_KEY}" ""
; Numbers only: no pre-release part.
VIProductVersion "${NUMBERS}.0"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey FileDescription "${NAME} Setup"
VIAddVersionKey CompanyName "${PUBLISHER}"
VIAddVersionKey LegalCopyright "${PUBLISHER}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Stops while the app runs: Windows doesn't let a running executable be written.
!macro StopIfRunning
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONEXCLAMATION "${NAME} is running. Quit it (also from the system tray), then try again." /SD IDOK
      SetErrorLevel 1
      Quit
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

; Pushes "yes" if the native app can run here, installing the runtime it needs, else "no". The app
; itself answers, with the check it makes as it starts: if it stops working one day, running this
; installer again installs the Tauri app.
Function CanRunNative
  ; WinUI doesn't run in an unpackaged app before 24H2, so the runtime isn't worth installing there.
  ${IfNot} ${AtLeastBuild} 26100
    Push "no"
    Return
  ${EndIf}
  DetailPrint "Installing the Windows App Runtime..."
  File "/oname=$PLUGINSDIR\runtime.exe" "${APP_RUNTIME}"
  ; Does nothing when this version or a newer one is there. Its result doesn't matter, the app's does.
  ExecWait '"$PLUGINSDIR\runtime.exe" --quiet' $0
  DetailPrint "Windows App Runtime installer: $0"
  File "/oname=$PLUGINSDIR\native.exe" "${NATIVE}"
  ClearErrors
  ExecWait '"$PLUGINSDIR\native.exe" --check-winui' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
    Push "no"
  ${Else}
    Push "yes"
  ${EndIf}
FunctionEnd

; Installs WebView2, which the Tauri app needs, where it's missing. Windows 11 has it, and nearly
; every Windows 10. The bootstrapper downloads it.
Function EnsureWebView2
  !define WEBVIEW2_KEY "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
  ReadRegStr $0 HKLM "${WEBVIEW2_KEY}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "${WEBVIEW2_KEY}" "pv"
  ${EndIf}
  ${If} $0 != ""
  ${AndIf} $0 != "0.0.0.0"
    Return
  ${EndIf}
  DetailPrint "Installing WebView2..."
  File "/oname=$PLUGINSDIR\webview2.exe" "${WEBVIEW2}"
  ClearErrors
  ExecWait '"$PLUGINSDIR\webview2.exe" /silent /install' $0
  ${If} ${Errors}
    StrCpy $0 "it didn't start"
  ${EndIf}
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "WebView2, which ${NAME} needs, couldn't be installed ($0). Check the internet connection and try again. Nothing was changed." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
FunctionEnd

Section
  !insertmacro StopIfRunning
  InitPluginsDir
  Call CanRunNative
  Pop $1
  ${If} $1 == "no"
    Call EnsureWebView2
  ${EndIf}

  SetOutPath "$INSTDIR"
  ${If} $1 == "yes"
    DetailPrint "Installing the version with native controls."
    File "/oname=${EXE}" "${NATIVE}"
  ${Else}
    DetailPrint "Installing the version for this Windows (WebView2)."
    File "/oname=${EXE}" "${TAURI}"
  ${EndIf}
  ; The native app's executable has no icon of its own.
  File "/oname=resty-desktop.ico" "${ICON}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\resty-desktop.ico"
  ; One the Tauri installer may have made: its icon was the executable's.
  ${If} ${FileExists} "$DESKTOP\${NAME}.lnk"
    CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\resty-desktop.ico"
  ${EndIf}

  WriteRegStr HKCU "${PRODUCT_KEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\resty-desktop.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${HOMEPAGE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

; Leaves the user's data (repositories, plans, history) and the runtimes, which other apps may use.
Section "Uninstall"
  !insertmacro StopIfRunning
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\resty-desktop.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  ; The login entry.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "resty-desktop"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${PRODUCT_KEY}"
SectionEnd
