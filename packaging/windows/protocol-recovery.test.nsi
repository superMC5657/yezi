; Compile with /DOUTFILE=<temporary exe> and run with YEZI_DATA_DIR unset.
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "${OUTFILE}"
!include "LogicLib.nsh"
!include "protocol-recovery.nsh"
!ifndef MAINBINARYNAME
  !define MAINBINARYNAME "yezi"
!endif
!define ROOT "Software\YeZiProtocolTest-$9"
!define YZ_TEST_COMMAND "${ROOT}\Classes\yezi\shell\open\command"
!if "${MAINBINARYNAME}" == "yezi-gpui-preview"
  !define PEER "YeZi"
  !define BINARY "yezi-gpui.exe"
!else
  !define PEER "YeZi Preview"
  !define BINARY "yezi-gpui-preview.exe"
!endif
!define ENTRY "${ROOT}\Microsoft\Windows\CurrentVersion\Uninstall\${PEER}"
!define OWN '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'

!define UNINSTKEY "${ROOT}\TestUninstall"

Function Recover
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  !insertmacro YeZiTryUninstallProtocol "${ROOT}" "$PLUGINSDIR"
FunctionEnd

Section
  InitPluginsDir
  System::Call 'kernel32::GetCurrentProcessId() i.r9'
  StrCpy $INSTDIR "$PLUGINSDIR\missing"
  StrCpy $8 1
  ClearErrors
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" 'custom'
  IfErrors 0 +3
    StrCpy $8 10
    Goto done
  Call Recover
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 'custom' 0 done

  StrCpy $8 5
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" '${OWN}'
  System::Call 'kernel32::SetEnvironmentVariableW(w "YEZI_DATA_DIR", w "isolated")'
  Call Recover
  System::Call 'kernel32::SetEnvironmentVariableW(w "YEZI_DATA_DIR", p 0)'
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 '${OWN}' 0 done

  StrCpy $8 2
  System::Call 'kernel32::SetEnvironmentVariableW(w "YEZI_DATA_DIR", w "   ")'
  Call Recover
  System::Call 'kernel32::SetEnvironmentVariableW(w "YEZI_DATA_DIR", p 0)'
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 "" 0 done

  StrCpy $8 3
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" '${OWN}'
  WriteRegStr HKCU "${ENTRY}" "MainBinaryName" "unknown.exe"
  Call Recover
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 '${OWN}' 0 done

  StrCpy $8 4
  WriteRegStr HKCU "${ENTRY}" "MainBinaryName" "${BINARY}"
  WriteRegStr HKCU "${ENTRY}" "InstallLocation" '"$PLUGINSDIR\"'
  FileOpen $0 "$PLUGINSDIR\${BINARY}" w
  FileClose $0
  Call Recover
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 '"$PLUGINSDIR\${BINARY}" "%1"' 0 done
  ReadRegStr $0 HKCU "${UNINSTKEY}" "MainBinaryName"
  StrCmp $0 "" 0 done
  ReadRegStr $0 HKCU "${ROOT}\Classes\yezi\DefaultIcon" ""
  StrCmp $0 '"$PLUGINSDIR\${BINARY}",0' 0 done
  ReadRegStr $0 HKCU "${ROOT}\Classes\yezi" ""
  StrCmp $0 "URL:YeZi Protocol" 0 done
  ClearErrors
  ReadRegStr $0 HKCU "${ROOT}\Classes\yezi" "URL Protocol"
  IfErrors done
  StrCmp $0 "" 0 done
  StrCpy $8 6
  Delete "$PLUGINSDIR\${BINARY}"
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" '${OWN}'
  Call Recover
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 "" 0 done
  ; A directory named like the other executable is not an installed application.
  StrCpy $8 7
  CreateDirectory "$PLUGINSDIR\${BINARY}"
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" '  "\\?\$INSTDIR\${MAINBINARYNAME}.exe" "%1"  '
  WriteRegStr HKCU "${ENTRY}" "InstallLocation" '"\\?\$PLUGINSDIR"'
  Call Recover
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 "" 0 done
  RMDir "$PLUGINSDIR\${BINARY}"

  ; Hold the icon key in another transaction to make the second write fail.
  StrCpy $8 8
  WriteRegStr HKCU "${ENTRY}" "InstallLocation" '"$PLUGINSDIR"'
  FileOpen $0 "$PLUGINSDIR\${BINARY}" w
  FileClose $0
  WriteRegStr HKCU "${YZ_TEST_COMMAND}" "" '${OWN}'
  WriteRegStr HKCU "${ROOT}\Classes\yezi\DefaultIcon" "" "original"
  System::Call 'ktmw32::CreateTransaction(p 0,p 0,i 0,i 0,i 0,i 0,p 0) p.r6'
  StrCmp $6 -1 done
  System::Call 'advapi32::RegOpenKeyTransactedW(p 0x80000001,w "${ROOT}\Classes\yezi\DefaultIcon",i 0,i 2,*p .r7,p r6,p 0) i.r0'
  StrCmp $0 0 0 finish
  System::Call 'advapi32::RegSetValueExW(p r7,p 0,i 0,i 1,w "busy",i 10) i.r0'
  System::Call 'advapi32::RegCloseKey(p r7)'
  StrCmp $0 0 0 finish
  StrCpy $8 9
  ClearErrors
  Call Recover
  IfErrors 0 finish
  ReadRegStr $0 HKCU "${UNINSTKEY}" "MainBinaryName"
  StrCmp $0 "${MAINBINARYNAME}.exe" 0 finish
  ReadRegStr $0 HKCU "${YZ_TEST_COMMAND}" ""
  StrCmp $0 '${OWN}' 0 finish
  StrCpy $8 0
finish:
  System::Call 'ktmw32::RollbackTransaction(p r6)'
  System::Call 'kernel32::CloseHandle(p r6)'
done:
  DeleteRegKey HKCU "${ROOT}"
  SetErrorLevel $8
SectionEnd
