@echo off
rem Double-click: runs the check by itself.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0run.ps1" %*
pause
