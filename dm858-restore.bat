@echo off
rem dm858-restore.bat - writes partitions back from the newest backup of this meter, verified.
rem   dm858-restore.bat                          the recovery slot p10 (removes OpenDM858)
rem   dm858-restore.bat -Partitions misc,boot    others: recovery, misc, boot, env, loader
rem   -From DIR                                  a particular backup folder
rem The meter address: -Ip 192.168.178.41 (default). Everything else: tools\dm858\dm858.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\dm858\dm858.ps1" restore %*
set RC=%ERRORLEVEL%
pause
exit /b %RC%
