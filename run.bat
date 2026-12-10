@echo off
rem run.bat - starts the OpenDM858 PC preview: the meter screen and its front panel in a window,
rem on the simulated front end. Builds it first when it is not built yet.
rem   run.bat                          DCV, 100 mV simulated input
rem   run.bat --function ACV --input 2.5
rem Mouse: click = tap, drag the chart = scroll back, wheel on the chart = zoom, double click = live.
rem Keys: arrows, Enter = OK, Esc = BACK, Tab = SHIFT, F1 HELP, F2 SAVE, F12 screenshot (more in the console).
rem Settings are kept in meter\opendm858-state.txt, saves (CSV, PNG) go to meter\saves.
setlocal
set EXE=%~dp0meter\target\release\opendm858.exe
if not exist "%EXE%" (
    call "%~dp0build.bat" || exit /b 1
)
cd /d "%~dp0meter"
if not defined OPEN_DM_STATE_PATH set OPEN_DM_STATE_PATH=%CD%\opendm858-state.txt
"%EXE%" --window %*
if errorlevel 1 (
    echo.
    echo The preview ended with an error. If it crashed, the details are in %CD%\opendm858-crash.txt
    pause
)
