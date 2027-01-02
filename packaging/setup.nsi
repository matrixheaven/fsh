Unicode true
RequestExecutionLevel user
SetCompressor lzma
; NSIS sums temporary extraction sizes. Show the unique tool bytes instead.
SpaceTexts none
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!ifdef FSH_SIGNCERT
!uninstfinalize '"${FSH_SIGNTOOL}" sign /fd SHA256 /sha1 ${FSH_SIGNCERT} "%1"' = 0
!endif
Name "fsh"
VIProductVersion "${FSH_NUMERIC}"
VIAddVersionKey "ProductName" "fsh"
VIAddVersionKey "ProductVersion" "${FSH_VERSION}"
VIAddVersionKey "FileVersion" "${FSH_VERSION}"
VIAddVersionKey "FileDescription" "fsh setup and uninstall"
VIAddVersionKey "LegalCopyright" "See LICENSE and SOURCES.txt for component licenses."
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\fsh"
!ifndef SANDBOX
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\fsh" "InstallLocation"
!endif
Var selected
Var mode
Var params
Var list
Var prevDir
Var total
Var bundle
!include Sections.nsh
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "$(pick)"
!define MUI_PAGE_CUSTOMFUNCTION_PRE CheckMaintenance
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_CUSTOMFUNCTION_PRE RestoreSelection
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowSize
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
LangString pick ${LANG_ENGLISH} "fsh-tools ${FSH_VERSION}   Setup $bundle B   Offline (0 B)$\r$\nSelected tools $total B. Shared files counted once. * = also on PATH."
LangString pick ${LANG_SIMPCHINESE} "fsh-tools ${FSH_VERSION}   安装包 $bundle 字节   离线（下载 0 字节）$\r$\n工具共 $total 字节，共享文件计一次。* 表示 PATH 已有同名命令。"
LangString group_fsh_tools ${LANG_ENGLISH} "Original tools"
LangString group_fsh_tools ${LANG_SIMPCHINESE} "原有工具"
LangString group_fsh_checks ${LANG_ENGLISH} "Encoding and checksums"
LangString group_fsh_checks ${LANG_SIMPCHINESE} "编码与校验"
LangString group_fsh_text ${LANG_ENGLISH} "Text and splitting"
LangString group_fsh_text ${LANG_SIMPCHINESE} "数值、制表与切分"
LangString group_fsh_system ${LANG_ENGLISH} "Windows processes, disk and memory"
LangString group_fsh_system ${LANG_SIMPCHINESE} "Windows 进程、磁盘和内存"
LangString group_less ${LANG_ENGLISH} "Pager (upstream less 710)"
LangString group_less ${LANG_SIMPCHINESE} "分页阅读器（上游 less 710）"
LangString group_fsh_xz ${LANG_ENGLISH} "XZ and legacy LZMA"
LangString group_fsh_xz ${LANG_SIMPCHINESE} "XZ 和旧版 LZMA"
LangString group_fsh_bz ${LANG_ENGLISH} "Bzip2"
LangString group_fsh_bz ${LANG_SIMPCHINESE} "Bzip2 压缩与解压"
LangString group_fsh_zstd ${LANG_ENGLISH} "Zstandard streams"
LangString group_fsh_zstd ${LANG_SIMPCHINESE} "Zstandard 压缩与解压"
LangString group_lz4 ${LANG_ENGLISH} "LZ4 standard frames"
LangString group_lz4 ${LANG_SIMPCHINESE} "LZ4 标准帧"
LangString group_patch ${LANG_ENGLISH} "Apply unified patches"
LangString group_patch ${LANG_SIMPCHINESE} "应用统一差异补丁"
LangString group_rg ${LANG_ENGLISH} "Search text (ripgrep 16.0.0)"
LangString group_rg ${LANG_SIMPCHINESE} "搜索文本（ripgrep 16.0.0）"
LangString group_fd ${LANG_ENGLISH} "Find files (fd 10.5.2)"
LangString group_fd ${LANG_SIMPCHINESE} "查找文件（fd 10.5.2）"
LangString group_rsync ${LANG_ENGLISH} "File sync (rsync, GPL, source link in SOURCES.txt)"
LangString group_rsync ${LANG_SIMPCHINESE} "文件同步（rsync，GPL，源码地址见 SOURCES.txt）"
LangString group_bat ${LANG_ENGLISH} "Highlight files (bat 0.27.0)"
LangString group_bat ${LANG_SIMPCHINESE} "语法高亮阅读（bat 0.27.0）"
LangString group_brotli ${LANG_ENGLISH} "Brotli streams"
LangString group_brotli ${LANG_SIMPCHINESE} "Brotli 压缩与解压"
LangString group_fsh_archive ${LANG_ENGLISH} "TAR, ZIP and 7z archives"
LangString group_fsh_archive ${LANG_SIMPCHINESE} "TAR、ZIP 与 7z 归档"
LangString group_zcat ${LANG_ENGLISH} "Read gzip streams"
LangString group_zcat ${LANG_SIMPCHINESE} "读取 gzip 流"
LangString group_column ${LANG_ENGLISH} "Align columns"
LangString group_column ${LANG_SIMPCHINESE} "表格对齐"
LangString group_xxd ${LANG_ENGLISH} "Hex dump and reverse"
LangString group_xxd ${LANG_SIMPCHINESE} "十六进制转储与还原"
LangString group_iconv ${LANG_ENGLISH} "Convert text encodings"
LangString group_iconv ${LANG_SIMPCHINESE} "文本转码"
LangString group_file ${LANG_ENGLISH} "Identify file contents"
LangString group_file ${LANG_SIMPCHINESE} "文件类型识别"
LangString group_truncate ${LANG_ENGLISH} "File size (truncate)"
LangString group_truncate ${LANG_SIMPCHINESE} "调整文件长度 (truncate)"
LangString standard ${LANG_ENGLISH} "Original tools"
LangString standard ${LANG_SIMPCHINESE} "原有工具"
LangString allTools ${LANG_ENGLISH} "Shell and all tools"
LangString allTools ${LANG_SIMPCHINESE} "Shell 和全部工具"
LangString shellOnly ${LANG_ENGLISH} "Shell only"
LangString shellOnly ${LANG_SIMPCHINESE} "仅 Shell"
LangString fail ${LANG_ENGLISH} "Close running programs and check the installation directory."
LangString fail ${LANG_SIMPCHINESE} "未能完成操作。请关闭正在使用的程序并检查安装目录。"
InstType "$(standard)"
InstType "$(shellOnly)"
InstType "$(allTools)"

Function CheckMaintenance
  ${GetParameters} $params
  ClearErrors
  ${GetOptions} $params "/MAINTAIN" $0
  ${IfNot} ${Errors}
    Abort
  ${EndIf}
FunctionEnd

Section "fsh.exe"
  SectionIn 1 2 3 RO
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  ClearErrors
  FileOpen $list "$PLUGINSDIR\selected.txt" w
  ${If} ${Errors}
    SetErrorLevel 1
    Abort
  ${EndIf}
  StrCpy $mode "user"
  StrCpy $selected "page"
  IfSilent 0 +2
    StrCpy $selected "auto"
  ${GetParameters} $params
  ClearErrors
  ${GetOptions} $params "/PORTABLE" $0
  ${IfNot} ${Errors}
    StrCpy $mode "portable"
  ${EndIf}
  ClearErrors
  ${GetOptions} $params "/MAINTAIN" $0
  ${IfNot} ${Errors}
    StrCpy $mode "maintain"
  ${EndIf}
  ClearErrors
  ${GetOptions} $params "/ADD=" $0
  ${IfNot} ${Errors}
    StrCpy $selected "+$0"
  ${EndIf}
  ClearErrors
  ${GetOptions} $params "/TOOLS=" $0
  ${IfNot} ${Errors}
    StrCpy $selected "=$0"
    ${If} $0 == "none"
    ${OrIf} $0 == "all"
      StrCpy $selected $0
    ${EndIf}
  ${EndIf}
SectionEnd

!macro Tool tool preset
Section "${tool}" sec_${tool}
  SectionIn ${preset}
  ClearErrors
  FileWrite $list "${tool}$\r$\n"
  ${If} ${Errors}
    SetErrorLevel 1
    Abort
  ${EndIf}
SectionEnd
!macroend
!include commands.nsh

!macro Run action
  File Install.exe
  File tools.txt
  File payloads.txt
  nsExec::ExecToStack '"$PLUGINSDIR\Install.exe" ${action} "$INSTDIR" "$selected" "$mode" "$EXEPATH"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    DetailPrint "$1"
    MessageBox MB_OK|MB_ICONSTOP "$(fail)$\r$\n$1" /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
!macroend

!macro RestoreTool tool
  SearchPath $0 "${tool}.exe"
  ${If} $0 != ""
    SectionSetText ${sec_${tool}} "${tool} *"
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\.fsh-install"
    ReadINIStr $0 "$PLUGINSDIR\previous.ini" tools "${tool}"
    ${If} $0 == "1"
      !insertmacro SelectSection ${sec_${tool}}
    ${Else}
      !insertmacro UnselectSection ${sec_${tool}}
    ${EndIf}
  ${EndIf}
!macroend

Function RestoreSelection
  ${If} $prevDir == $INSTDIR
    Return
  ${EndIf}
  SetCurInstType 0
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  ${If} ${FileExists} "$INSTDIR\.fsh-install"
    !insertmacro Run preview
  ${EndIf}
  StrCpy $prevDir $INSTDIR
  !include restore.nsh
  FileOpen $0 "$EXEPATH" r
  FileSeek $0 0 END $bundle
  FileClose $0
FunctionEnd

!macro CountTool tool bytes
  ${If} $1 == 0
  ${AndIf} ${SectionIsSelected} ${sec_${tool}}
    IntOp $total $total + ${bytes}
    StrCpy $1 1
  ${EndIf}
!macroend
Function ShowSize
  StrCpy $total 0
  !include sizes.nsh
  GetDlgItem $0 $mui.ComponentsPage 1006
  SendMessage $0 ${WM_SETTEXT} 0 "STR:$(pick)"
FunctionEnd
Function .onSelChange
  Call ShowSize
FunctionEnd

Section -Install
  FileClose $list
  File fsh.exe
  File LICENSE
  File NOTICE
  File THIRD_PARTY_LICENSE_TEXTS.txt
  File SOURCES.txt
  !include extract.nsh
  WriteUninstaller "$PLUGINSDIR\uninstall.exe"
  !insertmacro Run install
SectionEnd

Function un.onInit
  ${GetParameters} $params
  ; Preserve unattended removal. Never fall through to removal on a maintenance error.
  StrCmpS $params "/S" done
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File Install.exe
  ClearErrors
  ExecWait '"$PLUGINSDIR\Install.exe" maintain "$INSTDIR" $params' $0
  IfErrors failed
  StrCmp $0 10 done
  SetErrorLevel $0
  Quit
  failed:
  SetErrorLevel 1
  Quit
  done:
FunctionEnd

Section "Uninstall"
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  !insertmacro Run remove
SectionEnd
