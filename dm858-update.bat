@echo off
rem dm858-update.bat - puts firmware\opendm858-update.img on the DM858, from whichever system it runs:
rem the Rigol software over adb (like dm858-install.bat), OpenDM858 over its web page (http://IP/update).
rem   dm858-update.bat          update, ask once
rem   dm858-update.bat -Boot    update, then restart into the new version
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" update %*
set RC=%ERRORLEVEL%
pause
exit /b %RC%
