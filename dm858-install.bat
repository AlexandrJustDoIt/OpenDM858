@echo off
rem dm858-install.bat - installs firmware\opendm858-update.img into the recovery slot p10 ONLY.
rem The Rigol software stays and keeps booting. Needs a backup (dm858-backup.bat) of this meter.
rem   dm858-install.bat          install, ask once
rem   dm858-install.bat -Boot    install, then start OpenDM858
rem   -Network stock|dhcp|keep   OpenDM858's network: like the stock (default), DHCP, or untouched
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" install %*
set RC=%ERRORLEVEL%
pause
exit /b %RC%
