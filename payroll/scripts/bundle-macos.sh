#!/usr/bin/env bash
# Builds target/Payroll.app: a bundle is the only way macOS shows the icon in the Dock
# and the Finder, since the window icon is a Windows and Linux notion.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
# The PNGs an .iconset holds, drawn by the same code that ships in the binary.
cargo run --release --example icon

app=target/Payroll.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/payroll "$app/Contents/MacOS/payroll"
iconutil --convert icns target/Payroll.iconset --output "$app/Contents/Resources/Payroll.icns"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>Payroll</string>
	<key>CFBundleDisplayName</key>
	<string>工资单</string>
	<key>CFBundleIdentifier</key>
	<string>com.wsp1911.awesome-tools.payroll</string>
	<key>CFBundleExecutable</key>
	<string>payroll</string>
	<key>CFBundleIconFile</key>
	<string>Payroll.icns</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${version}</string>
	<key>CFBundleVersion</key>
	<string>${version}</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>
PLIST

echo "built $app"
