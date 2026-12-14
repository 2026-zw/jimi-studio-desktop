Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!define APP_NAME "芯工坊 Studio"
!define APP_EXE "芯工坊.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\JimiStudioDesktop"
!ifndef BUILD_DIR
  !define BUILD_DIR "../target/desktop/release"
!endif
!ifndef OUTPUT_DIR
  !define OUTPUT_DIR "../dist"
!endif

Name "${APP_NAME}"
OutFile "${OUTPUT_DIR}/JimiStudio-v${VERSION}-Windows-Setup.exe"
InstallDir "E:\${APP_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetOverwrite on
AllowSkipFiles off
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=2052 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=2052 "FileDescription" "${APP_NAME} 安装程序"
VIAddVersionKey /LANG=2052 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=2052 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=2052 "LegalCopyright" "Copyright (c) 2026 Jimi Studio contributors"

!define MUI_ICON "../assets/jimi-studio.ico"
!define MUI_UNICON "../assets/jimi-studio.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!define MUI_DIRECTORYPAGE_TEXT_TOP "请选择非 C 盘的安装目录。升级时使用原安装目录，可继续使用原有设置和日志。"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "启动芯工坊 Studio"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Var UpdatePid

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "此安装包需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  ${GetParameters} $0
  ${GetOptions} $0 "/JIMI_UPDATE_PID=" $UpdatePid
  ${If} $UpdatePid != ""
    ${IfNot} ${FileExists} "$INSTDIR\${APP_EXE}"
      MessageBox MB_OK|MB_ICONSTOP "未找到需要更新的芯工坊 Studio。"
      Abort
    ${EndIf}
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p.r0'
    ${If} $0 != 0
      System::Call 'kernel32::WaitForSingleObject(p r0, i 30000) i.r1'
      System::Call 'kernel32::CloseHandle(p r0)'
      ${If} $1 != 0
        MessageBox MB_OK|MB_ICONSTOP "芯工坊未能退出，更新已停止。请关闭软件后重试。"
        Abort
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ${If} $INSTDIR == "E:\${APP_NAME}"
    IfFileExists "E:\*.*" +2
    StrCpy $INSTDIR "D:\${APP_NAME}"
  ${EndIf}
FunctionEnd

Function .onInstSuccess
  ${If} $UpdatePid != ""
    ClearErrors
    Exec '"$INSTDIR\${APP_EXE}"'
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONEXCLAMATION "更新已安装。请从原安装目录启动芯工坊 Studio。"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function .onInstFailed
  ${If} $UpdatePid != ""
    MessageBox MB_OK|MB_ICONSTOP "芯工坊更新未完成。请检查安装目录权限和剩余空间后重试。"
  ${EndIf}
FunctionEnd

Function .onVerifyInstDir
  ${GetRoot} "$INSTDIR" $0
  StrCpy $1 $0 "" 1
  ${If} $1 == ":"
  ${AndIf} $0 != "C:"
  ${AndIf} $INSTDIR != $0
  ${AndIf} $INSTDIR != "$0\"
    IfFileExists "$0\*.*" valid
  ${EndIf}
  Abort
  valid:
FunctionEnd

!macro RequireWritable path
  ${If} ${FileExists} "$INSTDIR\${path}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${path}" a
    ${If} ${Errors}
      ${If} $UpdatePid != ""
        MessageBox MB_OK|MB_ICONEXCLAMATION "无法更新 ${path}。请先关闭占用文件的程序，再启动原版芯工坊重试。"
      ${Else}
        MessageBox MB_OK|MB_ICONEXCLAMATION "无法写入 ${path}。请先关闭芯工坊及其工具，再重新运行安装程序。" /SD IDOK
      ${EndIf}
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section "${APP_NAME}"
  Call .onVerifyInstDir
  !insertmacro RequireWritable "${APP_EXE}"
  !insertmacro RequireWritable "jimi-serial-logs.exe"
  !insertmacro RequireWritable "jimi-studio-agent.exe"
  !insertmacro RequireWritable "WebView2Loader.dll"
  !insertmacro RequireWritable "studio-ui\index.html"
  !insertmacro RequireWritable "README.md"
  !insertmacro RequireWritable "LICENSE"
  SetOutPath "$INSTDIR"
  File "${BUILD_DIR}/jimi-serial-logs.exe"
  File "${BUILD_DIR}/jimi-studio-agent.exe"
  File "${BUILD_DIR}/WebView2Loader.dll"
  File "../README.md"
  File "../LICENSE"
  SetOutPath "$INSTDIR\studio-ui"
  File "${BUILD_DIR}/studio-ui/index.html"
  SetOutPath "$INSTDIR"
  File "${BUILD_DIR}/${APP_EXE}"
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $UpdatePid != ""
  ${AndIf} $0 != $INSTDIR
    Goto section_done
  ${EndIf}
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  section_done:
SectionEnd

Section "Uninstall"
  ClearErrors
  Delete "$INSTDIR\${APP_EXE}"
  ${If} ${Errors}
  ${AndIf} ${FileExists} "$INSTDIR\${APP_EXE}"
    MessageBox MB_OK|MB_ICONEXCLAMATION "请先关闭芯工坊 Studio，再卸载。" /SD IDOK
    Abort
  ${EndIf}
  Delete "$INSTDIR\jimi-serial-logs.exe"
  Delete "$INSTDIR\jimi-studio-agent.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\studio-ui\index.html"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR\studio-ui"
  RMDir "$INSTDIR"
SectionEnd
