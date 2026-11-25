@echo off
rem Removes xara for the current user (keeps your settings). Runs uninstall.ps1 next to this file.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" %*
if errorlevel 1 (
  echo.
  echo uninstall failed
  pause
  exit /b 1
)
echo.
pause
