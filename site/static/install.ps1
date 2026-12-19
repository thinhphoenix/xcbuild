# Short bootstrap for the xcbuild Scoop launcher:
#   irm https://xcbuild.chila.io.vn/install.ps1 | iex
# The launcher forwards xcbuild into WSL; install the Linux side first
# (see https://xcbuild.chila.io.vn/docs/ for the curl one-liner).
$manifest = $env:XCBUILD_SCOOP_MANIFEST
if (-not $manifest) {
    $manifest = "https://raw.githubusercontent.com/thinhphoenix/xcbuild/master/scoop/xcbuild.json"
}
scoop install $manifest
