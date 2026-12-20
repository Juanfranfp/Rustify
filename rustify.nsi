Unicode true
!include "MUI2.nsh"

!define APPNAME "Rustify"
!define VERSION "1.3.1"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Rustify"

Name "${APPNAME}"
OutFile "RustifyInstalador.exe"
; Instalación por usuario (sin pedir permisos de administrador), como Spotify o Discord.
; Así yt-dlp se puede actualizar solo.
InstallDir "$LOCALAPPDATA\Programs\Rustify"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Rustify ${VERSION}"

VIProductVersion "1.3.0.0"
VIAddVersionKey "ProductName" "Rustify"
VIAddVersionKey "FileDescription" "Instalador de Rustify"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "Juanfran"
VIAddVersionKey "LegalCopyright" "Juanfran"

!define MUI_ICON "rustify.ico"
!define MUI_UNICON "rustify.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\Rustify.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Rustify ahora"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

; Al actualizar desde la propia app (modo silencioso /S) se vuelve a abrir Rustify al terminar.
Function .onInstSuccess
  IfSilent 0 +2
    Exec '"$INSTDIR\Rustify.exe"'
FunctionEnd

Section "Rustify" SecMain
  ; Cerrar Rustify si está abierto (al cerrarse, su mpv se cierra con él)
  nsExec::Exec 'taskkill /F /IM Rustify.exe'
  Sleep 1500
  Delete "$APPDATA\Rustify\desactivado.txt"
  Delete "$APPDATA\Rustify\modo_grafico.txt"
  SetOutPath "$INSTDIR"
  File "Rustify.exe"
  File "mpv.exe"
  File "yt-dlp.exe"
  File "rustify.ico"
  WriteUninstaller "$INSTDIR\Desinstalar.exe"

  CreateShortcut "$DESKTOP\Rustify.lnk" "$INSTDIR\Rustify.exe" "" "$INSTDIR\Rustify.exe" 0
  CreateDirectory "$SMPROGRAMS\Rustify"
  CreateShortcut "$SMPROGRAMS\Rustify\Rustify.lnk" "$INSTDIR\Rustify.exe" "" "$INSTDIR\Rustify.exe" 0
  CreateShortcut "$SMPROGRAMS\Rustify\Desinstalar Rustify.lnk" "$INSTDIR\Desinstalar.exe"

  ; Aparece en Configuración > Aplicaciones instaladas
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "Rustify"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "Juanfran"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\Rustify.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" 160000
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM Rustify.exe'
  Sleep 800
  Delete "$INSTDIR\Rustify.exe"
  Delete "$INSTDIR\mpv.exe"
  Delete "$INSTDIR\yt-dlp.exe"
  Delete "$INSTDIR\rustify.ico"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\Rustify.lnk"
  Delete "$SMPROGRAMS\Rustify\Rustify.lnk"
  Delete "$SMPROGRAMS\Rustify\Desinstalar Rustify.lnk"
  RMDir "$SMPROGRAMS\Rustify"
  DeleteRegKey HKCU "${UNINSTKEY}"
  MessageBox MB_YESNO|MB_ICONQUESTION "¿Borrar también tus playlists, Me gusta y ajustes?$\n$\n(Si dices que no, se conservan por si vuelves a instalar Rustify.)" /SD IDNO IDNO keep
    RMDir /r "$APPDATA\Rustify"
  keep:
SectionEnd
