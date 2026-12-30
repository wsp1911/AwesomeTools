#!/bin/sh
set -eu
# Run from the frontend's directory. Both apps use the original DiskSniffer icon.
variant=$1
name=$2
cargo build --release --locked
out="${CARGO_TARGET_DIR:-target}/release"
app="$out/DiskSniffer $name.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$out/disksniffer-$variant" "$app/Contents/MacOS/"
cp ../disksniffer/src-tauri/icons/icon.icns "$app/Contents/Resources/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>disksniffer-$variant</string>
<key>CFBundleName</key><string>DiskSniffer $name</string>
<key>CFBundleIdentifier</key><string>dev.bitfun.disksniffer.$variant</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
echo "$app"
