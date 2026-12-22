@echo off
rem xcbuild launcher for Windows: runs the Linux xcbuild installed in
rem WSL (Arch) by scripts/install.sh (~/.local/xcbuild/bin/xcbuild).
rem Override the distro with XCBUILD_WSL_DISTRO. Environment variables
rem are forwarded with WSLENV, which passes their values unchanged
rem (no shell quoting, so apostrophes, spaces and ! are safe).
setlocal
if "%XCBUILD_WSL_DISTRO%"=="" set XCBUILD_WSL_DISTRO=Arch
set "FORWARD=DEVELOPER_DIR XCBUILD_CODESIGN_P12 XCBUILD_CODESIGN_P12_PASSWORD XCBUILD_CODESIGN_IDENTITY XCBUILD_PROVISIONING_PROFILE XCBUILD_IBTOOL_PLACEHOLDER XCBUILD_ACTOOL_PLACEHOLDER XCBUILD_CODESIGN_PLACEHOLDER"
set "WSLENV_ADD="
for %%V in (%FORWARD%) do set "WSLENV_ADD=%WSLENV_ADD%:%%V"
if defined WSLENV (set "WSLENV=%WSLENV%%WSLENV_ADD%") else (set "WSLENV=%WSLENV_ADD:~1%")
if not "%XCBUILD_SKIP_WSL_INSTALL%"=="1" (
  wsl -d %XCBUILD_WSL_DISTRO% -- bash -lc "test -x ~/.local/xcbuild/bin/xcbuild || { echo 'xcbuild: installing Linux side in WSL...' >&2; curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash; }"
)
wsl -d %XCBUILD_WSL_DISTRO% -- bash -lc "test -x ~/.local/xcbuild/bin/xcbuild"
if errorlevel 1 (
  echo xcbuild: Linux side is not installed in WSL distro %XCBUILD_WSL_DISTRO%. 1>&2
  echo Set XCBUILD_WSL_DISTRO or install WSL, then rerun. 1>&2
  exit /b 1
)
wsl -d %XCBUILD_WSL_DISTRO% -- bash -lc "export DEVELOPER_DIR=\"\${DEVELOPER_DIR:-\$HOME/.local/xcbuild-devdir}\"; exec ~/.local/xcbuild/bin/xcbuild %*"
exit /b %ERRORLEVEL%
