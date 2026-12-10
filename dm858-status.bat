@echo off
rem dm858-status.bat - which system the DM858 runs and what its recovery slot holds.
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" status %*
set RC=%ERRORLEVEL%
pause
exit /b %RC%
