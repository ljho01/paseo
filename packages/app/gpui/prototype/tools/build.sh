#!/bin/bash
# build.sh          app bundle + native binary, quick to rebuild
# build.sh bundle   app bundle only (enough for JavaScript changes)
# build.sh final    native binary as it ships (full LTO)
# At most two builds run at a time, over all lanes.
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
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-7}
# The parity daemon. Never the user's own on 6767.
export EXPO_PUBLIC_LOCAL_DAEMON=${EXPO_PUBLIC_LOCAL_DAEMON:-127.0.0.1:6790}
export RN_GPUI_NATIVE_DEPS_CACHE=$root/app/.artifacts/gpui/macos/native-deps
features=test-driver,visual-capture,runtime-shaders
"$root/tools/sync-forks.sh"
case "${1:-}" in
  bundle) node scripts/gpui.mjs bundle --dev false ;;
  final)
    CARGO_TARGET_DIR=$root/build/target-final node scripts/gpui.mjs build --release --features $features
    ;;
  *)
    export CARGO_TARGET_DIR=$root/build/target CARGO_PROFILE_RELEASE_LTO=off
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_INCREMENTAL=true
    # No debug information: a lane's build folder has to stay small. Function names remain.
    export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=off
    node scripts/gpui.mjs build --release --features $features
    ;;
esac
