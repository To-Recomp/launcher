; Windows installer of the launcher (NSIS 3).
;
;   makensis -DVERSION=0.4.0 -DVERSION_QUAD=0.4.0.0 -DEXE=<to-recomp-launcher.exe> \
;            -DICON=assets\app-icons\icon.ico -DOUTFILE=<setup.exe> packaging\windows\installer.nsi
;
; It replaces, in place, an installation made by the Tauri releases (v0.3.0 and earlier): same
; install folder, uninstaller, Add/Remove Programs entry, shortcuts and Autostart entry, so
; updating from one to the other leaves one installation. Those names are the ones Tauri's NSIS
; template gives a "currentUser" installation of the product "To Recomp Launcher" with the
; identifier org.torecomp.launcher: do not change them.
;
; The launcher updates itself by running this installer with `/P /R /UPDATE`:
;   /P       passive: no page but the progress, nothing to answer
;   /R       start the launcher when done (passive or silent runs only; the last page asks otherwise)
;   /UPDATE  this is an update: keep the shortcuts as they are, the Autostart entry and the data
;   /NS      don't create shortcuts
;   /S       silent; /D=<folder> chooses the folder
; The program finds out it can update itself by the `uninstall.exe` next to it.

Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID lzma

!ifndef VERSION | VERSION_QUAD | EXE | ICON | OUTFILE
  !error "Define VERSION, VERSION_QUAD, EXE, ICON and OUTFILE (see the top of this file)."
!endif

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"

!define PRODUCTNAME "To Recomp Launcher"
!define MANUFACTURER "torecomp"
!define BUNDLEID "org.torecomp.launcher"
!define MAINBINARY "to-recomp-launcher.exe"
!define HOMEPAGE "https://github.com/To-Recomp/launcher"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
!define MANUPRODUCTKEY "${MANUKEY}\${PRODUCTNAME}"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${PRODUCTNAME}"
OutFile "${OUTFILE}"
BrandingText "${PRODUCTNAME} ${VERSION}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\${PRODUCTNAME}"
; The folder of the previous installation (the default value Tauri's installer wrote too);
; `/D=` still wins.
InstallDirRegKey HKCU "${MANUPRODUCTKEY}" ""

VIProductVersion "${VERSION_QUAD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "LegalCopyright" "GPL-3.0-only"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"

Var Passive
Var UpdateMode
Var NoShortcuts
Var DeleteData

; Pages. A passive run shows only the progress.
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION RunLauncher
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create a desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function SkipIfPassive
  ${If} $Passive = 1
    Abort
  ${EndIf}
FunctionEnd

Function un.SkipIfPassive
  ${If} $Passive = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}
FunctionEnd

; The flag of the command line, `1` when it is there.
!macro Flag un name var
  ${${un}GetOptions} $R9 "${name}" $R8
  ${IfNot} ${Errors}
    StrCpy ${var} 1
  ${EndIf}
!macroend
!insertmacro GetParameters
!insertmacro GetOptions
!insertmacro GetSize
!insertmacro un.GetParameters
!insertmacro un.GetOptions

Function .onInit
  StrCpy $Passive 0
  StrCpy $UpdateMode 0
  StrCpy $NoShortcuts 0
  ${GetParameters} $R9
  !insertmacro Flag "" "/P" $Passive
  !insertmacro Flag "" "/UPDATE" $UpdateMode
  !insertmacro Flag "" "/NS" $NoShortcuts
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  SetShellVarContext current
FunctionEnd

Function un.onInit
  StrCpy $Passive 0
  StrCpy $UpdateMode 0
  StrCpy $DeleteData 0
  ${un.GetParameters} $R9
  !insertmacro Flag "un." "/P" $Passive
  !insertmacro Flag "un." "/UPDATE" $UpdateMode
  !insertmacro Flag "un." "/DELETEAPPDATA" $DeleteData
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
  SetShellVarContext current
FunctionEnd

; Whether the program file is in use: Windows refuses to open a running program for writing.
; Pops 1 when it is, 0 when it isn't (or isn't there).
!macro IsLauncherRunning
  StrCpy $R0 0
  ${If} ${FileExists} "$INSTDIR\${MAINBINARY}"
    ClearErrors
    FileOpen $R1 "$INSTDIR\${MAINBINARY}" a
    ${If} ${Errors}
      StrCpy $R0 1
    ${Else}
      FileClose $R1
    ${EndIf}
  ${EndIf}
!macroend

; Waits for the launcher to quit (it does, right after starting an update), then closes it.
; $R2: tries left. Leaves nothing behind.
!macro CloseLauncher un
  Function ${un}CloseLauncher
    StrCpy $R2 40
    ${Do}
      !insertmacro IsLauncherRunning
      ${If} $R0 = 0
        Return
      ${EndIf}
      Sleep 250
      IntOp $R2 $R2 - 1
    ${LoopUntil} $R2 = 0

    ; Still running: an installer the player started by hand.
    ${IfNot} ${Silent}
    ${AndIf} $Passive = 0
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "${PRODUCTNAME} is running. Click OK to close it and continue." IDOK +2
      Abort
    ${EndIf}
    nsExec::Exec 'taskkill /F /IM "${MAINBINARY}"'
    Pop $R0
    StrCpy $R2 20
    ${Do}
      !insertmacro IsLauncherRunning
      ${If} $R0 = 0
        Return
      ${EndIf}
      Sleep 250
      IntOp $R2 $R2 - 1
    ${LoopUntil} $R2 = 0
    ${If} ${Silent}
    ${OrIf} $Passive = 1
      Abort
    ${EndIf}
    Abort "${PRODUCTNAME} could not be closed. Close it and run the installer again."
  FunctionEnd
!macroend
!insertmacro CloseLauncher ""
!insertmacro CloseLauncher "un."

; The taskbar and the jump list group the windows of a program by this id: the window's app id.
!macro SetLnkAppUserModelId shortcut
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      Push "${shortcut}"
      ${IPersistFile::Load} $1 '(s, ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${BUNDLEID}") p.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i${NSIS_PTR_SIZE} $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'
        System::Call 'Oleaut32::SysFreeString(p r3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        Push "${shortcut}"
        ${IPersistFile::Save} $1 '(s,1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

Function CreateStartMenuShortcut
  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARY}"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARY}"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd

Function RunLauncher
  SetOutPath $INSTDIR
  Exec '"$INSTDIR\${MAINBINARY}"'
FunctionEnd

Section Install
  SetOutPath $INSTDIR
  Call CloseLauncher

  File "/oname=${MAINBINARY}" "${EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${MANUPRODUCTKEY}" "" $INSTDIR

  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARY}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${MAINBINARY}"'
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
  WriteRegStr HKCU "${UNINSTKEY}" "URLUpdateInfo" "${HOMEPAGE}"
  WriteRegStr HKCU "${UNINSTKEY}" "HelpLink" "${HOMEPAGE}"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/M=*.* /S=0K /G=0" $R0 $R1 $R2
  IntFmt $R0 "0x%08X" $R0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $R0

  ; An update keeps the shortcuts as the player left them (deleted ones stay deleted).
  ${If} $UpdateMode = 0
  ${AndIf} $NoShortcuts = 0
    Call CreateStartMenuShortcut
    ; The last page offers the desktop one, which a passive or silent run skips.
    ${If} $Passive = 1
    ${OrIf} ${Silent}
      Call CreateDesktopShortcut
    ${EndIf}
  ${EndIf}

  ${If} $Passive = 1
    SetAutoClose true
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ; The last page has a box for that; a passive or silent run has no last page.
  ${If} $Passive = 1
  ${OrIf} ${Silent}
    ${GetParameters} $R9
    ${GetOptions} $R9 "/R" $R8
    ${IfNot} ${Errors}
      Call RunLauncher
    ${EndIf}
  ${EndIf}
FunctionEnd

Section Uninstall
  Call un.CloseLauncher

  Delete "$INSTDIR\${MAINBINARY}"
  Delete "$INSTDIR\uninstall.exe"
  ; Not recursive: the folder may hold what the player put there.
  RMDir "$INSTDIR"

  ${If} $UpdateMode = 0
    Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    ; Starting with the system.
    DeleteRegValue HKCU "${RUNKEY}" "${PRODUCTNAME}"
  ${EndIf}

  DeleteRegKey HKCU "${UNINSTKEY}"

  ${If} $UpdateMode = 0
    ${If} $DeleteData = 0
    ${AndIf} $Passive = 0
    ${AndIfNot} ${Silent}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete the launcher's settings, caches and logs?$\r$\nThe games installed with it are deleted too." IDNO +2
      StrCpy $DeleteData 1
    ${EndIf}
    ${If} $DeleteData = 1
      DeleteRegKey HKCU "${MANUPRODUCTKEY}"
      DeleteRegKey /ifempty HKCU "${MANUKEY}"
      RMDir /r "$APPDATA\${BUNDLEID}"
      RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
    ${EndIf}
  ${EndIf}

  ${If} $Passive = 1
  ${OrIf} $UpdateMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd
