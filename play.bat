@echo off
rem Autbot Engine - 80 km forest vertical slice
cd /d "%~dp0"
autbot.exe --scene scenes\vertical_slice.json --preset high --size 2560x1440 %*
