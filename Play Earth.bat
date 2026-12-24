@echo off
rem Autbot Engine: the Earth at its real size, with ten major cities. Double-click to play.
rem Console (` or T): "cities" lists them, "city tokyo" takes you there and builds it.
cd /d "%~dp0"
call "%~dp0Play Autbot.bat" --scene scenes\earth.json %*
