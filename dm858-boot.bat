@echo off
rem dm858-boot.bat opendm858 | stock - switch the system the DM858 boots.
rem   dm858-boot.bat opendm858   from the Rigol software: reboot into OpenDM858 (adb)
rem   dm858-boot.bat stock       from OpenDM858: back to the Rigol software (ssh, user root, empty password)
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
setlocal
set WHAT=%~1
if /i "%WHAT%"=="opendm858" (set CMD=boot-opendm858) else if /i "%WHAT%"=="stock" (set CMD=boot-stock) else (echo usage: dm858-boot.bat opendm858^|stock & exit /b 1)
shift
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" %CMD% %1 %2 %3 %4 %5 %6
set RC=%ERRORLEVEL%
pause
exit /b %RC%
