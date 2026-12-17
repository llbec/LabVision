@echo off
cd /d "%~dp0"
lab-vision.exe --check-ai
set "rc=%errorlevel%"
echo Exit code: %rc%
if not "%rc%"=="0" echo See RUN.md for troubleshooting.
pause
exit /b %rc%
