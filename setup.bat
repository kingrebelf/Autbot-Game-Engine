@echo off
rem Autbot Engine - setup check. Installs nothing; see install.ps1.
rem   setup.bat          check that everything needed is present
rem   setup.bat -Build   check, then build from source after you confirm
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
echo.
pause
