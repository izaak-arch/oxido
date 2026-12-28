; Uso: makensis -DVERSION=0.3.0 -DORIGEN=<carpeta con oxido.exe y WebView2Loader.dll> oxido.nsi
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!define CLAVE "Software\Microsoft\Windows\CurrentVersion\Uninstall\Oxido"

!define NAVEGADOR "Software\Clients\StartMenuInternet\Oxido"
!define TIPO "Software\Classes\OxidoHTML"

Name "Óxido"
OutFile "Instalar Oxido.exe"
; Solo para este usuario: no necesita permisos de administrador.
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Oxido"
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Óxido"
VIAddVersionKey "FileDescription" "Instalador de Óxido"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "..\icono.ico"
!define MUI_UNICON "..\icono.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "lateral.bmp"
!define MUI_WELCOMEPAGE_TITLE "Instalar Óxido"
!define MUI_WELCOMEPAGE_TEXT "Se instalará el navegador Óxido en tu cuenta de Windows, con accesos directos en el escritorio y en el menú Inicio.$\r$\n$\r$\nSi ya lo usabas, tus favoritos y sesiones se conservan."
!define MUI_FINISHPAGE_TITLE "Óxido está instalado"
!define MUI_FINISHPAGE_TEXT "Puedes abrirlo desde el escritorio o el menú Inicio."
!define MUI_FINISHPAGE_RUN "$INSTDIR\oxido.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Óxido ahora"
; Windows solo permite que el navegador predeterminado lo elija la persona: se le abre la pantalla.
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Elegirlo como navegador predeterminado"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION AbrirPredeterminados
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

; Windows no deja reemplazar un .exe abierto: pide cerrarlo antes de tocar nada.
!macro EsperarCierre
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\oxido.exe"
      ${Break}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\oxido.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    ; Al actualizar (/S) Óxido se está cerrando solo: se le dan hasta 20 segundos.
    ${If} ${Silent}
    ${AndIf} $1 < 40
      IntOp $1 $1 + 1
      Sleep 500
      ${Continue}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Óxido está abierto, quizás en segundo plano. Haz clic derecho en su icono junto al reloj, elige Salir de Óxido y pulsa Reintentar." /SD IDCANCEL IDRETRY +2
    Abort "Cancelado: Óxido seguía abierto."
  ${Loop}
!macroend

Function AbrirPredeterminados
  ExecShell "open" "ms-settings:defaultapps?registeredAppUser=Oxido"
FunctionEnd

; Avisa a Windows que cambiaron las asociaciones (SHCNE_ASSOCCHANGED).
!macro AvisarCambio
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

; Óxido llama al instalador con /S /REABRIR: al terminar, bien o mal, hay que volver a abrirlo.
Var Reabrir
Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/REABRIR" $1
  ${IfNot} ${Errors}
    StrCpy $Reabrir 1
  ${EndIf}
FunctionEnd
Function Volver
  ${If} $Reabrir == 1
    Exec '"$INSTDIR\oxido.exe"'
  ${EndIf}
FunctionEnd
Function .onInstSuccess
  Call Volver
FunctionEnd
Function .onInstFailed
  Call Volver
FunctionEnd

Section
  !insertmacro EsperarCierre
  SetOutPath "$INSTDIR"
  File "${ORIGEN}\oxido.exe"
  File "${ORIGEN}\WebView2Loader.dll"
  WriteUninstaller "$INSTDIR\desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Óxido.lnk" "$INSTDIR\oxido.exe"
  ${If} $Reabrir != 1 ; al actualizar no se repone un acceso que la persona haya borrado
    CreateShortcut "$DESKTOP\Óxido.lnk" "$INSTDIR\oxido.exe"
  ${EndIf}
  WriteRegStr HKCU "${CLAVE}" "DisplayName" "Óxido"
  WriteRegStr HKCU "${CLAVE}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${CLAVE}" "DisplayIcon" "$INSTDIR\oxido.exe"
  WriteRegStr HKCU "${CLAVE}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${CLAVE}" "UninstallString" '"$INSTDIR\desinstalar.exe"'
  WriteRegStr HKCU "${CLAVE}" "QuietUninstallString" '"$INSTDIR\desinstalar.exe" /S'
  WriteRegDWORD HKCU "${CLAVE}" "NoModify" 1
  WriteRegDWORD HKCU "${CLAVE}" "NoRepair" 1

  WriteRegStr HKCU "${TIPO}" "" "Documento de Óxido"
  WriteRegStr HKCU "${TIPO}" "URL Protocol" ""
  WriteRegStr HKCU "${TIPO}\DefaultIcon" "" "$INSTDIR\oxido.exe,0"
  WriteRegStr HKCU "${TIPO}\shell\open\command" "" '"$INSTDIR\oxido.exe" "%1"'
  WriteRegStr HKCU "${NAVEGADOR}" "" "Óxido"
  WriteRegStr HKCU "${NAVEGADOR}\DefaultIcon" "" "$INSTDIR\oxido.exe,0"
  WriteRegStr HKCU "${NAVEGADOR}\shell\open\command" "" '"$INSTDIR\oxido.exe"'
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities" "ApplicationName" "Óxido"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities" "ApplicationDescription" "Navegador web hecho en Rust"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities" "ApplicationIcon" "$INSTDIR\oxido.exe,0"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities\StartMenu" "StartMenuInternet" "Oxido"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities\URLAssociations" "http" "OxidoHTML"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities\URLAssociations" "https" "OxidoHTML"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities\FileAssociations" ".htm" "OxidoHTML"
  WriteRegStr HKCU "${NAVEGADOR}\Capabilities\FileAssociations" ".html" "OxidoHTML"
  WriteRegStr HKCU "Software\RegisteredApplications" "Oxido" "${NAVEGADOR}\Capabilities"
  !insertmacro AvisarCambio

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${CLAVE}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
  !insertmacro EsperarCierre
  Delete "$INSTDIR\oxido.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Óxido.lnk"
  Delete "$DESKTOP\Óxido.lnk"
  DeleteRegKey HKCU "${CLAVE}"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Oxido"
  DeleteRegKey HKCU "${NAVEGADOR}"
  DeleteRegKey HKCU "${TIPO}"
  !insertmacro AvisarCambio
  MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION "¿Borrar también tus favoritos y sesiones? No se pueden recuperar." /SD IDNO IDNO fin
  RMDir /r "$LOCALAPPDATA\Oxido"
  fin:
SectionEnd
