@echo off
cd /d "%~dp0"
echo === high preset, 2560x1440 ===
autbot.exe bench --preset high --size 2560x1440 --frames 900
echo === ultra preset, 2560x1440 ===
autbot.exe bench --preset ultra --size 2560x1440 --frames 900
pause
