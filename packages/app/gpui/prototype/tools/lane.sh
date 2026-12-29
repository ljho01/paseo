#!/bin/bash
# lane.sh new <name>    a separate copy of app, forks and build output (APFS clones)
# lane.sh diff <name>   files the lane changed since it was made
# lane.sh merge <name>  applies those changes to the main copy, three-way
# lane.sh rm <name>     deletes the lane
# No commits are made: a lane remembers the git tree it started from.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
main=${root%/lanes/*}
[ -d "$main/app" ] && [ -d "$main/tools" ] || main=$root
lane=$main/lanes/${2:?lane name}
repos="app forks/react-native-gpui forks/react-native-gpui-modules forks/gpui-fast"
# Build output that the repository does not ignore.
skip=":(exclude).artifacts"

snapshot() { # the working tree as a git tree id, without touching the real index
  local index; index=$(mktemp -u)
  GIT_INDEX_FILE=$index git -C "$1" read-tree HEAD
  GIT_INDEX_FILE=$index git -C "$1" add -A -- . "$skip"
  GIT_INDEX_FILE=$index git -C "$1" write-tree
  rm -f "$index"
}

case $1 in
  new)
    [ ! -e "$lane" ] || { echo "$lane exists" >&2; exit 1; }
    mkdir -p "$lane/forks" "$lane/build" "$lane/.cargo"
    for repo in $repos; do
      git -C "$main/$repo" worktree add -q --detach --no-checkout "$lane/$repo"
      # Everything but .git, which is the lane's own.
      (cd "$main/$repo" && for entry in $(ls -A); do
        [ "$entry" = .git ] || cp -cRp "$entry" "$lane/$repo/"
      done)
      git -C "$lane/$repo" reset -q
      snapshot "$lane/$repo" > "$lane/$(echo "$repo" | tr / _).base"
    done
    cp -cRp "$main/tools" "$lane/tools"
    cp "$main/.cargo/config.toml" "$lane/.cargo/"
    [ ! -d "$main/build/target" ] || cp -cRp "$main/build/target" "$lane/build/target"
    # CMake refuses a build folder that moved.
    rm -rf "$lane"/build/target/release/build/rn-gpui-sys-*
    ;;
  diff)
    for repo in $repos; do
      base=$(cat "$lane/$(echo "$repo" | tr / _).base")
      git -C "$lane/$repo" diff --stat "$base" "$(snapshot "$lane/$repo")" | sed "s|^|$repo:|"
    done
    ;;
  merge)
    for repo in $repos; do
      base=$(cat "$lane/$(echo "$repo" | tr / _).base")
      now=$(snapshot "$lane/$repo")
      [ "$base" != "$now" ] || continue
      patch=$(mktemp)
      git -C "$lane/$repo" diff --binary --full-index "$base" "$now" > "$patch"
      echo "== $repo"
      index=$(mktemp -u)
      # A temporary index that matches the working tree, so --3way can merge into it.
      GIT_INDEX_FILE=$index git -C "$main/$repo" read-tree HEAD
      GIT_INDEX_FILE=$index git -C "$main/$repo" add -A -- . "$skip"
      GIT_INDEX_FILE=$index git -C "$main/$repo" apply --3way --whitespace=nowarn "$patch" \
        2>&1 | grep -vE "cleanly|Falling back" || true
      GIT_INDEX_FILE=$index git -C "$main/$repo" diff --name-only --diff-filter=U | sed 's/^/CONFLICT /'
      rm -f "$index" "$patch"
    done
    ;;
  rm)
    for repo in $repos; do git -C "$main/$repo" worktree remove --force "$lane/$repo"; done
    rm -rf "$lane"
    ;;
esac
