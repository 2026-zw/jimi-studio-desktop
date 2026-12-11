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

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "此安装包需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  ${If} $INSTDIR == "E:\${APP_NAME}"
    IfFileExists "E:\*.*" +2
    StrCpy $INSTDIR "D:\${APP_NAME}"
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

Section "${APP_NAME}"
  Call .onVerifyInstDir
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${APP_EXE}" a
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONEXCLAMATION "请先关闭安装目录中的芯工坊 Studio，再重新运行安装程序。" /SD IDOK
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
  SetOutPath "$INSTDIR"
  File "${BUILD_DIR}/${APP_EXE}"
  File "${BUILD_DIR}/jimi-serial-logs.exe"
  File "${BUILD_DIR}/jimi-studio-agent.exe"
  File "${BUILD_DIR}/WebView2Loader.dll"
  File "../README.md"
  File "../LICENSE"
  SetOutPath "$INSTDIR\studio-ui"
  File "${BUILD_DIR}/studio-ui/index.html"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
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
