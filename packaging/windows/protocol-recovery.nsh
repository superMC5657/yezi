; Only used when the main program cannot perform protocol maintenance.
; $6 is the transaction handle. Abandon all values if a subkey cannot be written.
!macro YeZiProtocolValue KEY NAME DATA
  System::Call 'advapi32::RegCreateKeyTransactedW(p 0x80000001,w "${KEY}",i 0,p 0,i 0,i 2,p 0,*p .r7,p 0,p r6,p 0) i.r0'
  StrCmp $0 0 0 yz_rollback
  StrCpy $2 '${DATA}'
  StrLen $3 $2
  IntOp $3 $3 + 1
  IntOp $3 $3 * 2
  System::Call 'advapi32::RegSetValueExW(p r7,w "${NAME}",i 0,i 1,w r2,i r3) i.r0'
  System::Call 'advapi32::RegCloseKey(p r7)'
  StrCmp $0 0 0 yz_rollback
!macroend

; Same lock, current-user ownership and channel handoff as yezi-desktop.
!macro YeZiRecoverProtocol ROOT LOCKDIR
  !define YZ_PROTO "${ROOT}\Classes\yezi"
  !define YZ_COMMAND "${YZ_PROTO}\shell\open\command"
  !if "${MAINBINARYNAME}" == "yezi-gpui-preview"
    !define YZ_PEER "YeZi"
  !else
    !define YZ_PEER "YeZi Preview"
  !endif
  !define YZ_ENTRY "${ROOT}\Microsoft\Windows\CurrentVersion\Uninstall\${YZ_PEER}"
  !define /math YZ_BYTES ${NSIS_MAX_STRLEN} * 2

  System::Store "s"
  System::Call 'kernel32::GetEnvironmentVariableW(w "YEZI_DATA_DIR", w .r2, i ${NSIS_MAX_STRLEN}) i.r0'
  StrCmp $0 0 yz_shared
  IntCmp $0 ${NSIS_MAX_STRLEN} yz_ok 0 yz_ok
  System::Call 'shlwapi::StrTrimW(w r2r2, w " $\t$\r$\n")'
  StrCmp $2 "" 0 yz_ok
yz_shared:
  StrCpy $8 1
  CreateDirectory "${LOCKDIR}"
  System::Call 'kernel32::CreateFileW(w "${LOCKDIR}\yezi-protocol", i 0xC0000000, i 3, p 0, i 4, i 128, p 0) p.r1'
  StrCmp $1 -1 yz_failed
  StrCpy $6 250
yz_lock:
  System::Call 'kernel32::LockFile(p r1, i 0, i 0, i -1, i -1) i.r0'
  StrCmp $0 0 0 yz_read
  IntOp $6 $6 - 1
  StrCmp $6 0 yz_close
  Sleep 20
  Goto yz_lock
yz_read:
  ; ERROR_FILE_NOT_FOUND is distinct from a denied or malformed registry read.
  System::Call 'advapi32::RegGetValueW(p 0x80000001,w "${YZ_COMMAND}",p 0,i 2,p 0,w .r2,*i ${YZ_BYTES}) i.r0'
  StrCmp $0 2 yz_success
  StrCmp $0 0 0 yz_unlock
  System::Call 'shlwapi::StrTrimW(w r2r2, w " $\t$\r$\n")'
  StrCmp $2 '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"' yz_peer
  StrCmp $2 '"\\?\$INSTDIR\${MAINBINARYNAME}.exe" "%1"' 0 yz_success

yz_peer:
  System::Call 'advapi32::RegGetValueW(p 0x80000001,w "${YZ_ENTRY}",w "MainBinaryName",i 2,p 0,w .r3,*i ${YZ_BYTES}) i.r0'
  StrCmp $0 2 yz_remove
  StrCmp $0 0 0 yz_unlock
  !if "${YZ_PEER}" == "YeZi"
    StrCmp $3 "yezi.exe" +2
    StrCmp $3 "yezi-gpui.exe" 0 yz_unlock
  !else
    StrCmp $3 "yezi-gpui-preview.exe" 0 yz_unlock
  !endif
  ClearErrors
  ReadRegStr $4 HKCU "${YZ_ENTRY}" "InstallLocation"
  IfErrors yz_unlock
  StrCpy $5 $4 1
  StrCmp $5 '"' 0 yz_path
  StrCpy $5 $4 1 -1
  StrCmp $5 '"' 0 yz_unlock
  StrCpy $4 $4 -1 1
yz_path:
  StrCpy $5 $4 4
  StrCmp $5 "\\?\" 0 +2
  StrCpy $4 $4 "" 4
  System::Call 'shlwapi::PathGetDriveNumberW(w r4) i.r0'
  StrCmp $0 -1 yz_unlock
  StrCpy $5 $4 2 1
  StrCmp $5 ":\" 0 yz_unlock
  System::Call 'shlwapi::StrChrW(w r4, i 34) p.r0'
  StrCmp $0 0 0 yz_unlock
  ; The quoted command and its argument must fit without truncation.
  StrLen $5 $4
  StrLen $6 $3
  IntOp $5 $5 + $6
  IntOp $5 $5 + 8
  IntCmp $5 ${NSIS_MAX_STRLEN} yz_unlock 0 yz_unlock
  StrCpy $5 $4 1 -1
  StrCmp $5 "\" 0 +2
  StrCpy $4 $4 -1
  StrCpy $4 "$4\$3"
  System::Call 'kernel32::GetFileAttributesW(w r4) i.r0 ?e'
  Pop $5
  StrCmp $0 -1 0 yz_assign
  StrCmp $5 2 yz_remove
  StrCmp $5 3 yz_remove yz_unlock
yz_assign:
  IntOp $5 $0 & 0x10
  StrCmp $5 0 0 yz_remove
  System::Call 'ktmw32::CreateTransaction(p 0,p 0,i 0,i 0,i 0,i 0,p 0) p.r6'
  StrCmp $6 -1 yz_unlock
  !insertmacro YeZiProtocolValue "${YZ_COMMAND}" "" '"$4" "%1"'
  !insertmacro YeZiProtocolValue "${YZ_PROTO}\DefaultIcon" "" '"$4",0'
  !insertmacro YeZiProtocolValue "${YZ_PROTO}" "" "URL:YeZi Protocol"
  !insertmacro YeZiProtocolValue "${YZ_PROTO}" "URL Protocol" ""
  System::Call 'ktmw32::CommitTransaction(p r6) i.r0'
  StrCmp $0 0 yz_rollback
  System::Call 'kernel32::CloseHandle(p r6)'
  Goto yz_success
yz_rollback:
  System::Call 'ktmw32::RollbackTransaction(p r6)'
  System::Call 'kernel32::CloseHandle(p r6)'
  Goto yz_unlock
yz_remove:
  ClearErrors
  DeleteRegKey HKCU "${YZ_PROTO}"
  IfErrors yz_unlock
yz_success:
  StrCpy $8 0
yz_unlock:
  System::Call 'kernel32::UnlockFile(p r1, i 0, i 0, i -1, i -1)'
yz_close:
  System::Call 'kernel32::CloseHandle(p r1)'
  StrCmp $8 0 yz_ok
yz_failed:
  System::Store "l"
  SetErrors
  Goto yz_done
yz_ok:
  System::Store "l"
  ClearErrors
yz_done:
  !undef YZ_BYTES
  !undef YZ_ENTRY
  !undef YZ_PEER
  !undef YZ_COMMAND
  !undef YZ_PROTO
!macroend

; Unpublish before handoff so concurrent departures never select each other.
!macro YeZiTryUninstallProtocol ROOT LOCKDIR
  ReadRegStr $R6 SHCTX "${UNINSTKEY}" "MainBinaryName"
  ${If} $R6 != ""
    ClearErrors
    DeleteRegValue SHCTX "${UNINSTKEY}" "MainBinaryName"
    IfErrors yz_uninstall_failed
  ${EndIf}
  ClearErrors
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --yezi-protocol-uninstall' $R7
  ${If} ${Errors}
  ${OrIf} $R7 != 0
    !insertmacro YeZiRecoverProtocol "${ROOT}" "${LOCKDIR}"
    ${If} ${Errors}
      ; Keep the installation available for a retry if registration is locked or denied.
      ${If} $R6 != ""
        WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName" "$R6"
      ${EndIf}
      Goto yz_uninstall_failed
    ${EndIf}
  ${EndIf}
  ClearErrors
  Goto yz_uninstall_done
yz_uninstall_failed:
  SetErrors
yz_uninstall_done:
!macroend

!macro YeZiUninstallProtocol
  !insertmacro YeZiTryUninstallProtocol "Software" "$PROFILE\.yezi-operation-locks"
  ${If} ${Errors}
    SetErrorLevel 1
    Abort "Could not update the yezi:// association. The application has not been removed."
  ${EndIf}
!macroend
