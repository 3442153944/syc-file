; 在已提权的安装进程内执行。只停止属于当前安装目录的 syc0 服务，
; 等待 SCM 和服务进程都退出后再替换文件。不能按进程名结束所有 WireGuard。
!macro StopFileSyncTunnel
    Call StopFileSyncTunnel
!macroend

!macro DefineStopFileSyncTunnel PREFIX
Function ${PREFIX}StopFileSyncTunnel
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
    StrCpy $0 0
    StrCpy $1 0
    StrCpy $2 0
    StrCpy $3 0
    StrCpy $9 ""
    System::Call 'advapi32::OpenSCManagerW(p 0,p 0,i 1)p.r0'
    StrCmp $0 0 tunnel_failed
    ; SERVICE_QUERY_STATUS | SERVICE_STOP
    System::Call 'advapi32::OpenServiceW(p r0,w "WireGuardTunnel$$syc0",i 0x24)p.r1 ?e'
    Pop $4
    StrCmp $1 0 0 check_owner
    StrCmp $4 1060 tunnel_cleanup tunnel_failed
check_owner:
    ClearErrors
    ReadRegStr $4 HKLM "SYSTEM\CurrentControlSet\Services\WireGuardTunnel$$syc0" "ImagePath"
    IfErrors tunnel_failed
    ; CommandLineToArgvW 可处理 Program Files 路径中的空格和双引号。
    System::Call 'shell32::CommandLineToArgvW(w r4,*i .r5)p.r6'
    StrCmp $6 0 tunnel_failed
    StrCmp $5 3 0 foreign_service
    System::Call '*$6(p .r4, p .r5, p .r7)'
    System::Call 'kernel32::lstrcpynW(w .r4,p r4,i ${NSIS_MAX_STRLEN})'
    System::Call 'kernel32::lstrcpynW(w .r5,p r5,i ${NSIS_MAX_STRLEN})'
    System::Call 'kernel32::lstrcpynW(w .r7,p r7,i ${NSIS_MAX_STRLEN})'
    StrCmp $4 "$INSTDIR\wireguard\wireguard.exe" owner_path
    StrCmp $4 "$INSTDIR\resources\wireguard\wireguard.exe" owner_path foreign_service
owner_path:
    StrCmp $5 "/tunnelservice" 0 foreign_service
    ; 仅匹配同目录程序为 syc0 创建的内存隧道或 WireGuard 托管配置。
    StrCpy $8 $7 16 -16
    StrCmp $8 "\syc0.conf.dpapi" owner_ok
    ReadEnvStr $8 "ProgramData"
    StrCmp $7 "$8\syc\syc0.conf" owner_ok
    StrCpy $8 $7 25
    StrCmp $8 "\\.\pipe\filesync-memory-" 0 foreign_service
    StrCpy $8 $7 10 -10
    StrCmp $8 "\syc0.conf" 0 foreign_service
owner_ok:
    System::Call 'kernel32::LocalFree(p r6)'
    System::Alloc 36
    Pop $2
    StrCmp $2 0 tunnel_failed
    StrCpy $8 150
    StrCpy $7 0
poll_tunnel:
    System::Call 'advapi32::QueryServiceStatusEx(p r1,i 0,p r2,i 36,*i .r4)i.r5'
    StrCmp $5 0 tunnel_failed
    System::Call '*$2(i, i .r4, i, i, i, i, i, i .r5)'
    StrCmp $4 1 wait_process
    StrCmp $3 0 0 request_stop
    StrCmp $5 0 request_stop
    System::Call 'kernel32::OpenProcess(i 0x100000,i 0,i r5)p.r3'
    StrCmp $3 0 tunnel_failed
request_stop:
    StrCmp $4 3 wait_stop
    StrCmp $7 1 wait_stop
    DetailPrint "正在停止私有云组网隧道 syc0…"
    System::Call 'advapi32::ControlService(p r1,i 1,p r2)i.r4 ?e'
    Pop $5
    StrCmp $4 0 0 stop_sent
    StrCmp $5 1062 wait_process tunnel_failed
stop_sent:
    StrCpy $7 1
wait_stop:
    Sleep 100
    IntOp $8 $8 - 1
    StrCmp $8 0 tunnel_failed poll_tunnel
wait_process:
    StrCmp $3 0 tunnel_cleanup
    System::Call 'kernel32::WaitForSingleObject(p r3,i 5000)i.r4'
    StrCmp $4 0 tunnel_cleanup tunnel_failed
foreign_service:
    System::Call 'kernel32::LocalFree(p r6)'
    DetailPrint "syc0 不属于当前安装目录，保留该隧道。"
    Goto tunnel_cleanup
tunnel_failed:
    StrCpy $9 "无法确认私有云组网隧道已停止，已中止安装。请检查 syc0 服务后重试。"
tunnel_cleanup:
    StrCmp $3 0 +2
    System::Call 'kernel32::CloseHandle(p r3)'
    StrCmp $2 0 +2
    System::Free $2
    StrCmp $1 0 +2
    System::Call 'advapi32::CloseServiceHandle(p r1)'
    StrCmp $0 0 +2
    System::Call 'advapi32::CloseServiceHandle(p r0)'
    StrCmp $9 "" tunnel_done
    MessageBox MB_ICONSTOP|MB_OK "$9"
    SetErrorLevel 5
    Quit
tunnel_done:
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
!insertmacro DefineStopFileSyncTunnel ""
!insertmacro DefineStopFileSyncTunnel "un."
