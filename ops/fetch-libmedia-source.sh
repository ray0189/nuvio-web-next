#!/bin/sh
# Obtain the pinned, unmodified framework source and its recorded submodules for inspection/rebuilding.
set -eu
output=${1:-work/libmedia-source}
[ ! -e "$output" ] || { echo 'Destination already exists; refusing to overwrite' >&2; exit 1; }
git clone --branch v1.4.0 --depth 1 --recurse-submodules https://github.com/zhaohappy/libmedia.git "$output"
expected=b0f4c88bc48070e92c322704dd02a3436541dca8
[ "$(git -C "$output" rev-parse HEAD)" = "$expected" ] || { echo 'Upstream tag changed; source revision mismatch' >&2; exit 1; }
printf 'Source ready at %s. See build/ scripts for decoder dependencies and Emscripten requirements.\n' "$output"
