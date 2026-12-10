@echo off
rem build.bat - builds the OpenDM858 PC preview for Windows (the meter UI in a window).
rem   build.bat          release build: meter\target\release\opendm858.exe
rem   build.bat debug    debug build:   meter\target\debug\opendm858.exe
rem Needs Rust (https://rustup.rs); rust-toolchain.toml pins the compiler, rustup fetches it on first use.
setlocal
cd /d "%~dp0meter" || exit /b 1

where cargo >nul 2>nul
if errorlevel 1 (
    echo build.bat: cargo not found - install Rust from https://rustup.rs and open a new terminal
    exit /b 1
)

tasklist /FI "IMAGENAME eq opendm858.exe" 2>nul | find /i "opendm858.exe" >nul
if not errorlevel 1 (
    echo build.bat: the preview is still running - close its window first, Windows locks the .exe
    exit /b 1
)

set PROFILE=--release
set OUT=release
if /i "%~1"=="debug" (
    set PROFILE=
    set OUT=debug
)

echo Building the OpenDM858 PC preview (%OUT%)...
cargo build %PROFILE% --features desktop
if errorlevel 1 (
    echo build.bat: the build failed
    exit /b 1
)
echo.
echo Built: %CD%\target\%OUT%\opendm858.exe
echo Start it with run.bat
exit /b 0
