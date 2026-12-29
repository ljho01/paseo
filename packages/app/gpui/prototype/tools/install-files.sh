#!/bin/bash
# install-files.sh [app]   puts a new package over the installed "Paseo GPUI.app" while the daemon that
#                          the installed one started keeps running. Close the app itself first.
# Both must carry the same daemon folder: it stays in place, and only the files that differ are swapped.
# The old app is kept in build/replaced.noindex of the main copy, and its files come back when a check fails.
# [app] is the output of package.sh release unless given.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
main=${root%/lanes/*}
[ -d "$main/app" ] && [ -d "$main/tools" ] || main=$root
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
files=("MacOS/Paseo GPUI" "Resources/index.bundle" "_CodeSignature/CodeResources")
# A package built without Xcode 26 has none.
[ ! -e "$app/Contents/Resources/Assets.car" ] || files+=("Resources/Assets.car")
for file in "${files[@]}"; do
  [ -f "$app/Contents/$file" ] && [ -f "$new/Contents/$file" ] || { echo "not in both apps: $file" >&2; exit 5; }
done
# Nothing is touched when something else differs too: swapping these files would leave a mix of both.
others=$(diff -rq "$app" "$new" || true)
for file in "${files[@]}"; do
  others=$(grep -vxF "Files $app/Contents/$file and $new/Contents/$file differ" <<< "$others" || true)
done
[ -z "$others" ] || { printf 'more than the usual files differ:\n%s\n' "$others" >&2; exit 5; }
kept=$main/build/replaced.noindex/$(date +%m%d-%H%M%S)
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
  for file in "${files[@]}"; do
    rm -f "$app/Contents/$file.new"
    cp -p "$kept/Paseo GPUI.app/Contents/$file" "$app/Contents/$file.new" &&
      mv -f "$app/Contents/$file.new" "$app/Contents/$file" || echo "could not put back $file" >&2
  done
  if diff -r "$kept/Paseo GPUI.app" "$app" > /dev/null && codesign --verify --deep --strict "$app"; then
    echo "the old app is back" >&2
  else
    echo "the old app is NOT complete; copy it from $kept" >&2
  fi
  exit 1
fi
touch "$app"
echo "installed; the old one is in $kept"
