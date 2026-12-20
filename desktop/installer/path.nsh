; 系统 Path 可能远长于 NSIS 字符串。只在原生 UTF-16 缓冲区中读写，
; 不使用 ReadRegStr 读 Path，也不把展开后的环境变量写回注册表。
!ifndef FILESYNC_PATH_NSH
!define FILESYNC_PATH_NSH

!macro AddFileSyncPath
  Call FileSyncPath
!macroend

!macro RemoveFileSyncPath
  Call un.FileSyncPath
!macroend

!macro DefineFileSyncPath PREFIX MODE
Function ${PREFIX}FileSyncPath
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  SetRegView 64
  ; $0 注册表句柄，$2 原始类型，$3 字节数，$4 原文，$8 比较用副本。
  StrCpy $0 0
  StrCpy $4 0
  StrCpy $8 0
  StrCpy $R2 0
  StrCpy $R3 0
  StrCpy $R5 1
  StrLen $1 $INSTDIR
  IntOp $1 $1 + 4
  IntCmpU $1 ${NSIS_MAX_STRLEN} path_done 0 path_done
  StrCpy $9 "$INSTDIR\cli"
  System::Call 'shlwapi::StrChrW(w r9,i 59)p.r1'
  StrCmp $1 0 0 path_done
  ClearErrors
  ReadRegStr $R0 HKLM "${UNINSTALL_KEY}" "CliPathEntry"
!if "${MODE}" == "remove"
  ; 预先存在的目录从未标记；即使卸载也不能删除用户自己的条目。
  StrCmp $R0 "$9" 0 path_ok
  StrCpy $9 $R0
!else
  StrCmp $R0 "" path_check_file
  StrCmp $R0 "$9" 0 path_done
path_check_file:
  IfFileExists "$9\syc.exe" 0 path_done
!endif
path_open:
  System::Call 'advapi32::RegOpenKeyExW(p -2147483646,w "SYSTEM\CurrentControlSet\Control\Session Manager\Environment",i 0,i 0x103,*p .r0)i.r1'
  StrCmp $1 0 0 path_done
  System::Call 'advapi32::RegQueryValueExW(p r0,w "Path",p 0,*i .r2,p 0,*i .r3)i.r1'
  StrCmp $1 0 path_exists
  StrCmp $1 2 0 path_done
!if "${MODE}" == "remove"
  Goto path_clear
!else
  ; 原先没有该值时新建 REG_EXPAND_SZ，卸载仅剩本项时恢复为不存在。
  StrCpy $R3 1
  StrCpy $2 2
  StrCpy $3 2
!endif
path_exists:
  StrCmp $2 1 path_allocate
  StrCmp $2 2 0 path_done
!if "${MODE}" == "add"
  ; REG_EXPAND_SZ 中的百分号可能改变实际搜索目录。
  System::Call 'shlwapi::StrChrW(w r9,i 37)p.r1'
  StrCmp $1 0 0 path_done
!endif
path_allocate:
  ; 单个 Windows 环境变量至多 32767 个 UTF-16 单位；异常或超长值拒绝改写。
  IntCmpU $3 65534 0 0 path_done
  IntCmpU $3 2 0 path_done 0
  IntOp $1 $3 & 1
  StrCmp $1 0 0 path_done
  System::Alloc 65536
  Pop $4
  StrCmp $4 0 path_done
  System::Alloc 65536
  Pop $8
  StrCmp $8 0 path_done
  System::Call '*$4(&i2 0)'
  StrCmp $R3 1 path_validate
  System::Int64Op $4 + $3
  Pop $7
  System::Call '*$7(&i2 0)'
  System::Call 'advapi32::RegQueryValueExW(p r0,w "Path",p 0,*i .r6,p r4,*i r3)i.r1'
  StrCmp $1 0 0 path_done
  StrCmp $6 $2 0 path_done
path_validate:
  ; 不接受内嵌 NUL 或缺失终止符，以免把原值的后半段截断。
  System::Call 'kernel32::lstrlenW(p r4)i.r1'
  IntOp $1 $1 + 1
  IntOp $1 $1 * 2
  StrCmp $1 $3 0 path_done
  System::Int64Op $4 + $3
  Pop $7
  System::Int64Op $7 - 2
  Pop $7
  StrCpy $5 $4
  ; $5 当前条目起点，$6 分号或结尾，$7 整个字符串结尾。
path_scan:
  System::Call 'shlwapi::StrChrW(p r5,i 59)p.r6'
  StrCmp $6 0 0 +2
  StrCpy $6 $7
  System::Call '*$6(&i2 0)'
!if "${MODE}" == "add"
  StrCmp $2 2 0 path_copy
  System::Call 'kernel32::ExpandEnvironmentStringsW(p r5,p r8,i 32768)i.r1'
  IntCmpU $1 32768 path_compare 0 path_done
  StrCmp $1 0 path_done path_compare
path_copy:
  System::Call 'kernel32::lstrcpyW(p r8,p r5)'
path_compare:
  StrCpy $1 ' "'
  System::Call 'shlwapi::StrTrimW(p r8,w r1)'
  System::Call 'kernel32::lstrcmpiW(p r8,w r9)i.r1'
  StrCmp $1 0 path_ok
  StrCpy $1 "$9\"
  System::Call 'kernel32::lstrcmpiW(p r8,w r1)i.r1'
  StrCmp $1 0 path_ok
!else
  ; 仅移除一份逐字相等的自有项，其他变体和重复项原样保留。
  System::Call 'kernel32::lstrcmpW(p r5,w r9)i.r1'
  StrCmp $1 0 0 path_advance
  StrCpy $R2 $5
  StrCpy $R4 $6
path_advance:
!endif
  StrCmp $6 $7 path_scanned
  System::Call '*$6(&i2 59)'
  System::Int64Op $6 + 2
  Pop $5
  Goto path_scan
path_scanned:
  ; 写入前再次比较原始值，发现其他安装器并发修改时保留对方的结果。
  System::Int64Op $8 + $3
  Pop $1
  System::Call '*$1(&i2 0)'
  System::Call 'advapi32::RegQueryValueExW(p r0,w "Path",p 0,*i .r6,p r8,*i r3)i.r1'
  StrCmp $R3 1 0 path_recheck
  StrCmp $1 2 path_edit path_done
path_recheck:
  StrCmp $1 0 0 path_done
  StrCmp $6 $2 0 path_done
  System::Call 'kernel32::lstrcmpW(p r4,p r8)i.r1'
  StrCmp $1 0 0 path_done
path_edit:
!if "${MODE}" == "add"
  StrLen $1 $9
  IntOp $1 $1 * 2
  StrCmp $3 2 +2
  IntOp $1 $1 + 2
  IntOp $1 $1 + $3
  IntCmpU $1 65534 0 0 path_done
  StrCmp $3 2 path_append
  System::Call 'kernel32::lstrcatW(p r4,w ";")'
path_append:
  System::Call 'kernel32::lstrcatW(p r4,w r9)'
  StrCpy $3 $1
  ClearErrors
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "CliPathCreated" $R3
  WriteRegStr HKLM "${UNINSTALL_KEY}" "CliPathEntry" "$9"
  IfErrors path_clear_failed
!else
  StrCmp $R2 0 path_clear
  StrCpy $5 $R2
  StrCpy $6 $R4
  StrCmp $5 $4 path_first
  System::Int64Op $5 - 2
  Pop $5
  Goto path_splice
path_first:
  StrCmp $6 $7 0 path_skip_separator
  ReadRegDWORD $R1 HKLM "${UNINSTALL_KEY}" "CliPathCreated"
  StrCmp $R1 1 0 path_splice
  System::Call 'advapi32::RegDeleteValueW(p r0,w "Path")i.r1'
  StrCmp $1 0 path_changed path_done
path_skip_separator:
  System::Int64Op $6 + 2
  Pop $6
path_splice:
  ; 用临时副本移动尾部，避免重叠复制。前后的空项、大小写与变量均保留。
  System::Call 'kernel32::lstrcpyW(p r8,p r6)'
  System::Call 'kernel32::lstrcpyW(p r5,p r8)'
  System::Call 'kernel32::lstrlenW(p r4)i.r3'
  IntOp $3 $3 + 1
  IntOp $3 $3 * 2
!endif
  System::Call 'advapi32::RegSetValueExW(p r0,w "Path",i 0,i r2,p r4,i r3)i.r1'
!if "${MODE}" == "add"
  StrCmp $1 0 path_changed
path_clear_failed:
  DeleteRegValue HKLM "${UNINSTALL_KEY}" "CliPathEntry"
  DeleteRegValue HKLM "${UNINSTALL_KEY}" "CliPathCreated"
  Goto path_done
!else
  StrCmp $1 0 0 path_done
!endif
path_changed:
  ; 有界广播，避免未响应窗口阻塞安装。新终端继承更新后的环境。
  System::Call 'user32::SendMessageTimeoutW(p 0xffff,i 0x1a,p 0,w "Environment",i 2,i 2000,p 0)'
!if "${MODE}" == "remove"
path_clear:
  DeleteRegValue HKLM "${UNINSTALL_KEY}" "CliPathEntry"
  DeleteRegValue HKLM "${UNINSTALL_KEY}" "CliPathCreated"
!endif
path_ok:
  StrCpy $R5 0
path_done:
  StrCmp $8 0 path_free_original
  System::Free $8
path_free_original:
  StrCmp $4 0 path_close_key
  System::Free $4
path_close_key:
  StrCmp $0 0 path_result
  System::Call 'advapi32::RegCloseKey(p r0)'
path_result:
  ClearErrors
  StrCmp $R5 0 +2
  SetErrors
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
!macroend

!insertmacro DefineFileSyncPath "" "add"
!insertmacro DefineFileSyncPath "un." "remove"
!endif
