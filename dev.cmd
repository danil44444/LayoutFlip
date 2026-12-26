@echo off
setlocal
cd /d "%~dp0"
set "DEV=%LOCALAPPDATA%\LayoutFlipDev"
set "CARGO_TARGET_DIR=%CD%\target"
if exist "%DEV%\cargo\bin\cargo.exe" (
    set "CARGO_HOME=%DEV%\cargo"
    set "RUSTUP_HOME=%DEV%\rustup"
    set "CARGO_TARGET_DIR=%DEV%\target"
    set "RUSTFLAGS=-Clink-self-contained=yes"
    set "PATH=%DEV%\cargo\bin;%DEV%\resources;%PATH%"
)
if not "%~1"=="" (
    cargo %*
    exit /b
)
cargo test --locked || exit /b 1
cargo build --release --locked || exit /b 1
copy /y "%CARGO_TARGET_DIR%\release\layoutflip.exe" "LayoutFlip.exe" >nul || exit /b 1
echo Ready: %CD%\LayoutFlip.exe
