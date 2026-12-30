#!/bin/sh
set -eu
cd "$(dirname "$0")"
exec sh ../shared/disksniffer-desktop/package-macos.sh cpui CPUI
