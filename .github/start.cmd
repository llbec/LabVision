@echo off
cd /d "%~dp0"
lab-vision.exe
if errorlevel 1 pause
