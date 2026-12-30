; #EXP-2808: ARC for Windows, one small installer. For the signed-in person
; (no administrator, no questions): the tray app, the runner it starts and the
; runner's service, then it opens ARC.
;   makensis -DVERSION=0.14.212 -DBIN=<dir with the three .exe and vc-runtime.ps1's .dll> -DOUT=<file> arc.nsi
; The runner is the one install.ps1 installs, in the same place: whichever
; came first, there is one. Not signed (Danny, 2026-12-16): SmartScreen warns.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user
Name "ARC"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Exponential CLI"
BrandingText " "
Icon "arc.ico"
UninstallIcon "arc.ico"
ShowInstDetails nevershow
ShowUninstDetails nevershow
AutoCloseWindow true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "ARC"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "ARC Setup"
VIAddVersionKey "CompanyName" "Exponential"
VIAddVersionKey "LegalCopyright" "Exponential"

!include "LogicLib.nsh"
!include "WordFunc.nsh"
!include "x64.nsh"

!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\ARC"

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
  ; One setup at a time: a second one (a double click twice) found the
  ; first one's ARC.exe open and stopped with a write error.
  System::Call 'kernel32::CreateMutex(p 0, i 0, t "ARC-Setup") p .r0 ?e'
  Pop $1
  ${If} $1 == 183
    Abort
  ${EndIf}
  ; Windows on ARM runs x64 programs itself.
  ${IfNot} ${RunningX64}
  ${AndIfNot} ${IsNativeARM64}
    MessageBox MB_ICONSTOP "ARC needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

; A running program can be renamed, not overwritten. Its new name begins with
; the old one: the service knows its own processes by their file.
!macro Place name
  ${If} ${FileExists} "$INSTDIR\${name}"
    GetTempFileName $1 "$INSTDIR"
    Delete "$1"
    StrLen $4 "$INSTDIR\"
    StrCpy $4 $1 "" $4
    Rename "$INSTDIR\${name}" "$INSTDIR\${name}.old-$4"
  ${EndIf}
  File "${BIN}\${name}"
!macroend

; Closes the tray app; its runner half ends with it.
!macro CloseTray
  nsExec::Exec 'taskkill /F /IM ARC.exe'
  Pop $0
  Sleep 1000
!macroend

; What the speech libraries need of Microsoft's: a new Windows doesn't have it.
!macro EachRuntimeFile do
  !insertmacro ${do} "msvcp140.dll"
  !insertmacro ${do} "vcruntime140.dll"
  !insertmacro ${do} "vcruntime140_1.dll"
  !insertmacro ${do} "vcomp140.dll"
!macroend
!macro IfMissing name
  ${IfNot} ${FileExists} "$INSTDIR\${name}"
    StrCpy $2 "2"
  ${EndIf}
!macroend
!macro Remove name
  Delete "$INSTDIR\${name}"
!macroend

Section "Install"
  SetOutPath "$INSTDIR"
  !insertmacro CloseTray
  Delete "$INSTDIR\*.old-*"

  ; The runner updates itself: never put an older one over it.
  StrCpy $2 "2"
  ${If} ${FileExists} "$INSTDIR\exponential.exe"
    nsExec::ExecToStack '"$INSTDIR\exponential.exe" version'
    Pop $0
    Pop $3
    ${WordFind} "$3" " " "-1" $3
    ${WordReplace} "$3" "$\r" "" "+" $3
    ${WordReplace} "$3" "$\n" "" "+" $3
    ${VersionCompare} "${VERSION}" "$3" $2
    ${If} $2 != "1"
      StrCpy $2 "0"
    ${EndIf}
  ${Else}
    ; It came with ARC, so it goes with ARC.
    WriteRegDWORD HKCU "${UNINSTALL}" "OwnsRunner" 1
  ${EndIf}
  ${If} $2 != "0"
    !insertmacro Place "exponential.exe"
    !insertmacro Place "exponential-service.exe"
  ${EndIf}
  ; With the runner, and beside a newer one that came without them. Always all
  ; four: they are of one version. Beside a newer runner that has all four they
  ; stay as they are, and beside one that ARC didn't bring they stay when ARC
  ; goes: `exponential uninstall` takes them.
  !insertmacro EachRuntimeFile IfMissing
  ${If} $2 != "0"
    !insertmacro EachRuntimeFile Place
  ${EndIf}
  !insertmacro Place "ARC.exe"

  WriteUninstaller "$INSTDIR\Uninstall ARC.exe"
  CreateShortCut "$SMPROGRAMS\ARC.lnk" "$INSTDIR\ARC.exe"
  WriteRegStr HKCU "${RUN}" "ARC" '"$INSTDIR\ARC.exe" --hidden'
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "ARC"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "Exponential"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\ARC.exe"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall ARC.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall ARC.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1

  ; A service that runs the old runner sees the new file and starts it.
  Exec '"$INSTDIR\ARC.exe"'
SectionEnd

Section "Uninstall"
  !insertmacro CloseTray
  ReadRegDWORD $0 HKCU "${UNINSTALL}" "OwnsRunner"
  ${If} $0 == 1
    ; Stops the service, then removes it and itself.
    nsExec::Exec '"$INSTDIR\exponential.exe" uninstall --yes'
    Pop $0
    Delete "$INSTDIR\exponential.exe"
    Delete "$INSTDIR\exponential-service.exe"
    !insertmacro EachRuntimeFile Remove
  ${EndIf}
  DeleteRegValue HKCU "${RUN}" "ARC"
  DeleteRegKey HKCU "${UNINSTALL}"
  Delete "$SMPROGRAMS\ARC.lnk"
  Delete "$INSTDIR\ARC.exe"
  Delete "$INSTDIR\*.old-*"
  Delete "$INSTDIR\Uninstall ARC.exe"
  RMDir "$INSTDIR"
SectionEnd
