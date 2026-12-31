!ifndef MUELLE_PRIVACY_PAGE_INCLUDED
!define MUELLE_PRIVACY_PAGE_INCLUDED
!include nsDialogs.nsh

LangString MuellePrivacyTitle 1033 "Privacy"
LangString MuellePrivacyTitle 1034 "Privacidad"
LangString MuellePrivacyTitle 1036 "Confidentialité"
LangString MuellePrivacySubtitle 1033 "Optional connections and your preferences"
LangString MuellePrivacySubtitle 1034 "Conexiones opcionales y tus preferencias"
LangString MuellePrivacySubtitle 1036 "Connexions facultatives et préférences"
LangString MuellePrivacyBody 1033 "Muelle has no analytics or telemetry.$\r$\n$\r$\nSelected wallpapers download from GitHub, which sees your IP.$\r$\n$\r$\nPreferences and caches stay on your PC."
LangString MuellePrivacyBody 1034 "Muelle no tiene analítica ni telemetría.$\r$\n$\r$\nLos fondos elegidos se descargan de GitHub, que recibe tu IP.$\r$\n$\r$\nAjustes y cachés quedan en tu PC."
LangString MuellePrivacyBody 1036 "Muelle n'a ni analyse ni télémétrie.$\r$\n$\r$\nLes fonds choisis viennent de GitHub, qui voit votre IP.$\r$\n$\r$\nRéglages et caches restent sur votre PC."
LangString MuellePrivacyLink 1033 "Full privacy policy and service policies"
LangString MuellePrivacyLink 1034 "Política completa y políticas de los servicios"
LangString MuellePrivacyLink 1036 "Politique complète et politiques des services"

Function MuellePrivacyPage
  IfSilent 0 +2
    Abort
  ${If} $PassiveMode = 1
  ${OrIf} $UpdateMode = 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "$(MuellePrivacyTitle)" "$(MuellePrivacySubtitle)"
  nsDialogs::Create 1018
  Pop $R0
  ${If} $R0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 0 100% 58% "$(MuellePrivacyBody)"
  Pop $R0
  ${NSD_CreateLink} 0 62% 100% 8% "$(MuellePrivacyLink)"
  Pop $R0
  ${NSD_OnClick} $R0 MuelleOpenPrivacyPolicy
  nsDialogs::Show
FunctionEnd

Function MuellePrivacyLeave
FunctionEnd

Function MuelleOpenPrivacyPolicy
  Pop $R0
  ExecShell "open" "https://muelle.crafter.run/privacy"
FunctionEnd
!endif
