#!/bin/bash
# Copies changed fork sources over the installed renderer packages, so a build
# picks them up. Compares by checksum, so untouched files keep their timestamps
# and cargo rebuilds only what changed.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
installed=$root/app/packages/app/gpui/node_modules/@react-native-gpui
for target in "$installed"/*/; do
  name=$(basename "$target")
  source=$root/forks/react-native-gpui-modules/modules/$name
  [ -d "$source" ] || source=$root/forks/react-native-gpui/packages/$name
  [ -d "$source" ] || { echo "no fork source for $name" >&2; exit 1; }
  rsync -rcl --out-format="$name/%n" --exclude node_modules --exclude package.json \
    --exclude target --exclude '*.test.*' --exclude tests --exclude tsconfig.json \
    "$source/" "$target"
done
