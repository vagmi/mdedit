#!/bin/sh
# Fetches Excalidraw at the pin into ./upstream (gitignored) and installs it
# with its own lockfile, for the interaction scenarios (gen/scenarios.mjs).
# The npm packages in package.json are the same commit: 0.18.0-0d9da45.
set -eu
PIN=0d9da45
cd "$(dirname "$0")"
if [ ! -d upstream/.git ]; then
  git init -q upstream
  git -C upstream remote add origin https://github.com/excalidraw/excalidraw.git
fi
FULL=$(git ls-remote https://github.com/excalidraw/excalidraw.git | awk -v p="$PIN" 'index($1, p) == 1 { print $1; exit }')
if [ -z "$FULL" ]; then
  # not a ref tip: fetch by the short id's full form from the API
  FULL=$(gh api "repos/excalidraw/excalidraw/commits/$PIN" --jq .sha)
fi
git -C upstream fetch -q --depth 1 origin "$FULL"
git -C upstream -c advice.detachedHead=false switch -q --detach FETCH_HEAD
echo "upstream at $(git -C upstream rev-parse --short HEAD)"
(cd upstream && pnpm install --frozen-lockfile --ignore-scripts)
