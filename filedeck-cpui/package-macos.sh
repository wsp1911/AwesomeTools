#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
exec bash ../shared/filedeck-desktop/bundle-macos.sh filedeck-cpui "FileDeck CPUI"
