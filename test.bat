@echo off
rem test.bat - runs the Rust tests of every crate and the UI test scripts of meter\tests
rem (their screenshots go to meter\target\test-shots).
setlocal
set FAILED=0
for %%c in (hal dmm render dmmd meter) do (
    echo === cargo test: %%c
    pushd "%~dp0%%c"
    cargo test --quiet
    if errorlevel 1 set FAILED=1
    popd
)
pushd "%~dp0meter"
if not exist target\test-shots mkdir target\test-shots
for %%t in (tests\*.txt) do (
    cargo run --quiet -- --script "%%t"
    if errorlevel 1 set FAILED=1
)
popd
if "%FAILED%"=="1" (
    echo test.bat: FAILED
    exit /b 1
)
echo test.bat: all tests passed
exit /b 0
