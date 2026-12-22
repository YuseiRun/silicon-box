@echo off
REM Convenience wrapper for build-windows.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-windows.ps1"
exit /b %ERRORLEVEL%
