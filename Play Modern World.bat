@echo off
rem Autbot Engine: one present-day world, with three cities and five towns joined by highways and a railway.
rem Double-click to play. scenes\modern_world.json says what to build; that takes many minutes, so a ready-built copy
rem (scenes\modern_world_built.json, made with "save scenes/modern_world_built.json" on the console) is opened when it is there.
cd /d "%~dp0"
set "WORLD=scenes\modern_world.json"
if exist "scenes\modern_world_built.json" set "WORLD=scenes\modern_world_built.json"
call "%~dp0Play Autbot.bat" --scene %WORLD% %*
