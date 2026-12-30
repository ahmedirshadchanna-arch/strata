; Generated menu entries. They appear under "Show more options" on Windows 11.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\*\shell\StrataCompress" "" "Compress with Strata…"
  WriteRegStr HKCU "Software\Classes\*\shell\StrataCompress" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\*\shell\StrataCompress\command" "" '"$INSTDIR\strata-app.exe" --compress "%1"'
  WriteRegStr HKCU "Software\Classes\*\shell\StrataEncrypt" "" "Compress and encrypt with Strata…"
  WriteRegStr HKCU "Software\Classes\*\shell\StrataEncrypt" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\*\shell\StrataEncrypt\command" "" '"$INSTDIR\strata-app.exe" --compress-encrypted "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataCompress" "" "Compress with Strata…"
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataCompress" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataCompress\command" "" '"$INSTDIR\strata-app.exe" --compress "%1"'
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataEncrypt" "" "Compress and encrypt with Strata…"
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataEncrypt" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\Directory\shell\StrataEncrypt\command" "" '"$INSTDIR\strata-app.exe" --compress-encrypted "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataHere" "" "Extract here (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataHere" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataHere\command" "" '"$INSTDIR\strata-app.exe" --extract-here "%1"'
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataFolder" "" "Extract to folder (Strata)"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataFolder" "Icon" "$INSTDIR\strata-app.exe,0"
  WriteRegStr HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataFolder\command" "" '"$INSTDIR\strata-app.exe" --extract-to-folder "%1"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegKey HKCU "Software\Classes\*\shell\StrataCompress"
  DeleteRegKey HKCU "Software\Classes\*\shell\StrataEncrypt"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\StrataCompress"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\StrataEncrypt"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.strata\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zip\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.7z\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.rar\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tar\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.zst\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.gz\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.xz\shell\StrataFolder"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataHere"
  DeleteRegKey HKCU "Software\Classes\SystemFileAssociations\.tgz\shell\StrataFolder"
!macroend
