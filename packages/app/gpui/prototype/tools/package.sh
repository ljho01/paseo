#!/bin/bash
# package.sh test       a package that the scripts packaged-app.mjs and first-start.mjs can drive
# package.sh release    the app that people install: it takes over the settings of the Electron app
#                       and runs its own daemon on ~/.paseo. Never start it to try something out.
# package.sh server     the daemon, the CLI and the daemon's web page, which both carry
# Run it in a lane (lane.sh new pack), as it writes app/.artifacts and packages/*/dist.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
# Lanes share the slots of the main copy.
main=${root%/lanes/*}
[ -d "$main/app" ] && [ -d "$main/tools" ] || main=$root
slots=$main/build/slots
if [ -z "${PASEO_BUILD_SLOT:-}" ]; then
  mkdir -p "$slots"
  while true; do
    for slot in 1 2; do
      code=0
      PASEO_BUILD_SLOT=$slot lockf -s -k -t 0 "$slots/$slot" "$0" "$@" || code=$?
      [ $code -eq 75 ] || exit $code
    done
    sleep 3
  done
fi
cd "$root/app"
export RUSTUP_TOOLCHAIN=1.99.1 MACOSX_DEPLOYMENT_TARGET=15.0 NODE_OPTIONS=--max-old-space-size=6144
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-8}
export RN_GPUI_NATIVE_DEPS_CACHE=$root/app/.artifacts/gpui/macos/native-deps
# The address of a test daemon must not get into the app, not even from Metro's cache.
unset EXPO_PUBLIC_LOCAL_DAEMON PASEO_GPUI_RELEASED PASEO_GPUI_RELEASE_CONFIG
export TMPDIR=$root/tmp/
mkdir -p "$TMPDIR"
version=$(node -p 'JSON.parse(require("fs").readFileSync("packages/app/gpui/desktop/release.json")).node.version')
# The Node that goes into the app: the one of fnm, or PASEO_PACKAGE_NODE.
node=${PASEO_PACKAGE_NODE:-$HOME/.local/share/fnm/node-versions/v$version/installation/bin/node}
case "${1:-}" in
  server)
    npm run build:server
    npm run build:daemon-web-ui
    ;;
  test)
    "$root/tools/sync-forks.sh"
    export CARGO_TARGET_DIR=$root/build/target CARGO_PROFILE_RELEASE_LTO=off
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true
    export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=off
    PASEO_GPUI_RELEASE_CONFIG=$(node packages/app/gpui/parity/test-release.mjs)
    export PASEO_GPUI_RELEASE_CONFIG
    node scripts/gpui.mjs package-macos --node "$node" \
      --features test-driver,visual-capture --out "$root/build/package-test.noindex"
    ;;
  release)
    # Found out now, not after the long build.
    ours=$(node -p 'JSON.parse(require("fs").readFileSync("package.json")).version')
    theirs=$(plutil -extract CFBundleShortVersionString raw /Applications/Paseo.app/Contents/Info.plist) || {
      echo "no Paseo in /Applications to take the daemon from" >&2
      exit 1
    }
    [ "$ours" = "$theirs" ] || { echo "/Applications/Paseo.app is $theirs, this is $ours" >&2; exit 1; }
    [ "$("$node" --version)" = "v$version" ] || { echo "$node is not Node $version" >&2; exit 1; }
    "$root/tools/sync-forks.sh"
    export CARGO_TARGET_DIR=$root/build/target-final PASEO_GPUI_RELEASED=1
    # Until the last check passes, the app may still carry the daemon that migrates ~/.paseo.
    unfinished=$root/build/unfinished.noindex
    rm -rf "$unfinished"
    trap 'rm -rf "$unfinished"' EXIT
    node scripts/gpui.mjs package-macos --node "$node" --out "$unfinished"
    # The daemon of the Paseo in /Applications, so that both apps open the same ~/.paseo.
    node "$root/tools/released-daemon.mjs" "$unfinished/Paseo GPUI.app" \
      /Applications/Paseo.app "$root/build/installed-daemon.noindex"
    node packages/app/gpui/verify-macos-package.mjs "$unfinished/Paseo GPUI.app"
    rm -rf "$root/build/package.noindex"
    mv "$unfinished" "$root/build/package.noindex"
    ;;
  *) echo "package.sh server|test|release" >&2; exit 1 ;;
esac
