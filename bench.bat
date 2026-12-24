@echo off
cd /d "%~dp0"
set "EXE=.\autbot.exe"
if exist "target\release\autbot.exe" set "EXE=target\release\autbot.exe"
if not exist "%EXE%" (
  echo autbot.exe was not found. Run "Play Autbot.bat" once to build it.
  pause
  exit /b 1
)
echo === high preset, 2560x1440 ===
"%EXE%" bench --preset high --size 2560x1440 --frames 900
echo === ultra preset, 2560x1440 ===
"%EXE%" bench --preset ultra --size 2560x1440 --frames 900
pause
