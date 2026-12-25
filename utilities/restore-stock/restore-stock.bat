@echo off
setlocal EnableExtensions EnableDelayedExpansion

rem restore-stock.bat - restore the stock Rigol DM858 boot loader (Windows).
rem
rem Use this when OpenDM858 was installed but "Starts with -> Stock" does not bring the
rem stock firmware back. Writes the original stock loader to the eMMC user area (from
rem sector 16 on) and clears the recovery boot flag.
rem
rem DRY RUN by default - nothing is written until you pass --yes.
rem
rem Usage:
rem   restore-stock.bat root@<IP> [--key C:\path\id_ed25519_dm858] [--yes]
rem   restore-stock.bat --ssh root@<IP> [--key C:\path\id_ed25519_dm858] [--yes]
rem
rem Examples:
rem   restore-stock.bat root@192.168.50.147 --yes
rem
rem Needs: ssh.exe (built into Windows 10/11). The meter must be running OpenDM858.
rem The dm858-stock-loader.img file must be in the same folder as this .bat.
rem
rem This file must keep CRLF line endings: cmd.exe mis-parses a LF-only .bat (the for
rem blocks and variable captures come out garbled). Git keeps it as-is on purpose.

set "DIR=%~dp0"
if "%DIR:~-1%"=="\" set "DIR=%DIR:~0,-1%"
set "IMG=%DIR%\dm858-stock-loader.img"
set "TARGET="
set "KEY="
set "YES="
set "SSH_OPTS=-o StrictHostKeyChecking=accept-new -o ConnectTimeout=10 -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"

:parse
if "%~1"=="" goto done_parse
set "A1=%~1"
if /i "%A1%"=="--ssh"    (set "TARGET=%~2" & shift & shift & goto parse)
if /i "%A1%"=="--key"    (set "KEY=%~2" & shift & shift & goto parse)
if /i "%A1%"=="--image"  (set "IMG=%~2" & shift & shift & goto parse)
if /i "%A1%"=="--yes"    (set "YES=1" & shift & goto parse)
if /i "%A1%"=="-h"       goto usage
if /i "%A1%"=="--help"   goto usage
if "%A1:~0,1%"=="-" (
  echo error: unknown argument: %~1
  echo Run: restore-stock.bat --help
  exit /b 1
)
if "%TARGET%"=="" (set "TARGET=%~1" & shift & goto parse)
echo error: unexpected argument: %~1
exit /b 1
:done_parse

if "%TARGET%"=="" goto usage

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

echo == checking SSH connection to %TARGET% ...
ssh %SSH_OPTS% "%TARGET%" "echo ok" >nul 2>nul
if errorlevel 1 (
  echo error: cannot reach the meter over SSH. Check IP and that OpenDM858 is running.
  exit /b 1
)

rem detect the block device (the meter's busybox answers /dev/mmcblk0 or /dev/block/mmcblk0).
rem The answer goes through a temp file and set /p: a for /f capture of ssh output comes back
rem empty on some Windows shells (the FOR parser mangles the quoted remote command).
set "DEVFILE=%TEMP%\opendm858-dev.txt"
ssh %SSH_OPTS% "%TARGET%" "test -b /dev/mmcblk0 && echo /dev/mmcblk0 || echo /dev/block/mmcblk0" > "%DEVFILE%" 2>nul
set "DEVRAW="
set /p DEVRAW=<"%DEVFILE%"
set "DEV=%DEVRAW%"
set "DEV=%DEV: =%"
if /i not "%DEV%"=="/dev/mmcblk0" if /i not "%DEV%"=="/dev/block/mmcblk0" goto no_dev
set "P6=%DEV%p6"
set "P9=%DEV%p9"

echo == device: %DEV%  (p6=%P6%  p9=%P9%)
echo.
echo == current state (read-only):
ssh %SSH_OPTS% "%TARGET%" "echo -n '  loader@8192: '; dd if=%DEV% bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
ssh %SSH_OPTS% "%TARGET%" "echo -n '  p6 magic:    '; dd if=%P6% bs=1 count=8 2>/dev/null; echo"
ssh %SSH_OPTS% "%TARGET%" "echo -n '  p9 head:     '; dd if=%P9% bs=1 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
echo.
echo This will:
echo   1^) write the STOCK loader to %DEV%  (sectors 16-8191; boot0 is at sector 16^)
echo   2^) restore p6 boot magic to ANDROID!  (so the stock loader boots the stock system^)
echo   3^) clear the boot-recovery flag in p9 (misc^)
echo   4^) sync
echo.
echo It will NOT touch: partition table, stock system, calibration (/rigol/data, p15^), or the OpenDM858 image in p10.
echo Afterwards: COLD power cycle the meter (power off, wait 10 s, power on^) - not a warm reboot.
echo.

if not "%YES%"=="1" (
  echo == DRY RUN - no changes made. Re-run with --yes to apply.
  exit /b 0
)

set "RIMG=/tmp/dm858-stock-loader.img"
echo == copying loader image to the device ...
rem the meter's dropbear has no scp/sftp of its own (and a modern scp asks for the sftp
rem subsystem first), so push the file through the shell instead: busybox cat is there
ssh %SSH_OPTS% "%TARGET%" "cat > %RIMG%" < "%IMG%"
if errorlevel 1 (
  echo error: failed to copy image to device
  exit /b 1
)

echo == verifying copy on device ...
set "SZFILE=%TEMP%\opendm858-sz.txt"
ssh %SSH_OPTS% "%TARGET%" "wc -c < %RIMG%" > "%SZFILE%" 2>nul
set "RSZ="
set /p RSZ=<"%SZFILE%"
set "RSZ=%RSZ: =%"
rem no parens inside an if-block here: an unescaped ")" in echo text ends the block early
if "%RSZ%"=="4194304" goto size_ok
echo error: copy size mismatch on device: "%RSZ%" (expected 4194304)
exit /b 1
:size_ok

rem from sector 16 on: before it the image holds the partition table of the meter it was read from
echo == writing stock loader to %DEV% (sectors 16-8191^) ...
ssh %SSH_OPTS% "%TARGET%" "dd if=%RIMG% of=%DEV% bs=512 skip=16 seek=16 count=8176 conv=notrunc && sync"
if errorlevel 1 (
  echo error: writing loader failed
  exit /b 1
)

echo == restoring p6 magic to ANDROID! ...
ssh %SSH_OPTS% "%TARGET%" "printf 'ANDROID!' | dd of=%P6% bs=1 seek=0 count=8 conv=notrunc"
if errorlevel 1 (
  echo error: writing p6 magic failed
  exit /b 1
)

echo == clearing misc (p9^) boot-recovery flag ...
ssh %SSH_OPTS% "%TARGET%" "dd if=/dev/zero of=%P9% bs=512 seek=0 count=1 conv=notrunc; dd if=/dev/zero of=%P9% bs=512 seek=32 count=1 conv=notrunc; sync"

echo == verifying ...
ssh %SSH_OPTS% "%TARGET%" "echo -n '  loader@8192: '; dd if=%DEV% bs=1 skip=8192 count=16 2>/dev/null | od -An -tx1 | tr -s ' \n' ' '; echo"
ssh %SSH_OPTS% "%TARGET%" "echo -n '  p6 magic:    '; dd if=%P6% bs=1 count=8 2>/dev/null; echo"
echo.
echo == done. Now COLD power cycle the meter (power off, wait ~10 s, power on^).
echo == It should boot the stock Rigol firmware. OpenDM858 remains in p10 (recovery slot p10).
exit /b 0

:no_dev
echo error: cannot find mmcblk0 on the device
echo The meter answered: "%DEVRAW%"
echo Device nodes on the meter:
ssh %SSH_OPTS% "%TARGET%" "ls -l /dev/mmcblk0 /dev/block/mmcblk0 2>/dev/null; echo ---; cat /proc/partitions 2>/dev/null"
exit /b 1

:usage
echo.
echo Restore stock Rigol DM858 boot loader (Windows, over SSH)
echo.
echo Usage:
echo   restore-stock.bat root@^<IP^> [--key C:\path\to\key] [--yes]
echo.
echo Examples:
echo   restore-stock.bat root@192.168.50.147 --yes
echo   restore-stock.bat root@192.168.50.147 --key C:\Users\me\.ssh\id_ed25519_dm858 --yes
echo.
echo The meter must be running OpenDM858 (SSH). ssh.exe is built into Windows 10/11.
echo The dm858-stock-loader.img file must be in the same folder as this .bat.
echo DRY RUN by default - nothing is written until you pass --yes.
echo.
exit /b 1
