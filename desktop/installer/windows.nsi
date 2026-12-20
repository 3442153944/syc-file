; 机器级安装。只替换本程序文件，保留配置、日志和同步目录。
Unicode true
RequestExecutionLevel admin
ManifestDPIAware true
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "stop-tunnel.nsh"

!define APP "filesync-native.exe"
!define MARKER "filesync-native.install"
!define OWNER "filesync-native|slint-nsis|windows|${ARCH}"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FileSyncNative"
!define WORK "$INSTDIR\.filesync-native-update"
!include "path.nsh"
!include "shortcuts.nsh"
!define SHARE_VERB "Software\Classes\*\shell\FileSyncNativeQuickShare"
!define SHARE_COMMAND '"$INSTDIR\${APP}" --quick-share "%1"'
Name "私有云"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\FileSyncNative"
!define MUI_ICON "..\..\web-view\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\web-view\src-tauri\icons\icon.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
; 安装包与卸载程序的文件属性跟随本次打包版本。
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductName" "私有云"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileDescription" "私有云安装程序"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "LegalCopyright" "© 私有云"

Var WaitPid
Var Restart
Var Existing
Var OldVersion

Function .onInit
  SetRegView 64
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "--wait-pid=" $WaitPid
  ${If} ${Errors}
    StrCpy $WaitPid ""
    ; 手动覆盖安装默认沿用 64 位卸载记录，显式选择的目录仍要重新校验。
    ReadRegStr $1 HKLM "${UNINSTALL_KEY}" "InstallLocation"
    ${If} $1 != ""
      StrCpy $INSTDIR $1
    ${EndIf}
  ${Else}
    IntCmpU $WaitPid 0 invalid_pid invalid_pid valid_pid
  ${EndIf}
valid_pid:
  ClearErrors
  ${GetOptions} $0 "--restart" $1
  ${Unless} ${Errors}
    StrCpy $Restart 1
  ${EndUnless}
  Return
invalid_pid:
  SetErrorLevel 2
  Abort "无效的升级进程参数"
FunctionEnd

; 只等待指定 PID。旧进程已结束时 OpenProcess 返回 ERROR_INVALID_PARAMETER。
Function WaitForOldProcess
  StrCmp $WaitPid "" done
  StrCpy $1 $WaitPid
  System::Call 'kernel32::OpenProcess(i 0x101000, i 0, i r1) p.r2 ?e'
  Pop $3
  StrCmp $2 0 0 opened
  StrCmp $3 87 done failed
opened:
  ; PID 已退出但句柄尚未释放时，仍可能打开进程，不能再依赖映像路径查询成功。
  System::Call 'kernel32::WaitForSingleObject(p r2, i 0) i.r7'
  StrCmp $7 0 close_handle
  StrCpy $4 ${NSIS_MAX_STRLEN}
  System::Call 'kernel32::QueryFullProcessImageNameW(p r2, i 0, w .r5, *i r4) i.r6'
  StrCmp $6 0 query_failed
  StrCpy $7 1
  StrCmp $5 "$INSTDIR\${APP}" 0 close_handle
  System::Call 'kernel32::WaitForSingleObject(p r2, i 60000) i.r7'
  Goto close_handle
query_failed:
  ; 进程也可能恰好在查询路径时退出，按同一进程句柄的最终状态判断。
  System::Call 'kernel32::WaitForSingleObject(p r2, i 0) i.r7'
close_handle:
  System::Call 'kernel32::CloseHandle(p r2)'
  StrCmp $7 0 done
failed:
  SetErrorLevel 3
  Abort "原进程仍在运行或不属于此安装目录"
done:
FunctionEnd

; 应用内升级由旧客户端启动安装器。按进程树结束父进程会把安装器一起结束。
!macro WaitForUpdate
  ${If} $WaitPid != ""
    Call WaitForOldProcess
  ${Else}
    nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /T /IM "${APP}"'
    Pop $0
  ${EndIf}
  nsExec::ExecToLog '"$SYSDIR\taskkill.exe" /F /T /IM "syc.exe"'
  Pop $0
  Sleep 300
  ClearErrors
!macroend

!macro ValidateMarker bad
  ClearErrors
  FileOpen $0 "$INSTDIR\${MARKER}" r
  IfErrors ${bad}
  FileRead $0 $1
  FileClose $0
  StrCmp $1 "${OWNER}" 0 ${bad}
  ReadRegStr $1 HKLM "${UNINSTALL_KEY}" "InstallLocation"
  StrCmp $1 "$INSTDIR" 0 ${bad}
!macroend

Function ValidateDirectory
  StrCpy $Existing 0
  IfFileExists "$INSTDIR\${MARKER}" installed
  StrCmp $WaitPid "" 0 invalid
  ReadRegStr $1 HKLM "${UNINSTALL_KEY}" "InstallLocation"
  StrCmp $1 "" 0 invalid
  ; 手动首次安装只接受空目录或新目录。
  FindFirst $0 $1 "$INSTDIR\*"
  IfErrors done
next_entry:
  StrCmp $1 "" empty
  StrCmp $1 "." skip
  StrCmp $1 ".." skip
  FindClose $0
  Goto invalid
skip:
  FindNext $0 $1
  Goto next_entry
empty:
  FindClose $0
  Goto done
installed:
  !insertmacro ValidateMarker invalid
  IfFileExists "$INSTDIR\${APP}" 0 invalid
  ReadRegStr $OldVersion HKLM "${UNINSTALL_KEY}" "DisplayVersion"
  StrCpy $Existing 1
  Goto done
invalid:
  SetErrorLevel 4
  Abort "请选择空目录或本版本私有云的原安装目录"
done:
FunctionEnd

; 在同一卷内先暂存再替换。被占用的文件不会强制解锁。
!macro ReplacePayload filename target
  ${If} ${FileExists} "$INSTDIR\${target}"
    ; 进程刚退出时，系统可能仍在释放可执行文件的映射。只重试当前文件。
    StrCpy $R6 20
retry_${filename}:
    ClearErrors
    Rename "$INSTDIR\${target}" "${WORK}\${filename}.old"
    IfErrors 0 replaced_${filename}
    IntOp $R6 $R6 - 1
    StrCmp $R6 0 rollback
    Sleep 100
    Goto retry_${filename}
replaced_${filename}:
  ${EndIf}
  ClearErrors
  Rename "${WORK}\${filename}.new" "$INSTDIR\${target}"
  IfErrors rollback
!macroend

!macro RestorePayload filename target
  ${If} ${FileExists} "${WORK}\${filename}.old"
    Delete "$INSTDIR\${target}"
    Rename "${WORK}\${filename}.old" "$INSTDIR\${target}"
  ${ElseIf} $Existing == 0
    Delete "$INSTDIR\${target}"
  ${EndIf}
!macroend

Section "私有云"
  SetShellVarContext all
  SetRegView 64
  Call ValidateDirectory
  !insertmacro WaitForUpdate
  IfFileExists "${WORK}\*.*" failed
  ${If} $Existing == 1
    !insertmacro StopFileSyncTunnel
  ${EndIf}
  ClearErrors
  CreateDirectory "${WORK}"
  IfErrors failed
  SetOutPath "${WORK}"
  ClearErrors
  File "/oname=client.new" "${CLIENT}"
  File "/oname=cli.new" "${CLI}"
  File "/oname=tunnel.new" "..\..\web-view\src-tauri\resources\wireguard\wireguard.exe"
  File "/oname=wg.new" "..\..\web-view\src-tauri\resources\wireguard\wg.exe"
  WriteUninstaller "${WORK}\uninstall.new"
  IfErrors cleanup
  SetOutPath "$INSTDIR"
  ClearErrors
  CreateDirectory "$INSTDIR\wireguard"
  ClearErrors
  CreateDirectory "$INSTDIR\cli"
  IfErrors cleanup
  !insertmacro ReplacePayload tunnel "wireguard\wireguard.exe"
  !insertmacro ReplacePayload wg "wireguard\wg.exe"
  !insertmacro ReplacePayload cli "cli\syc.exe"
  !insertmacro ReplacePayload uninstall "uninstall.exe"
  !insertmacro ReplacePayload client "${APP}"
  ${If} $Existing == 0
    ClearErrors
    FileOpen $0 "$INSTDIR\${MARKER}" w
    IfErrors rollback
    FileWrite $0 "${OWNER}"
    FileClose $0
    IfErrors rollback
  ${EndIf}
  ClearErrors
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "私有云"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "EstimatedSize" $0
  IfErrors rollback
  !insertmacro AddFileSyncPath
  IfErrors rollback
  ; 程序及 PATH 已提交，快捷方式失败单独报告，避免撤回已成功的更新。
  StrCpy $LinkFailed 0
  !insertmacro EnsureLink "$SMPROGRAMS\私有云.lnk" "$SMPROGRAMS\私有云（新版）.lnk"
  !insertmacro EnsureLink "$DESKTOP\私有云（新版）.lnk" "$DESKTOP\FileSync Native.lnk"
  ; 与设置页共用当前用户的文件菜单，更新时同步刷新目标、图标和参数。
  ClearErrors
  ReadRegDWORD $0 HKCU "Software\FileSyncNative" "QuickShareDisabled"
  ${If} $0 != 1
    ReadRegStr $1 HKCU "${SHARE_VERB}\command" ""
    ${If} $1 == ""
    ${OrIf} $1 == '${SHARE_COMMAND}'
    ${OrIf} $Existing == 1
      ClearErrors
      WriteRegStr HKCU "${SHARE_VERB}" "" "用私有云快传"
      WriteRegStr HKCU "${SHARE_VERB}" "Icon" "$INSTDIR\${APP}"
      WriteRegStr HKCU "${SHARE_VERB}" "MultiSelectModel" "Player"
      WriteRegStr HKCU "${SHARE_VERB}\command" "" '${SHARE_COMMAND}'
      ${If} ${Errors}
        MessageBox MB_ICONEXCLAMATION|MB_OK "右键快传注册失败，可在设置的快传页重新启用。" /SD IDOK
      ${EndIf}
    ${EndIf}
  ${EndIf}
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  Delete "${WORK}\client.old"
  Delete "${WORK}\cli.old"
  Delete "${WORK}\tunnel.old"
  Delete "${WORK}\wg.old"
  Delete "${WORK}\uninstall.old"
  RMDir "${WORK}"
  ${If} $Restart == 1
    ; 直接启动刚替换的客户端，避免只确认 Explorer 已启动而实际客户端未启动。
    SetOutPath "$INSTDIR"
    ClearErrors
    Exec '"$INSTDIR\${APP}"'
    IfErrors restart_failed
  ${EndIf}
  ${If} $LinkFailed == 1
    MessageBox MB_ICONEXCLAMATION|MB_OK "安装已完成，但快捷方式更新失败。主程序位于 $INSTDIR\${APP}。" /SD IDOK
    SetErrorLevel 8
  ${Else}
    SetErrorLevel 0
  ${EndIf}
  Goto done
restart_failed:
  SetErrorLevel 7
  Abort "安装完成，请从开始菜单重新打开私有云"
rollback:
  !insertmacro RestorePayload client "${APP}"
  !insertmacro RestorePayload cli "cli\syc.exe"
  !insertmacro RestorePayload tunnel "wireguard\wireguard.exe"
  !insertmacro RestorePayload wg "wireguard\wg.exe"
  !insertmacro RestorePayload uninstall "uninstall.exe"
  ${If} $Existing == 0
    Delete "$INSTDIR\${MARKER}"
    DeleteRegKey HKLM "${UNINSTALL_KEY}"
  ${Else}
    WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "$OldVersion"
  ${EndIf}
cleanup:
  SetOutPath "$INSTDIR"
  Delete "${WORK}\client.new"
  Delete "${WORK}\cli.new"
  Delete "${WORK}\tunnel.new"
  Delete "${WORK}\wg.new"
  Delete "${WORK}\uninstall.new"
  RMDir "${WORK}"
failed:
  SetErrorLevel 5
  Abort "程序文件被占用或写入失败，已停止安装"
done:
SectionEnd

Section "Uninstall"
  SetShellVarContext all
  SetRegView 64
  !insertmacro ValidateMarker invalid
  Call un.StopFileSyncTunnel
  !insertmacro RemoveFileSyncPath
  IfErrors invalid
  ClearErrors
  Delete "$INSTDIR\${APP}"
  IfErrors invalid
  Delete "$INSTDIR\cli\syc.exe"
  RMDir "$INSTDIR\cli"
  Delete "$INSTDIR\wireguard\wireguard.exe"
  Delete "$INSTDIR\wireguard\wg.exe"
  RMDir "$INSTDIR\wireguard"
  Delete "$INSTDIR\OFL.txt"
  Delete "$INSTDIR\${MARKER}"
  Delete "$INSTDIR\uninstall.exe"
  !insertmacro RemoveOwnedLink "$SMPROGRAMS\私有云.lnk"
  !insertmacro RemoveOwnedLink "$SMPROGRAMS\私有云（新版）.lnk"
  !insertmacro RemoveOwnedLink "$DESKTOP\私有云（新版）.lnk"
  !insertmacro RemoveOwnedLink "$DESKTOP\FileSync Native.lnk"
  ReadRegStr $0 HKCU "${SHARE_VERB}\command" ""
  ${If} $0 == '${SHARE_COMMAND}'
    DeleteRegKey HKCU "${SHARE_VERB}"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}
  DeleteRegKey HKLM "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
  Goto done
invalid:
  SetErrorLevel 6
  Abort "安装标记无效或程序正在运行"
done:
SectionEnd
