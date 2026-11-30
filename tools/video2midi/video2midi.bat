@echo off
setlocal
title video2midi
where uv >nul 2>nul
if errorlevel 1 (
  echo First run: installing "uv" ^(a small Python launcher^), one time only...
  powershell -NoProfile -ExecutionPolicy ByPass -Command "irm https://astral.sh/uv/install.ps1 | iex"
  set "PATH=%USERPROFILE%\.local\bin;%PATH%"
)
if not "%~1"=="" goto withargs
echo.
echo Paste a YouTube link to a falling-notes piano tutorial and press Enter.
echo (Or drag a video file onto video2midi.bat instead.)
echo.
set /p "SRC=Link: "
uv run --python 3.12 "%~dp0video2midi.py" "%SRC%"
goto done
:withargs
uv run --python 3.12 "%~dp0video2midi.py" %*
:done
echo.
pause
