@echo off
setlocal EnableExtensions EnableDelayedExpansion

rem restore-stock.bat - restore the stock Rigol DM858 boot loader (Windows).
rem
rem Use this when OpenDM858 was installed but "Boot Default -> Stock" does not bring the
rem stock firmware back. Writes the original stock loader to the eMMC user area (first
rem 4 MiB, sector 16) and clears the recovery boot flag.
rem
rem DRY RUN by default - nothing is written until you pass --yes.
rem
rem Usage:
rem   restore-stock.bat --adb [--serial <id>] [--yes]
rem   restore-stock.bat --ssh root@<IP> [--key C:\path\id_ed25519_dm858] [--yes]
rem
rem Examples:
rem   restore-stock.bat --adb --yes
rem   restore-stock.bat --ssh root@192.168.50.147 --yes
rem
rem Needs: adb.exe (for --adb) or ssh.exe/scp.exe (for --ssh, built into Windows 10+).
rem The dm858-stock-loader.img file must be in the same folder as this .bat.

set "DIR=%~dp0"
if "%DIR:~-1%"=="\" set "DIR=%DIR:~0,-1%"
set "IMG=%DIR%\dm858-stock-loader.img"
set "MODE="
set "TARGET="
set "SERIAL="
set "KEY="
set "YES="
set "SSH_OPTS=-o StrictHostKeyChecking=accept-new -o ConnectTimeout=10 -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"

:parse
if "%~1"=="" goto done_parse
if /i "%~1"=="--adb"    (set "MODE=adb" & shift & goto parse)
if /i "%~1"=="--ssh"    (set "MODE=ssh" & set "TARGET=%~2" & shift & shift & goto parse)
if /i "%~1"=="--serial" (set "SERIAL=%~2" & shift & shift & goto parse)
if /i "%~1"=="--key"    (set "KEY=%~2" & shift & shift & goto parse)
if /i "%~1"=="--image"  (set "IMG=%~2" & shift & shift & goto parse)
if /i "%~1"=="--yes"    (set "YES=1" & shift & goto parse)
if /i "%~1"=="-h"       goto usage
if /i "%~1"=="--help"   goto usage
echo error: unknown argument: %~1
echo Run: restore-stock.bat --help
exit /b 1
:done_parse

if "%MODE%"=="" goto usage
if "%MODE%"=="ssh" if "%TARGET%"=="" (
  echo error: --ssh needs a target, e.g. --ssh root@192.168.50.147
  exit /b 1
)

if not exist "%IMG%" (
  echo error: stock loader image not found: %IMG%
  exit /b 1
)

echo == checking image: %IMG%
powershell -NoProfile -ExecutionPolicy Bypass -Command ^
  "$p='%IMG%'; $b=[System.IO.File]::ReadAllBytes($p); " ^
  "if($b.Length -ne 4194304){ Write-Error ('bad image size: ' + $b.Length + ' bytes (expected 4194304)'); exit 1 }; " ^
  "$magic=[System.Text.Encoding]::ASCII.GetString($b,8196,8); " ^
  "if($magic -ne 'eGON.BT0'){ Write-Error ('bad image: eGON.BT0 magic not found at sector 16'); exit 2 }; " ^
  "$ver=[System.Text.Encoding]::ASCII.GetString($b,8236,3); " ^
  "if($ver -ne '4.0'){ Write-Error ('bad image: stock boot0 version 4.0 not found'); exit 3 }; " ^
  "Write-Output ('image OK: 4 MiB, stock eGON.BT0 boot0 v4.0')"
if errorlevel 1 exit /b 1

if not "%KEY%"=="" set "SSH_OPTS=%SSH_OPTS% -i "%KEY%" -o IdentitiesOnly=yes"

echo == checking connection (%MODE% %TARGET% %SERIAL%) ...
if "%MODE%"=="adb" (
  if not "%SERIAL%"=="" (
    adb -s "%SERIAL%" shell echo ok >nul 2>nul
  ) else (
    adb shell echo ok >nul 2>nul
  )
) else (
  ssh %SSH_OPTS% "%TARGET%" "echo ok" >nul 2>nul
)
if errorlevel 1 (
  echo error: cannot reach the device. Check IP/USB, adb/ssh, and that the meter is running.
  exit /b 1
)

rem detect device paths
set "DEV="
if "%MODE%"=="adb" (
  if not "%SERIAL%"=="" (
    for /f "usebackq delims=" %%D in (`adb -s "%SERIAL%" shell "if [ -b /dev/mmcblk0 ]; then echo /dev/mmcblk0; elif [ -b /dev/block/mmcblk0 ]; then echo /dev/block/mmcblk0; fi" 2^>nul`) do set "DEV=%%D"
  ) else (
    for /f "usebackq delims=" %%D in (`adb shell "if [ -b /dev/mmcblk0 ]; then echo /dev/mmcblk0; elif [ -b /dev/block/mmcblk0 ]; then echo /dev/block/mmcblk0; fi" 2^>nul`) do set "DEV=%%D"
  )
) else (
  for /f "usebackq delims=" %%D in (`ssh %SSH_OPTS% "%TARGET%" "if [ -b /dev/mmcblk0 ]; then echo /dev/mmcblk0; elif [ -b /dev/block/mmcblk0 ]; then echo /dev/block/mmcblk0; fi" 2^>nul`) do set "DEV=%%D"
)
rem trim CR
set "DEV=%DEV: =%"
for /f "tokens=1 delims= " %%A in ("%DEV%") do set "DEV=%%A"
if "%DEV%"=="" (
  echo error: cannot find mmcblk0 on the device
  exit /b 1
)
set "P6=%DEV%p6"
set "P9=%DEV%p9"
if "%DEV%"=="/dev/block/mmcblk0" (
  set "P6=/dev/block/mmcblk0p6"
  set "P9=/dev/block/mmcblk0p9"
)

echo == device: %DEV%  (p6=%P6%  p9=%P9%)
echo.
echo == current state (read-only):
call :rsh "echo -n '  loader@8192: '; dd if=%DEV% bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
call :rsh "echo -n '  p6 magic:    '; dd if=%P6% bs=1 count=8 2>/dev/null; echo"
call :rsh "echo -n '  p9 head:     '; dd if=%P9% bs=1 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
echo.
echo This will:
echo   1^) write the STOCK loader (4 MiB^) to %DEV%  (sector 0-8191, includes sector 16 boot0^)
echo   2^) restore p6 boot magic to ANDROID!  (so the stock loader boots the stock system^)
echo   3^) clear the boot-recovery flag in p9 (misc^)
echo   4^) sync
echo.
echo It will NOT touch: stock system, calibration (/rigol/data, p15^), or the OpenDM858 image in p10.
echo Afterwards: COLD power cycle the meter (power off, wait 10 s, power on^) - not a warm reboot.
echo.

if not "%YES%"=="1" (
  echo == DRY RUN - no changes made. Re-run with --yes to apply.
  exit /b 0
)

set "RIMG=/tmp/dm858-stock-loader.img"
echo == copying loader image to the device ...
if "%MODE%"=="adb" (
  if not "%SERIAL%"=="" (
    adb -s "%SERIAL%" push "%IMG%" "%RIMG%"
  ) else (
    adb push "%IMG%" "%RIMG%"
  )
) else (
  scp %SSH_OPTS% "%IMG%" "%TARGET%:%RIMG%"
)
if errorlevel 1 (
  echo error: failed to copy image to device
  exit /b 1
)

echo == verifying copy on device ...
set "RSZ="
if "%MODE%"=="adb" (
  if not "%SERIAL%"=="" (
    for /f "usebackq delims=" %%S in (`adb -s "%SERIAL%" shell "wc -c < %RIMG%" 2^>nul`) do set "RSZ=%%S"
  ) else (
    for /f "usebackq delims=" %%S in (`adb shell "wc -c < %RIMG%" 2^>nul`) do set "RSZ=%%S"
  )
) else (
  for /f "usebackq delims=" %%S in (`ssh %SSH_OPTS% "%TARGET%" "wc -c < %RIMG%" 2^>nul`) do set "RSZ=%%S"
)
set "RSZ=%RSZ: =%"
for /f "tokens=1 delims= " %%A in ("%RSZ%") do set "RSZ=%%A"
if not "%RSZ%"=="4194304" (
  echo error: copy size mismatch on device: %RSZ%
  exit /b 1
)

echo == writing stock loader to %DEV% (first 4 MiB^) ...
call :rsh "dd if=%RIMG% of=%DEV% bs=1048576 count=4 conv=notrunc && sync"
if errorlevel 1 (
  echo error: writing loader failed
  exit /b 1
)

echo == restoring p6 magic to ANDROID! ...
call :rsh "printf 'ANDROID!' | dd of=%P6% bs=1 seek=0 count=8 conv=notrunc"
if errorlevel 1 (
  echo error: writing p6 magic failed
  exit /b 1
)

echo == clearing misc (p9^) boot-recovery flag ...
call :rsh "dd if=/dev/zero of=%P9% bs=512 seek=0 count=1 conv=notrunc; dd if=/dev/zero of=%P9% bs=512 seek=32 count=1 conv=notrunc; sync"

echo == verifying ...
call :rsh "echo -n '  loader@8192: '; dd if=%DEV% bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
call :rsh "echo -n '  p6 magic:    '; dd if=%P6% bs=1 count=8 2>/dev/null; echo"
echo.
echo == done. Now COLD power cycle the meter (power off, wait ~10 s, power on^).
echo == It should boot the stock Rigol firmware. OpenDM858 remains in p10 (adb reboot recovery).
exit /b 0

:rsh
if "%MODE%"=="adb" (
  if not "%SERIAL%"=="" (
    adb -s "%SERIAL%" shell %~1
  ) else (
    adb shell %~1
  )
) else (
  ssh %SSH_OPTS% "%TARGET%" %~1
)
exit /b %errorlevel%

:usage
echo.
echo Restore stock Rigol DM858 boot loader (Windows)
echo.
echo Usage:
echo   restore-stock.bat --adb [--serial ^<id^>] [--yes]
echo   restore-stock.bat --ssh root@^<IP^> [--key C:\path\to\key] [--yes]
echo.
echo Examples:
echo   restore-stock.bat --adb --yes
echo   restore-stock.bat --ssh root@192.168.50.147 --yes
echo.
echo The dm858-stock-loader.img file must be in the same folder as this .bat.
echo DRY RUN by default - nothing is written until you pass --yes.
echo.
exit /b 1
