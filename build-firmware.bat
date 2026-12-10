@echo off
rem build-firmware.bat - builds the OpenDM858 firmware for the DM858 on Windows:
rem   1. the meter app for the DM858 (ARM, static; Rust's own linker, no extra toolchain)
rem   2. the build tools in WSL (Ubuntu): installed on the first run as root (no password needed)
rem   3. the kernel, the initramfs and the boot image, in WSL
rem Result: firmware\opendm858-update.img (+ emmc-install.sh, VERSION.txt).
rem   build-firmware.bat            the kernel is built on the first run, reused afterwards
rem   build-firmware.bat --kernel   rebuild the kernel too
rem Needs Rust (https://rustup.rs) and WSL with Ubuntu (wsl --install -d Ubuntu).
setlocal
cd /d "%~dp0" || exit /b 1

where cargo >nul 2>nul || (echo build-firmware: cargo not found - install Rust from https://rustup.rs & exit /b 1)
where wsl >nul 2>nul || (echo build-firmware: WSL not found - install it with: wsl --install -d Ubuntu & exit /b 1)

echo === [1/3] the meter app for the DM858 (ARMv7, static)
pushd meter
rustup target add armv7-unknown-linux-musleabihf >nul 2>nul
set CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
rem musl keeps dlopen in libc.a; the font library still asks for -ldl: an empty libdl.a answers it
set CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS=-L native=%~dp0tools\dm858\musl-stub
cargo build --release --target armv7-unknown-linux-musleabihf
if errorlevel 1 (
    popd
    echo build-firmware: the meter app did not build
    exit /b 1
)
popd

echo === [2/3] the build tools in WSL
wsl -u root --cd "%~dp0." -- sh kernel/sunxi/setup-wsl.sh
if errorlevel 1 (
    echo build-firmware: installing the WSL build tools failed
    exit /b 1
)

echo === [3/3] kernel, initramfs and the firmware image
wsl --cd "%~dp0." -- sh tools/dm858/build-firmware.sh %*
if errorlevel 1 (
    echo build-firmware: the firmware did not build
    exit /b 1
)
echo.
echo Firmware: %CD%\firmware\opendm858-update.img
echo Next: dm858-backup.bat, then dm858-install.bat
exit /b 0
