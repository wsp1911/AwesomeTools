#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --locked --target-dir target
binary=target/release/filedeck
version=$(cargo metadata --locked --no-deps --format-version 1 | plutil -extract packages.0.version raw -o - -)
min_os=$(vtool -show-build "$binary" | awk '$1 == "minos" {print $2}')

work=$(mktemp -d target/filedeck-bundle.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
iconset="$work/FileDeck.iconset"
mkdir "$iconset"
sips -s format png assets/filedeck.svg --out "$work/icon.png" >/dev/null
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ $scale == 2 ]]; then suffix="@2x"; fi
        pixels=$((size * scale))
        sips -z "$pixels" "$pixels" "$work/icon.png" \
            --out "$iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil --convert icns "$iconset" --output "$work/FileDeck.icns"

cat > "$work/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>FileDeck</string>
    <key>CFBundleDisplayName</key><string>FileDeck</string>
    <key>CFBundleIdentifier</key><string>com.wsp1911.awesome-tools.filedeck</string>
    <key>CFBundleExecutable</key><string>filedeck</string>
    <key>CFBundleIconFile</key><string>FileDeck.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version}</string>
    <key>CFBundleVersion</key><string>${version}</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Folder</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key><array><string>public.folder</string></array>
        </dict>
    </array>
    <key>LSMinimumSystemVersion</key><string>${min_os}</string>
</dict>
</plist>
PLIST

app=target/FileDeck.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -S -m 755 "$binary" "$app/Contents/MacOS/filedeck"
install -S -m 644 "$work/FileDeck.icns" "$app/Contents/Resources/FileDeck.icns"
install -S -m 644 "$work/Info.plist" "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $app"
