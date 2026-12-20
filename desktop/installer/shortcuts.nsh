; 机器级安装与旧版共享开始菜单和桌面，通过目标路径区分链接归属。
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
Var LinkFailed
Var LinkPath
Var LinkOwned

!macro DefineLinkCheck PREFIX
Function ${PREFIX}CheckLink
  StrCpy $LinkOwned 0
  StrCpy $0 0
  StrCpy $1 0
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("$LinkPath",0).r2'
      ${If} $2 = 0
        ${IShellLink::GetPath} $0 '(.r3,${NSIS_MAX_STRLEN},0,0).r2'
        ${If} $2 = 0
        ${AndIf} $3 == "$INSTDIR\${APP}"
          StrCpy $LinkOwned 1
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
FunctionEnd
!macroend

!insertmacro DefineLinkCheck ""
!insertmacro DefineLinkCheck "un."

; 从空对象重建，不能只检查目标文件存在。旧链接可能保留错误的参数、图标或 AppID。
Function WriteNativeLink
  StrCpy $0 0
  StrCpy $1 0
  StrCpy $2 0
  StrCpy $3 0
  StrCpy $4 0
  StrCpy $5 0
  StrCpy $6 0
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  StrCmp $0 0 release
  ${IShellLink::SetPath} $0 '("$INSTDIR\${APP}").r7'
  StrCmp $7 0 0 release
  ${IShellLink::SetWorkingDirectory} $0 '("$INSTDIR").r7'
  StrCmp $7 0 0 release
  ${IShellLink::SetIconLocation} $0 '("$INSTDIR\${APP}",0).r7'
  StrCmp $7 0 0 release
  ${IShellLink::SetDescription} $0 '("私有云 · FileSync Native ${VERSION}").r7'
  StrCmp $7 0 0 release
  ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r1).r7'
  StrCmp $7 0 0 release
  System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r2'
  StrCmp $2 0 release
  ; VT_LPWSTR 的字符串从偏移 8 开始，后两个指针适配 32/64 位 PROPVARIANT。
  System::Call 'shlwapi::SHStrDupW(w "${APP_ID}", *p .r4)i.r7'
  StrCmp $7 0 0 release
  System::Call '*(&i2 ${VT_LPWSTR},&i2 0,&i4 0,p r4,p 0)p.r3'
  StrCmp $3 0 release
  ${IPropertyStore::SetValue} $1 '($2,$3).r7'
  StrCmp $7 0 0 release
  ${IPropertyStore::Commit} $1 '().r7'
  StrCmp $7 0 0 release
  ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r5).r7'
  StrCmp $7 0 0 release
  ${IPersistFile::Save} $5 '("$LinkPath",1).r7'
  StrCmp $7 0 0 release
  StrCpy $6 1
release:
  ${If} $5 P<> 0
    ${IUnknown::Release} $5 ""
  ${EndIf}
  ${If} $4 P<> 0
    System::Call 'ole32::CoTaskMemFree(p r4)'
  ${EndIf}
  ${If} $3 P<> 0
    System::Free $3
  ${EndIf}
  ${If} $2 P<> 0
    System::Free $2
  ${EndIf}
  ${If} $1 P<> 0
    ${IUnknown::Release} $1 ""
  ${EndIf}
  ${If} $0 P<> 0
    ${IUnknown::Release} $0 ""
  ${EndIf}
  StrCmp $6 1 0 failed
  Call CheckLink
  StrCmp $LinkOwned 1 0 failed
  System::Call 'shell32::SHChangeNotify(i 0x2000,i 5,w "$LinkPath",p 0)'
  Return
failed:
  DetailPrint "快捷方式写入或校验失败：$LinkPath"
  StrCpy $LinkFailed 1
FunctionEnd

; 两个历史名称都检查。原来用备用名称的安装保留该名称，避免升级生成重复图标。
!macro EnsureLink PRIMARY FALLBACK
  StrCpy $8 0
  StrCpy $LinkPath "${PRIMARY}"
  ${If} ${FileExists} "$LinkPath"
    Call CheckLink
    ${If} $LinkOwned == 1
      Call WriteNativeLink
      StrCpy $8 1
    ${EndIf}
  ${EndIf}
  StrCpy $LinkPath "${FALLBACK}"
  ${If} ${FileExists} "$LinkPath"
    Call CheckLink
    ${If} $LinkOwned == 1
      Call WriteNativeLink
      StrCpy $8 1
    ${EndIf}
  ${EndIf}
  ${If} $8 == 0
    ${IfNot} ${FileExists} "${PRIMARY}"
      StrCpy $LinkPath "${PRIMARY}"
      Call WriteNativeLink
    ${ElseIfNot} ${FileExists} "${FALLBACK}"
      Call WriteNativeLink
    ${Else}
      DetailPrint "两个快捷方式名称均被其他程序占用，保留原入口"
      StrCpy $LinkFailed 1
    ${EndIf}
  ${EndIf}
!macroend

!macro RemoveOwnedLink PATH
  StrCpy $LinkPath "${PATH}"
  ${If} ${FileExists} "$LinkPath"
    Call un.CheckLink
    ${If} $LinkOwned == 1
      Delete "$LinkPath"
    ${EndIf}
  ${EndIf}
!macroend
