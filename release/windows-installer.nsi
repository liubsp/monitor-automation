; The Windows installer: copies the programs into a folder of the user's own,
; which needs no administrator rights, with a Start menu entry and an entry
; among the installed apps. Installing over an earlier version updates it.
;
; release/windows-package.sh passes VERSION, FILES (the folder with the files to
; install) and OUT (the installer to write).

Unicode true
!include LogicLib.nsh
!include MUI2.nsh

; NSIS builds its decompressor into the installer. Zlib's licence is among those
; the project accepts; LZMA's isn't.
SetCompressor /SOLID zlib

!define APP "Monitor Automation"
!define TRAY "monitor-automation-tray.exe"
!define CLI "monitor-automation.exe"
!define NOTICES "THIRD-PARTY-NOTICES.txt"
!define UNINSTALLER "uninstall.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\monitor-automation"
; What the programs need of it. Sysnative is how a 32-bit program, as the
; installer is, sees the folder of the 64-bit system files.
!define RUNTIME "$WINDIR\Sysnative\vcruntime140.dll"
; Microsoft's own download, since its terms aren't among those the project may ship.
!define RUNTIME_URL "https://aka.ms/vc14/vc_redist.x64.exe"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APP}"
OutFile "${OUT}"
RequestExecutionLevel user
ManifestDPIAware true
; A file that can't be written ends the install rather than being left out.
AllowSkipFiles off
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "assets\windows\tray-light-taskbar.ico"
!define MUI_UNICON "assets\windows\tray-light-taskbar.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${TRAY}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP}"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE RefuseFolderOfOthers
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_SHOW OfferStart
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows doesn't let a running program be replaced or deleted. A silent install
; can't ask, so it ends with exit code 2.
!macro WAIT_UNTIL_CLOSED PROGRAM MESSAGE
    ${Do}
        ${IfNot} ${FileExists} "$INSTDIR\${PROGRAM}"
            ${Break}
        ${EndIf}
        ClearErrors
        FileOpen $0 "$INSTDIR\${PROGRAM}" a
        ${IfNot} ${Errors}
            FileClose $0
            ${Break}
        ${EndIf}
        ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${MESSAGE}" /SD IDCANCEL IDCANCEL`
            Abort "${PROGRAM} is in use."
        ${EndIf}
    ${Loop}
!macroend

; Both are checked before either changes, so that they stay of one version.
!macro WAIT_UNTIL_ALL_CLOSED
    !insertmacro WAIT_UNTIL_CLOSED "${TRAY}" "${APP} is still running. Click its icon in the taskbar's notification area, choose Exit, and then Retry. If it isn't running, you can't change the files in this folder; choose Cancel."
    !insertmacro WAIT_UNTIL_CLOSED "${CLI}" "The command-line tool ${CLI} is still running. Wait until it ends, and then choose Retry. If it isn't running, you can't change the files in this folder; choose Cancel."
!macroend

; Refuses a folder where an install would replace a file that isn't the app's, and
; an uninstall delete it. The programs' names are the app's own. The other files
; are the app's where the tray app and the notices are together, as after an
; install or in an extracted archive.
!macro REFUSE_FILE_OF_OTHERS FILE
    ${If} ${FileExists} "$INSTDIR\${FILE}"
        MessageBox MB_OK|MB_ICONEXCLAMATION "This folder already holds another ${FILE}. Choose another folder for ${APP}." /SD IDOK
        Abort "The folder holds another ${FILE}."
    ${EndIf}
!macroend

Function RefuseFolderOfOthers
    ${If} ${FileExists} "$INSTDIR\${TRAY}"
    ${AndIf} ${FileExists} "$INSTDIR\${NOTICES}"
        Return
    ${EndIf}
    !insertmacro REFUSE_FILE_OF_OTHERS "LICENSE"
    !insertmacro REFUSE_FILE_OF_OTHERS "${NOTICES}"
    !insertmacro REFUSE_FILE_OF_OTHERS "${UNINSTALLER}"
FunctionEnd

; Without the runtime, starting the app would only show an error.
Function OfferStart
    ${IfNot} ${FileExists} "${RUNTIME}"
        SendMessage $mui.FinishPage.Run ${BM_SETCHECK} ${BST_UNCHECKED} 0
    ${EndIf}
FunctionEnd

Section
    Call RefuseFolderOfOthers
    !insertmacro WAIT_UNTIL_ALL_CLOSED
    SetOutPath "$INSTDIR"
    ; These two first, and in an uninstall last, so that one that broke off
    ; still leaves a folder that is known for the app's.
    File "${FILES}\${TRAY}"
    File "${FILES}\${NOTICES}"
    File "${FILES}\${CLI}"
    File "${FILES}\LICENSE"
    WriteUninstaller "$INSTDIR\${UNINSTALLER}"
    CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${TRAY}"

    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${TRAY}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://github.com/liubsp/monitor-automation"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

    ${IfNot} ${FileExists} "${RUNTIME}"
    ${AndIf} ${Cmd} `MessageBox MB_YESNO|MB_ICONINFORMATION "${APP} needs Microsoft's Visual C++ runtime, which this PC doesn't have. Download it from Microsoft now? Install it before you start the app." /SD IDNO IDYES`
        ExecShell "open" "${RUNTIME_URL}"
    ${EndIf}
SectionEnd

; Leaves the settings, and any file in the folder that isn't the app's.
Section "Uninstall"
    !insertmacro WAIT_UNTIL_ALL_CLOSED
    Delete "$INSTDIR\${CLI}"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\${UNINSTALLER}"
    Delete "$INSTDIR\${NOTICES}"
    Delete "$INSTDIR\${TRAY}"
    RMDir "$INSTDIR"

    ; They belong to the copy installed last, which may be in another folder.
    ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
    ${If} $0 == "$INSTDIR"
        Delete "$SMPROGRAMS\${APP}.lnk"
        DeleteRegKey HKCU "${UNINSTALL_KEY}"
    ${EndIf}

    ; What "Start with Windows" writes, unless it starts a copy elsewhere.
    ReadRegStr $0 HKCU "${RUN_KEY}" "${APP}"
    ${If} $0 == '"$INSTDIR\${TRAY}"'
        DeleteRegValue HKCU "${RUN_KEY}" "${APP}"
    ${EndIf}
SectionEnd
