@echo off
setlocal
title Bot Ditos
cd /d "%~dp0"

set "DO_BUILD=0"
set "NO_RESTART=0"
set "BIN=%~dp0target\release\bot-ditos.exe"

:parse_args
if "%~1"=="" goto args_done
if /i "%~1"=="--build" set "DO_BUILD=1"
if /i "%~1"=="-build" set "DO_BUILD=1"
if /i "%~1"=="--no-restart" set "NO_RESTART=1"
if /i "%~1"=="-no-restart" set "NO_RESTART=1"
shift
goto parse_args
:args_done

if "%DO_BUILD%"=="1" goto do_build
if not exist "%BIN%" goto do_build
goto run

:do_build
where link.exe >nul 2>&1
if not errorlevel 1 goto run_cargo

set "VCVARS="
if exist "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" set "VCVARS=C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if not defined VCVARS if exist "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat" set "VCVARS=C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if not defined VCVARS goto no_vcvars

call "%VCVARS%" >nul
set "CMAKE_GENERATOR=NMake Makefiles"
goto run_cargo

:no_vcvars
echo [start.bat] ERROR: link.exe tidak ditemukan dan vcvars64.bat VS BuildTools tidak ada.
exit /b 1

:run_cargo
cargo build --release
if errorlevel 1 exit /b %errorlevel%

:run
"%BIN%"
set "CODE=%errorlevel%"
if "%NO_RESTART%"=="1" exit /b %CODE%
if "%CODE%"=="0" exit /b 0

echo [start.bat] bot-ditos berhenti (exit code: %CODE%). Restart dalam 5 detik...
timeout /t 5 /nobreak >nul
goto run
