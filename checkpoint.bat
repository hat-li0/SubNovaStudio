@echo off
chcp 65001 >nul
cd /d "%~dp0"
set /p "msg=Commit message (اضغط Enter لحفظ سريع بالتاريخ): "
if not "%msg%"=="" goto commit
for /f "delims=" %%i in ('powershell -NoProfile -Command "Get-Date -Format yyyy-MM-dd_HH:mm"') do set "msg=checkpoint: %%i"
:commit
git add -A
git commit -m "%msg%"
pause