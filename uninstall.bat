@echo off
REM ===================================================================
REM  uninstall.bat - remove the "File Convert" right-click menu
REM
REM  Removes only what install.bat added to the registry (HKCU, current
REM  user). Your converted files, the history and the logs in
REM  %LOCALAPPDATA%\FileConvert are NOT deleted; the repository folder
REM  (and its tools\ engines) stays too. Delete those by hand if you
REM  want everything gone.
REM  Switch:  /nopause  do not wait at the end
REM ===================================================================
setlocal EnableExtensions
title File Convert - uninstall
set "EXE=%~dp0target\release\fileconvert.exe"
set "NOPAUSE="
if /i "%~1"=="/nopause" set "NOPAUSE=1"

if not exist "%EXE%" goto :noexe

echo Removing the File Convert menu for the current user...
start "" /b /wait "%EXE%" uninstall
if errorlevel 1 goto :failed
echo.
echo Done. The right-click menu entry is gone.
echo Your history and logs are still in %%LOCALAPPDATA%%\FileConvert.
echo.
if not defined NOPAUSE pause
endlocal
exit /b 0

:noexe
echo fileconvert.exe was not found at:
echo   %EXE%
echo Nothing to uninstall from this folder. If the menu is still in Explorer,
echo run uninstall.bat from the folder you installed from.
echo.
if not defined NOPAUSE pause
endlocal
exit /b 1

:failed
echo.
echo Uninstall failed. See the message above.
echo.
if not defined NOPAUSE pause
endlocal
exit /b 1
