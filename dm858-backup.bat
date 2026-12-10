@echo off
rem dm858-backup.bat - a complete, checksum-verified backup of the DM858 (read only).
rem   dm858-backup.bat                   everything needed to restore the meter (about 2 GiB)
rem   dm858-backup.bat -IncludeUserData  also data, cache, logs and the UDISK volume (about 28 GiB)
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" backup %*
set RC=%ERRORLEVEL%
pause
exit /b %RC%
