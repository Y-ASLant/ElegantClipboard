Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2

; 当前用户安装，对应 main 分支 Tauri 的 installMode=currentUser。
; 首次安装默认放到 %LOCALAPPDATA%\Programs\ElegantClipboard，可选择其他目录；升级沿用已安装位置。
; %LOCALAPPDATA%\ElegantClipboard 是 GPUI 数据目录，不能作为安装目录。

!ifndef VERSION
  !error "必须传入 /DVERSION"
!endif
!ifndef VERSION_QUAD
  !error "必须传入 /DVERSION_QUAD"
!endif
!ifndef OUTFILE
  !error "必须传入 /DOUTFILE"
!endif
!ifndef SOURCE_EXE
  !error "必须传入 /DSOURCE_EXE"
!endif
!ifndef SOURCE_LICENSE
  !error "必须传入 /DSOURCE_LICENSE"
!endif
!ifndef SOURCE_README
  !error "必须传入 /DSOURCE_README"
!endif
!ifndef ICON
  !error "必须传入 /DICON"
!endif

SetCompressor /SOLID lzma

!include MUI2.nsh
!include LogicLib.nsh
!include WinCore.nsh
!include x64.nsh
!include FileFunc.nsh
!include StrFunc.nsh

${Using:StrFunc} StrCase
${Using:StrFunc} UnStrCase
${Using:StrFunc} UnStrStr

!define PRODUCTNAME "ElegantClipboard"
!define MANUFACTURER "ASLant"
!define EXE "ElegantClipboard.exe"
!define HOMEPAGE "https://github.com/Y-ASLant/ElegantClipboard"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${PRODUCTNAME}"
BrandingText "${PRODUCTNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
InstallDirRegKey HKCU "${UNINSTKEY}" "InstallLocation"
RequestExecutionLevel user

VIProductVersion "${VERSION_QUAD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME}"
VIAddVersionKey "LegalCopyright" "Copyright ${MANUFACTURER}"
VIAddVersionKey "FileVersion" "${VERSION_QUAD}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "$(finishRun)"
!define MUI_FINISHPAGE_RUN_FUNCTION RunApplication
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(createDesktop)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${SOURCE_LICENSE}"
!define MUI_PAGE_CUSTOMFUNCTION_PRE DirectoryPagePre
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirectoryPageLeave
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

LangString x64Only ${LANG_SIMPCHINESE} "ElegantClipboard 仅提供 64 位 Windows 安装包。"
LangString x64Only ${LANG_ENGLISH} "ElegantClipboard provides a 64-bit Windows installer only."
LangString dataDirCollision ${LANG_SIMPCHINESE} "安装目录与剪贴板数据目录相同。请先卸载指向该数据目录的旧安装，再重新安装。"
LangString dataDirCollision ${LANG_ENGLISH} "The installation folder is the clipboard data folder. Remove the old installation that points there, then install again."
LangString appRunning ${LANG_SIMPCHINESE} "ElegantClipboard 正在运行。继续将关闭此安装目录中的程序。"
LangString appRunning ${LANG_ENGLISH} "ElegantClipboard is running. Continuing will close the copy in this installation folder."
LangString closeFailed ${LANG_SIMPCHINESE} "无法替换或删除 ElegantClipboard.exe。请先从托盘退出程序（包括以管理员身份运行的实例），确认安装目录可写后重试。"
LangString closeFailed ${LANG_ENGLISH} "Cannot replace or remove ElegantClipboard.exe. Quit ElegantClipboard from the tray, including any instance running as administrator, then check folder permissions and retry."
LangString finishRun ${LANG_SIMPCHINESE} "运行 ElegantClipboard"
LangString finishRun ${LANG_ENGLISH} "Run ElegantClipboard"
LangString createDesktop ${LANG_SIMPCHINESE} "创建桌面快捷方式"
LangString createDesktop ${LANG_ENGLISH} "Create a desktop shortcut"

!macro SelectInstallerLanguage
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $1 $0 & 0x3FF
  ${If} $1 = 4
    StrCpy $LANGUAGE ${LANG_SIMPCHINESE}
  ${Else}
    StrCpy $LANGUAGE ${LANG_ENGLISH}
  ${EndIf}
!macroend

!macro RejectDataDirectory
  ${StrCase} $1 "$INSTDIR" "L"
  ${StrCase} $2 "$LOCALAPPDATA\ElegantClipboard" "L"
  ${If} $1 == $2
    MessageBox MB_ICONSTOP "$(dataDirCollision)"
    Abort
  ${EndIf}
!macroend

!define /ifndef PROCESS_QUERY_LIMITED_INFORMATION 0x1000
!define /ifndef TH32CS_SNAPPROCESS 0x2
!define /ifndef WAIT_TIMEOUT 258
!define /ifndef OPEN_EXISTING 3
!define /ifndef CSTR_EQUAL 2

!macro CloseRunningCopy Prefix
  ; Match the absolute path in $9 and return an open handle in $0. Keep it
  ; so a recycled PID can never redirect the operation to a different process.
  Function ${Prefix}FindRunningCopy
    StrCpy $0 0
    System::Call 'kernel32::CreateToolhelp32Snapshot(i ${TH32CS_SNAPPROCESS}, i 0) p.r1'
    ${If} $1 P= ${INVALID_HANDLE_VALUE}
      Return
    ${EndIf}
    ; PROCESSENTRY32W uses the installer's layout, not the target process's.
    System::Call '*(&l4, i, i, p, i, i, i, i, i, &w260) p.r2'
    ${If} $2 P= 0
      System::Call 'kernel32::CloseHandle(p r1)'
      Return
    ${EndIf}
    System::Call 'kernel32::GetCurrentProcessId() i.r7'
    System::Call 'kernel32::Process32FirstW(p r1, p r2) i.r3'
    ${While} $3 <> 0
      System::Call '*$2(i, i, i .r4, p, i, i, i, i, i, &w260 .r5)'
      ${If} $5 == "${EXE}"
      ${AndIf} $4 <> $7
        System::Call 'kernel32::OpenProcess(i ${PROCESS_QUERY_LIMITED_INFORMATION}|${PROCESS_TERMINATE}|${SYNCHRONIZE}, i 0, i r4) p.r0'
        ${If} $0 P<> 0
          System::Call 'kernel32::QueryFullProcessImageNameW(p r0, i 0, w .r5, *i ${NSIS_MAX_STRLEN}) i.r3'
          ${If} $3 <> 0
            System::Call 'kernel32::CompareStringOrdinal(w r5, i -1, w r9, i -1, i 1) i.r3'
            ${If} $3 = ${CSTR_EQUAL}
              ${Break}
            ${EndIf}
          ${EndIf}
          System::Call 'kernel32::CloseHandle(p r0)'
          StrCpy $0 0
        ${EndIf}
      ${EndIf}
      System::Call 'kernel32::Process32NextW(p r1, p r2) i.r3'
    ${EndWhile}
    System::Free $2
    System::Call 'kernel32::CloseHandle(p r1)'
  FunctionEnd

  Function ${Prefix}CloseRunningCopy
    StrCpy $8 0
    retry:
      ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
        Return
      ${EndIf}
      GetFullPathName $9 "$INSTDIR\${EXE}"
      Call ${Prefix}FindRunningCopy
      ${If} $0 P<> 0
        ; In-app updates launch the installer just before quitting normally.
        System::Call 'kernel32::WaitForSingleObject(p r0, i 1000) i.r1'
        ${If} $1 = ${WAIT_TIMEOUT}
          ${If} $8 = 0
            MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(appRunning)" /SD IDOK IDOK confirmed
            System::Call 'kernel32::CloseHandle(p r0)'
            Abort
          confirmed:
            StrCpy $8 1
          ${EndIf}
          System::Call 'kernel32::TerminateProcess(p r0, i 0)'
          System::Call 'kernel32::WaitForSingleObject(p r0, i 5000) i.r1'
        ${EndIf}
        System::Call 'kernel32::CloseHandle(p r0)'
        ${If} $1 = ${WAIT_OBJECT_0}
          Goto retry
        ${EndIf}
      ${Else}
        ; A denied process handle is not proof the file is free. OPEN_EXISTING
        ; checks write access without truncating the installed executable.
        System::Call 'kernel32::CreateFileW(w r9, i ${GENERIC_WRITE}, i 0, p 0, i ${OPEN_EXISTING}, i 0, p 0) p.r0'
        ${If} $0 P<> ${INVALID_HANDLE_VALUE}
          System::Call 'kernel32::CloseHandle(p r0)'
          Return
        ${EndIf}
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONSTOP "$(closeFailed)" /SD IDCANCEL IDRETRY retry
      Abort
  FunctionEnd
!macroend

!insertmacro CloseRunningCopy ""
!insertmacro CloseRunningCopy "un."

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${EXE}"
FunctionEnd

Function RunApplication
  SetOutPath "$INSTDIR"
  ExecShell "open" "$INSTDIR\${EXE}" "" SW_SHOWNORMAL
FunctionEnd

Function .onInit
  SetShellVarContext current
  SetRegView 64
  !insertmacro SelectInstallerLanguage
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(x64Only)"
    Abort
  ${EndIf}
  !insertmacro RejectDataDirectory
FunctionEnd

Function DirectoryPagePre
  ReadRegStr $0 HKCU "${UNINSTKEY}" "InstallLocation"
  StrCmp $0 "" checkUninstaller
  Abort
checkUninstaller:
  IfFileExists "$INSTDIR\uninstall.exe" 0 showDirectoryPage
  Abort
showDirectoryPage:
FunctionEnd

Function DirectoryPageLeave
  !insertmacro RejectDataDirectory
FunctionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  !insertmacro SelectInstallerLanguage
FunctionEnd

Section
  !insertmacro RejectDataDirectory
  Call CloseRunningCopy
  SetOutPath "$INSTDIR"
  File /oname=${EXE} "${SOURCE_EXE}"
  File /oname=LICENSE "${SOURCE_LICENSE}"
  File /oname=README.txt "${SOURCE_README}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "${HOMEPAGE}"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"

  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${EXE}"
  ${If} ${Silent}
    Call CreateDesktopShortcut
  ${EndIf}
SectionEnd

Function un.RemoveAutostart
  StrCpy $0 0
  loop:
    EnumRegValue $1 HKCU "${RUNKEY}" $0
    StrCmp $1 "" done
    ReadRegStr $2 HKCU "${RUNKEY}" $1
    ${UnStrCase} $4 $2 "L"
    ${UnStrCase} $5 "$INSTDIR\${EXE}" "L"
    ${UnStrStr} $3 $4 $5
    StrCmp $3 "" next
      DeleteRegValue HKCU "${RUNKEY}" $1
      StrCpy $0 0
      Goto loop
    next:
      IntOp $0 $0 + 1
      Goto loop
  done:
FunctionEnd

Section "Uninstall"
  Call un.CloseRunningCopy
  Call un.RemoveAutostart
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCTNAME}\${PRODUCTNAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCTNAME}"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTKEY}"
SectionEnd
