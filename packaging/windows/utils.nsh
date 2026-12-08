; Pure NSIS utilities for YeZi installer (replaces nsis_tauri_utils / Tauri stock utils.nsh).

!macro SetContext
  SetShellVarContext current
!macroend

; Compare two SemVer strings: Push new_ver; Push old_ver; Call SemverCompare; Pop $out (1=newer, 0=same, -1=older)
Function SemverCompare
  Exch $R8 ; old_ver
  Exch
  Exch $R9 ; new_ver
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4

  ; Strip +build metadata if present
  ${StrLoc} $0 $R9 "+" ">"
  ${If} $0 != ""
    StrCpy $R9 $R9 $0
  ${EndIf}
  ${StrLoc} $0 $R8 "+" ">"
  ${If} $0 != ""
    StrCpy $R8 $R8 $0
  ${EndIf}

  ; Split pre-release suffix at '-'
  StrCpy $1 ""
  ${StrLoc} $0 $R9 "-" ">"
  ${If} $0 != ""
    IntOp $4 $0 + 1
    StrCpy $1 $R9 "" $4
    StrCpy $R9 $R9 $0
  ${EndIf}

  StrCpy $2 ""
  ${StrLoc} $0 $R8 "-" ">"
  ${If} $0 != ""
    IntOp $4 $0 + 1
    StrCpy $2 $R8 "" $4
    StrCpy $R8 $R8 $0
  ${EndIf}

  ; Compare core M.m.p numerically
  ${VersionCompare} "$R9" "$R8" $3
  ${If} $3 = 1
    StrCpy $R9 1
  ${ElseIf} $3 = 2
    StrCpy $R9 -1
  ${Else}
    ; Core versions equal; check pre-release (no pre-release > has pre-release)
    ${If} $1 == ""
    ${AndIf} $2 == ""
      StrCpy $R9 0
    ${ElseIf} $1 == ""
    ${AndIf} $2 != ""
      StrCpy $R9 1
    ${ElseIf} $1 != ""
    ${AndIf} $2 == ""
      StrCpy $R9 -1
    ${ElseIf} $1 == $2
      StrCpy $R9 0
    ${Else}
      ; Both have pre-release tags; treat non-equal as newer-or-older via VersionCompare fallback
      ${VersionCompare} "$1" "$2" $3
      ${If} $3 = 2
        StrCpy $R9 -1
      ${Else}
        StrCpy $R9 $3
      ${EndIf}
    ${EndIf}
  ${EndIf}

  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  Pop $R8
  Exch $R9
FunctionEnd

; taskkill attempts (each re-checked after 500 ms) before unattended installs give up.
!define /ifndef APP_KILL_MAX_ATTEMPTS 10

!macro CheckIfAppIsRunning exeName productName
  Push "${exeName}"
  Call CheckIfAppIsRunningFn
!macroend

Function CheckIfAppIsRunningFn
  Exch $R9 ; exeName
  Push $0
  Push $1
  Push $2
  Push $3
  StrCpy $2 0 ; grace polls before the first taskkill (passive/silent/update)
  StrCpy $3 0 ; taskkill attempts, each followed by a re-check of the process list

  loop:
    nsExec::ExecToStack 'cmd.exe /c tasklist /FI "IMAGENAME eq $R9" /NH'
    Pop $0
    Pop $1
    ${StrLoc} $0 $1 "$R9" ">"
    ${If} $0 != ""
      ${If} $PassiveMode = 1
      ${OrIf} ${Silent}
      ${OrIf} $UpdateMode = 1
        ; Give self-update caller a brief moment to exit cleanly before terminating.
        ${If} $2 < 4
          IntOp $2 $2 + 1
          Sleep 400
          Goto loop
        ${EndIf}
        ${If} $3 >= ${APP_KILL_MAX_ATTEMPTS}
          MessageBox MB_OK|MB_ICONSTOP "$(appCloseFailed)" /SD IDOK
          Abort
        ${EndIf}
        IntOp $3 $3 + 1
        nsExec::ExecToLog 'taskkill /F /IM "$R9"'
        Sleep 500
        Goto loop
      ${Else}
        MessageBox MB_YESNO|MB_ICONEXCLAMATION "$(appRunningClose)" IDYES kill_running
        Abort
        kill_running:
        nsExec::ExecToLog 'taskkill /F /IM "$R9"'
        Sleep 500
        Goto loop
      ${EndIf}
    ${EndIf}

  Pop $3
  Pop $2
  Pop $1
  Pop $0
  Pop $R9
FunctionEnd

!macro un_CheckIfAppIsRunning exeName productName
  Push "${exeName}"
  Call un.CheckIfAppIsRunningFn
!macroend

Function un.CheckIfAppIsRunningFn
  Exch $R9 ; exeName
  Push $0
  Push $1
  Push $2
  Push $3
  StrCpy $2 0 ; grace polls before the first taskkill (passive/silent/update)
  StrCpy $3 0 ; taskkill attempts, each followed by a re-check of the process list

  loop:
    nsExec::ExecToStack 'cmd.exe /c tasklist /FI "IMAGENAME eq $R9" /NH'
    Pop $0
    Pop $1
    ${UnStrLoc} $0 $1 "$R9" ">"
    ${If} $0 != ""
      ${If} $PassiveMode = 1
      ${OrIf} ${Silent}
      ${OrIf} $UpdateMode = 1
        ; Give self-update caller a brief moment to exit cleanly before terminating.
        ${If} $2 < 4
          IntOp $2 $2 + 1
          Sleep 400
          Goto loop
        ${EndIf}
        ${If} $3 >= ${APP_KILL_MAX_ATTEMPTS}
          MessageBox MB_OK|MB_ICONSTOP "$(appCloseFailed)" /SD IDOK
          Abort
        ${EndIf}
        IntOp $3 $3 + 1
        nsExec::ExecToLog 'taskkill /F /IM "$R9"'
        Sleep 500
        Goto loop
      ${Else}
        MessageBox MB_YESNO|MB_ICONEXCLAMATION "$(appRunningClose)" IDYES kill_running
        Abort
        kill_running:
        nsExec::ExecToLog 'taskkill /F /IM "$R9"'
        Sleep 500
        Goto loop
      ${EndIf}
    ${EndIf}

  Pop $3
  Pop $2
  Pop $1
  Pop $0
  Pop $R9
FunctionEnd
