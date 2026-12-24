@echo off
rem Autbot Engine launcher. Double-click to play.
rem Anything you add after the file name is passed to the engine, for example:
rem     "Play Autbot.bat" --preset ultra --windowed --size 1920x1080
setlocal
cd /d "%~dp0"
title Autbot Engine

set "EXE="
if exist "target\release\autbot.exe" set "EXE=target\release\autbot.exe"
if not defined EXE if exist "autbot.exe" set "EXE=.\autbot.exe"
if defined EXE goto run

echo Autbot has not been built yet.
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if errorlevel 1 goto nocargo
echo Building it now. The first build takes a few minutes...
echo.
cargo build --release
if errorlevel 1 goto buildfailed
set "EXE=target\release\autbot.exe"
if exist "%EXE%" goto run
goto buildfailed

:run
rem First run: fullscreen, quality picked from the graphics card.
rem After that the choices you make in the Esc menu are kept in autbot_settings.json.
set "FIRST="
if not exist "autbot_settings.json" set "FIRST=--preset auto --fullscreen"
set "SCENE="
rem The start world: every biome in equal patches, with a town of each style near the spawn.
if exist "scenes\vertical_slice.json" set "SCENE=--scene scenes\vertical_slice.json"
if exist "scenes\showcase.json" set "SCENE=--scene scenes\showcase.json"

echo Starting Autbot Engine (%EXE%)
echo   F1 or H = controls    Esc = menu    ` or T = console
echo.
"%EXE%" play %SCENE% %FIRST% %*
rem (a crash ends with a negative code, which "if errorlevel 1" does not see)
if not "%errorlevel%"=="0" goto failed
exit /b 0

:failed
echo.
echo ------------------------------------------------------------
echo Autbot stopped with an error (code %errorlevel%). The message above says why.
echo.
echo Things to try:
echo   - Update your graphics driver. Autbot needs Vulkan or DirectX 12.
echo   - Start in a window at lower quality:
echo         "Play Autbot.bat" --windowed --preset low --size 1280x720
echo   - Delete autbot_settings.json to go back to the default settings.
if exist "autbot_crash.log" echo   - Details of the last crash are in autbot_crash.log
echo ------------------------------------------------------------
pause
exit /b 1

:nocargo
echo.
echo There is no autbot.exe here and the Rust build tools are not installed.
echo Either put a prebuilt autbot.exe next to this file, or install Rust from
echo https://rustup.rs and run this file again.
pause
exit /b 1

:buildfailed
echo.
echo The build failed. The errors are above.
echo If they mention "link.exe" or "MSVC", install the Visual Studio Build Tools
echo with the "Desktop development with C++" workload, then run this file again.
pause
exit /b 1
