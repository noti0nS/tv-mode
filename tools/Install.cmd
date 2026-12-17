@echo off
rem Double-click this one. It runs Install.ps1, which Windows does not let you double-click.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Install.ps1" %*
if errorlevel 1 echo.& echo Nothing else was done. See the message above.
pause
