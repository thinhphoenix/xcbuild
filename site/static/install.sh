#!/bin/sh
# Short bootstrap for the xcbuild installer:
#   curl -fsSL https://xcbuild.chila.io.vn/install.sh | bash
# It always runs the canonical script from the repository, so there is
# nothing to keep in sync here.
set -e
exec curl -fsSL "${XCBUILD_INSTALL_SCRIPT_URL:-https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scripts/install.sh}" | bash
