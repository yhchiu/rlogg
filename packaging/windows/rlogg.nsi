; Setup program for the current user, which needs no administrator.
; Made by scripts/package-windows.sh, which defines VERSION, PROGRAM and OUTPUT.
Unicode true
; Server Core can run without support for 32-bit programs.
Target amd64-unicode
!include "MUI2.nsh"
!include "WinVer.nsh"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\rlogg"
; Lists rlogg under "Open with", but does not make it the default program.
!define OPEN_WITH "Software\Classes\Applications\rlogg.exe"

Name "rlogg"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\rlogg"
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
BrandingText "rlogg ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "rlogg"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "rlogg Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "rlogg contributors"

!define MUI_ICON "../../assets/rlogg.ico"
!define MUI_UNICON "../../assets/rlogg.ico"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\rlogg.exe"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Deletes the program, which fails while it is running.
!macro DeleteProgram
    ${Do}
        ClearErrors
        Delete "$INSTDIR\rlogg.exe"
        ${IfNot} ${Errors}
            ${Break}
        ${EndIf}
        ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "rlogg is running. Close it and try again." /SD IDCANCEL IDCANCEL`
            Abort "rlogg is running."
        ${EndIf}
    ${Loop}
!macroend

Function .onInit
    ${IfNot} ${AtLeastWin8}
        MessageBox MB_OK|MB_ICONSTOP "rlogg needs Windows 8, Windows Server 2012 or later." /SD IDOK
        Abort
    ${EndIf}
FunctionEnd

Section "rlogg"
    SectionIn RO
    !insertmacro DeleteProgram
    SetOutPath "$INSTDIR"
    File "/oname=rlogg.exe" "${PROGRAM}"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "$SMPROGRAMS\rlogg.lnk" "$INSTDIR\rlogg.exe"

    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "rlogg"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\rlogg.exe"
    WriteRegStr HKCU "${UNINSTALL}" "Publisher" "rlogg contributors"
    WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "https://github.com/yhchiu/rlogg"
    WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
    SectionGetSize 0 $0
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0

    WriteRegStr HKCU "${OPEN_WITH}" "FriendlyAppName" "rlogg"
    WriteRegStr HKCU "${OPEN_WITH}\shell\open\command" "" '"$INSTDIR\rlogg.exe" "%1"'
    WriteRegStr HKCU "${OPEN_WITH}\SupportedTypes" ".log" ""
    WriteRegStr HKCU "${OPEN_WITH}\SupportedTypes" ".txt" ""
SectionEnd

Section /o "Desktop shortcut"
    CreateShortcut "$DESKTOP\rlogg.lnk" "$INSTDIR\rlogg.exe"
    WriteRegDWORD HKCU "${UNINSTALL}" "DesktopShortcut" 1
SectionEnd

; The settings of the user in %APPDATA%\rlogg stay.
Section "Uninstall"
    !insertmacro DeleteProgram
    ReadRegDWORD $0 HKCU "${UNINSTALL}" "DesktopShortcut"
    ${If} $0 = 1
        Delete "$DESKTOP\rlogg.lnk"
    ${EndIf}
    Delete "$SMPROGRAMS\rlogg.lnk"
    DeleteRegKey HKCU "${OPEN_WITH}"
    DeleteRegKey HKCU "${UNINSTALL}"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
SectionEnd
