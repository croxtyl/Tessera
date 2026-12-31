; Makes the installer for Windows. `packaging/release.sh` runs this with NSIS 3, on Linux as well:
;   makensis -DVERSION=1.25.32 -DNUMBERS=1.25.32.0 -DFILES=<folder> -DOUT=<setup.exe> packaging/windows.nsi
; It installs for one user, so it never asks for an administrator. `/S` does it without questions, `/D=<folder>` chooses where.
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!include LogicLib.nsh
!include FileFunc.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tessera"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Name "Tessera"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Tessera"
InstallDirRegKey HKCU "Software\Tessera" "Folder"
BrandingText "Tessera ${VERSION}"
VIProductVersion "${NUMBERS}"
VIAddVersionKey ProductName "Tessera"
VIAddVersionKey FileDescription "Tessera Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "AGPL-3.0-or-later"

!define MUI_ICON tessera.ico
!define MUI_UNICON tessera.ico
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\tessera.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The first one is for all other languages.
!insertmacro MUI_LANGUAGE English
!insertmacro MUI_LANGUAGE German
!insertmacro MUI_LANGUAGE Spanish
!insertmacro MUI_LANGUAGE French
!insertmacro MUI_LANGUAGE Polish

LangString Desktop ${LANG_ENGLISH} "Shortcut on the desktop"
LangString Desktop ${LANG_GERMAN} "Verknüpfung auf dem Desktop"
LangString Desktop ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString Desktop ${LANG_FRENCH} "Raccourci sur le bureau"
LangString Desktop ${LANG_POLISH} "Skrót na pulpicie"
LangString Running ${LANG_ENGLISH} "Tessera is still running. Quit it first, also from its icon next to the clock."
LangString Running ${LANG_GERMAN} "Tessera läuft noch. Beende es zuerst, auch über das Symbol neben der Uhr."
LangString Running ${LANG_SPANISH} "Tessera sigue abierto. Ciérralo primero, también desde su icono junto al reloj."
LangString Running ${LANG_FRENCH} "Tessera est encore ouvert. Quittez-le d’abord, aussi depuis son icône près de l’horloge."
LangString Running ${LANG_POLISH} "Tessera nadal działa. Najpierw ją zamknij, także z ikony obok zegara."
LangString System ${LANG_ENGLISH} "Tessera needs a 64-bit Windows 10 or newer."
LangString System ${LANG_GERMAN} "Tessera braucht ein 64-Bit-Windows 10 oder neuer."
LangString System ${LANG_SPANISH} "Tessera necesita Windows 10 de 64 bits o posterior."
LangString System ${LANG_FRENCH} "Tessera nécessite Windows 10 64 bits ou plus récent."
LangString System ${LANG_POLISH} "Tessera wymaga 64-bitowego systemu Windows 10 lub nowszego."
LangString Kept ${LANG_ENGLISH} "Your messages and keys stay on this computer, in $APPDATA\tessera."
LangString Kept ${LANG_GERMAN} "Deine Nachrichten und Schlüssel bleiben auf diesem Computer, in $APPDATA\tessera."
LangString Kept ${LANG_SPANISH} "Tus mensajes y claves se quedan en este equipo, en $APPDATA\tessera."
LangString Kept ${LANG_FRENCH} "Vos messages et vos clés restent sur cet ordinateur, dans $APPDATA\tessera."
LangString Kept ${LANG_POLISH} "Twoje wiadomości i klucze zostają na tym komputerze, w $APPDATA\tessera."

; Windows doesn't let anyone write to a program that runs.
!macro CLOSED
    ${DoWhile} ${FileExists} "$INSTDIR\tessera.exe"
        ClearErrors
        FileOpen $0 "$INSTDIR\tessera.exe" a
        ${IfNot} ${Errors}
            FileClose $0
            ${ExitDo}
        ${EndIf}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(Running)" /SD IDCANCEL IDRETRY +3
        SetErrorLevel 3
        Quit
    ${Loop}
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
    ${OrIfNot} ${AtLeastWin10}
        MessageBox MB_OK|MB_ICONSTOP "$(System)" /SD IDOK
        SetErrorLevel 2
        Quit
    ${EndIf}
FunctionEnd

Section "Tessera"
    SectionIn RO
    !insertmacro CLOSED
    SetOutPath "$INSTDIR"
    File "${FILES}/tessera.exe"
    File "${FILES}/tessera-widget.exe"
    File "${FILES}/README.md"
    File "${FILES}/LICENSE"
    File "${FILES}/NOTICE"
    File "${FILES}/THIRD-PARTY-LICENSES.txt"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    CreateShortcut "$SMPROGRAMS\Tessera.lnk" "$INSTDIR\tessera.exe"
    WriteRegStr HKCU "Software\Tessera" "Folder" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Tessera"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\tessera.exe"
    WriteRegStr HKCU "${UNINSTALL}" "Publisher" "Tessera"
    WriteRegStr HKCU "${UNINSTALL}" "URLInfoAbout" "https://github.com/croxtyl/tessera"
    WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IntFmt $0 "0x%08X" $0
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" "$0"
SectionEnd

Section /o "$(Desktop)"
    CreateShortcut "$DESKTOP\Tessera.lnk" "$INSTDIR\tessera.exe"
SectionEnd

Section "Uninstall"
    !insertmacro CLOSED
    ; Only what was installed, as someone may have chosen a folder that has other things in it.
    Delete "$INSTDIR\tessera.exe"
    Delete "$INSTDIR\tessera-widget.exe"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\NOTICE"
    Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\Tessera.lnk"
    Delete "$DESKTOP\Tessera.lnk"
    ; What the app's own settings made, unless it belongs to another copy, such as a portable one.
    ReadRegStr $0 HKCU "${RUN}" "Tessera"
    ${If} $0 == '"$INSTDIR\tessera.exe" --hidden'
        DeleteRegValue HKCU "${RUN}" "Tessera"
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\matrix\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\tessera.exe" "%1"'
        DeleteRegKey HKCU "Software\Classes\matrix"
    ${EndIf}
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\chat.tessera.App"
    DeleteRegKey HKCU "Software\Tessera"
    DeleteRegKey HKCU "${UNINSTALL}"
    DetailPrint "$(Kept)"
    MessageBox MB_OK|MB_ICONINFORMATION "$(Kept)" /SD IDOK
SectionEnd
