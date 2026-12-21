@echo off
setlocal
title Rebuild SubNova Studio 2.0
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0rebuild.ps1" -Pause %*
exit /b %ERRORLEVEL%
