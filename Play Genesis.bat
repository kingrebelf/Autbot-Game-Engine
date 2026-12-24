@echo off
rem Autbot Engine: a planet made from its seed by plates, rain and rivers. Double-click to play.
rem Console (` or T): "planet report" describes it, "planet find harbour" finds places, "planet simulate 7" makes another.
cd /d "%~dp0"
call "%~dp0Play Autbot.bat" --scene scenes\genesis.json %*
