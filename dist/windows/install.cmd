@echo off
rem Installs xara for the current user. In the ready-built zip it copies the programs;
rem in the source it builds them first (needs Rust). Runs install.ps1 next to this file.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
if errorlevel 1 (
  echo.
  echo install failed
  pause
  exit /b 1
)
echo.
pause
