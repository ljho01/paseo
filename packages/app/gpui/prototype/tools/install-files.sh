#!/bin/bash
# install-files.sh [app]   puts a new package over the installed "Paseo GPUI.app" while the daemon that
#                          the installed one started keeps running. Close the app itself first.
# Both must carry the same daemon folder: it stays in place, and only the files that differ are swapped.
# The old app is kept in build/replaced.noindex, and its files come back when a check fails.
# [app] is the output of package.sh release unless given.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
new=${1:-$root/build/package.noindex/Paseo GPUI.app}
app=${PASEO_GPUI_INSTALLED:-/Applications/Paseo GPUI.app}
[ -d "$app" ] || { echo "not installed yet: $app" >&2; exit 2; }
case "$(ps -axo command)" in
  *"$app/Contents/MacOS/"*) echo "still running: $app" >&2; exit 3 ;;
esac
codesign --verify --deep --strict "$new"
diff -r "$app/Contents/Resources/daemon" "$new/Contents/Resources/daemon" > /dev/null || {
  echo "the new package has another daemon" >&2
  exit 4
}
files=("MacOS/Paseo GPUI" "Resources/Assets.car" "Resources/index.bundle" "_CodeSignature/CodeResources")
kept=$root/build/replaced.noindex/$(date +%m%d-%H%M%S)
mkdir -p "$kept"
ditto "$app" "$kept/Paseo GPUI.app"
put() {
  local file
  for file in "${files[@]}"; do
    cp -p "$1/Contents/$file" "$app/Contents/$file.new" || return 1
    mv -f "$app/Contents/$file.new" "$app/Contents/$file" || return 1
  done
}
if ! put "$new" || ! diff -r "$new" "$app" > /dev/null || ! codesign --verify --deep --strict "$app"; then
  echo "failed, putting the old files back" >&2
  for file in "${files[@]}"; do rm -f "$app/Contents/$file.new"; done
  put "$kept/Paseo GPUI.app"
  codesign --verify --deep --strict "$app"
  exit 1
fi
touch "$app"
echo "installed; the old one is in $kept"
