@echo off
rem Builds the ready-built Windows zip (target\dist\xara-VERSION-windows-x64.zip).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0package_windows.ps1" %*
if errorlevel 1 (
  echo.
  echo packaging failed
  exit /b 1
)
