@echo off
REM ===================================================================
REM  install.bat - install File Convert on this Windows machine
REM
REM  What it does, in order:
REM    1. checks Rust (MSVC), the C++ build tools and Windows' tar.exe
REM    2. downloads the pinned conversion engines into tools\  (~1.3 GB,
REM       SHA-256 verified, skipped when already present)
REM    3. builds target\release\fileconvert.exe
REM    4. adds "File Convert" to the Explorer right-click menu
REM    5. runs `doctor` on every engine
REM    6. converts three throw-away files to prove it works end to end
REM
REM  Current user only (HKCU), no admin rights. Safe to re-run.
REM  Switches:  /y  skip the confirmation     /nopause  do not wait at the end
REM  Removing it:  uninstall.bat
REM ===================================================================
setlocal EnableExtensions
title File Convert - installer
set "ROOT=%~dp0"
cd /d "%ROOT%"
set "EXE=%ROOT%target\release\fileconvert.exe"
set "ASSUME_YES="
set "NOPAUSE="
set "SMOKE="
set "WARNINGS=0"

:args
if "%~1"=="" goto :argsdone
if /i "%~1"=="/y" set "ASSUME_YES=1"
if /i "%~1"=="/nopause" set "NOPAUSE=1"
shift
goto :args
:argsdone

echo.
echo   ======================================================
echo     FILE CONVERT  -  right-click converter for Windows
echo   ======================================================
echo.
echo   This will, for the current user only:
echo     - download the conversion engines into tools\  (about 1.3 GB, first run only)
echo     - build fileconvert.exe with Rust
echo     - add "File Convert" to the Explorer right-click menu (HKCU, no admin)
echo   The menu points at this folder. Keep it where it is, or run
echo   install.bat again after moving it.
echo.
if defined ASSUME_YES goto :go
choice /c YN /n /m "  Install now? [Y/N] "
if errorlevel 2 goto :cancelled

:go
echo.
echo [1/6] Checking prerequisites...
where cargo >nul 2>&1
if errorlevel 1 if exist "%USERPROFILE%\.cargo\bin\cargo.exe" set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>&1
if errorlevel 1 goto :no_rust

set "HOSTLINE="
for /f "tokens=2" %%h in ('rustc -vV ^| findstr /b /c:"host:"') do set "HOSTLINE=%%h"
echo %HOSTLINE% | findstr /i "msvc" >nul
if errorlevel 1 goto :bad_host

set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VSPATH="
if exist "%VSWHERE%" for /f "usebackq delims=" %%i in (`"%VSWHERE%" -products * -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSPATH=%%i"
if not defined VSPATH goto :no_msvc

if not exist "%SystemRoot%\System32\tar.exe" goto :no_tar
if not exist "%ROOT%scripts\setup_tools.ps1" goto :no_scripts
echo       Rust (%HOSTLINE%), C++ build tools and tar.exe found.

echo.
echo [2/6] Fetching the conversion engines into tools\ (skips finished ones)...
powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%scripts\setup_tools.ps1"
if errorlevel 1 goto :engines_failed

echo.
echo [3/6] Building the release exe (the first build takes a few minutes)...
cargo build --release --locked
if errorlevel 1 goto :build_failed

echo.
echo [4/6] Adding "File Convert" to the Explorer menu (current user)...
start "" /b /wait "%EXE%" install
if errorlevel 1 goto :install_failed

echo.
echo [5/6] Checking every engine (doctor)...
start "" /b /wait "%EXE%" doctor
if errorlevel 1 call :doctor_warn

echo.
echo [6/6] Self-test: converting three throw-away files...
set "SMOKE=%TEMP%\fileconvert-install-check-%RANDOM%%RANDOM%"
mkdir "%SMOKE%\home" >nul 2>&1
if not exist "%SMOKE%\home" goto :smoke_setup_failed
set "FILECONVERT_HOME=%SMOKE%\home"
copy /y "%ROOT%assets\icon.png" "%SMOKE%\probe.png" >nul
> "%SMOKE%\probe.md" echo # File Convert install check
>> "%SMOKE%\probe.md" echo.
>> "%SMOKE%\probe.md" echo It works.

start "" /b /wait "%EXE%" convert --to jpg --direct --console "%SMOKE%\probe.png"
if not exist "%SMOKE%\probe.jpg" goto :smoke_failed
echo       png  -^> jpg   ok
start "" /b /wait "%EXE%" convert --to html --direct --console "%SMOKE%\probe.md"
if not exist "%SMOKE%\probe.html" goto :smoke_failed
echo       md   -^> html  ok

set "FFMPEG="
for /r "%ROOT%tools\ffmpeg" %%f in (ffmpeg.exe) do if exist "%%f" set "FFMPEG=%%f"
if not defined FFMPEG goto :smoke_failed
"%FFMPEG%" -v error -f lavfi -i "sine=frequency=440:duration=1" "%SMOKE%\probe.wav"
start "" /b /wait "%EXE%" convert --to flac --direct --console "%SMOKE%\probe.wav"
if not exist "%SMOKE%\probe.flac" goto :smoke_failed
echo       wav  -^> flac  ok

set "FILECONVERT_HOME="
call :cleanup_smoke

echo.
echo   ======================================================
if "%WARNINGS%"=="0" (echo     Installed. Everything passed.) else (echo     Installed, with %WARNINGS% warning^(s^) above.)
echo   ======================================================
echo.
echo   Use it:   right-click any file ^> Show more options ^> File Convert
echo             ^(Windows 11: or hold Shift while right-clicking^)
echo   History:  "%EXE%" history --last 10
echo   Logs:     %%LOCALAPPDATA%%\FileConvert\logs
echo   Remove:   uninstall.bat
echo.
goto :end0

:doctor_warn
set /a WARNINGS+=1
echo       [WARN] doctor reported a problem, see the FAIL lines above. The menu is
echo              installed, but conversions that need the failing engine will error.
exit /b 0

:no_rust
echo       [ERROR] Rust is not installed.
echo               1. Install Rust:   winget install Rustlang.Rustup
echo                  (or download rustup-init from https://rustup.rs)
echo               2. Open a NEW terminal so PATH updates, then run install.bat again.
goto :fail
:bad_host
echo       [ERROR] Your Rust toolchain targets "%HOSTLINE%", not MSVC.
echo               Run:  rustup toolchain install stable-x86_64-pc-windows-msvc
echo               then run install.bat again.
goto :fail
:no_msvc
echo       [ERROR] Visual Studio C++ build tools were not found. Rust needs them to link.
echo               Install them with:
echo                 winget install Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
echo               then run install.bat again.
goto :fail
:no_tar
echo       [ERROR] %SystemRoot%\System32\tar.exe is missing (it ships with Windows 10 1803 and later).
echo               The engine download needs it to unpack archives.
goto :fail
:no_scripts
echo       [ERROR] scripts\setup_tools.ps1 is missing. Run install.bat from the repository root.
goto :fail
:engines_failed
echo       [ERROR] Engine download or hash check failed. See the lines above.
echo               Check your internet connection and run install.bat again; finished
echo               engines are kept and skipped.
goto :fail
:build_failed
echo       [ERROR] Build failed. See the compiler output above.
goto :fail
:install_failed
echo       [ERROR] Adding the Explorer menu failed. See the message above.
goto :fail
:smoke_setup_failed
echo       [ERROR] Could not create a temporary folder under %TEMP%.
goto :fail
:smoke_failed
echo       [ERROR] Self-test conversion produced no output file.
echo               Run:  "%EXE%" doctor
echo               and read the newest file in %%LOCALAPPDATA%%\FileConvert\logs
set "FILECONVERT_HOME="
call :cleanup_smoke
goto :fail

:cleanup_smoke
REM only ever delete the folder this run created
if not defined SMOKE exit /b 0
echo %SMOKE% | findstr /i /c:"fileconvert-install-check-" >nul
if errorlevel 1 exit /b 0
if exist "%SMOKE%" rd /s /q "%SMOKE%"
set "SMOKE="
exit /b 0

:cancelled
echo.
echo   Cancelled. Nothing was changed.
goto :end0

:fail
echo.
echo   Install did not finish. Fix the error above and run install.bat again.
echo.
if not defined NOPAUSE pause
endlocal
exit /b 1

:end0
if not defined NOPAUSE pause
endlocal
exit /b 0
