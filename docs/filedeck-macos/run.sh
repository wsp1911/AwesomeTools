#!/bin/bash
# Run in an unlocked macOS desktop session. The app windows will come to the front.
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1
here=$(cd "$(dirname "$0")" && pwd -P)
repo=$(cd "$here/../.." && pwd -P)
output=${1:-"$repo/filedeck-cpui/target/performance-$(date +%Y%m%d-%H%M%S)"}
mkdir -p "$output"
output=$(cd "$output" && pwd -P)
work=$(mktemp -d "${TMPDIR:-/tmp}/filedeck-perf.XXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir -p shared/filedeck-core
cp -R "$repo"/shared/filedeck-core/{Cargo.toml,src} shared/filedeck-core
cp -R "$repo/shared/filedeck-desktop" shared/
for tool in filedeck filedeck-cpui; do
    mkdir -p "$tool/target"
    cp -R "$repo/$tool"/{Cargo.toml,Cargo.lock,rust-toolchain.toml,build.rs,src} "$tool/"
    # APFS clones avoid a second full build. Cargo can also populate a fresh cache.
    cp -cR "$repo/$tool/target/release" "$tool/target/" || true
done
cp -R "$repo"/filedeck/{locales,assets} filedeck/
clang -O2 -dynamiclib -framework CoreGraphics -framework CoreFoundation "$here/probe.c" -o probe.dylib
swiftc "$here/launch.swift" -o launch
python3 "$here/workload.py"
python3 "$here/artifacts.py"
python3 "$here/instrument.py"
python3 "$here/measure.py" native 0 4 small medium large quad icons preview
cp artifacts.csv native.csv "$output/"
python3 "$here/measure.py" action 0 4 small medium large quad compact icons preview search copy
python3 "$here/measure.py" action 0 4 icons60
cp action.csv "$output/"
python3 "$here/measure.py" foreground 0 4 small large
cp foreground.csv "$output/"
python3 "$here/summary.py" "$output"
echo "Saved results to $output"
