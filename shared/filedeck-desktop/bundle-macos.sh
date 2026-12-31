#!/usr/bin/env bash
set -euo pipefail
# Run from the frontend directory, which owns the lockfile and output.
tool=$1
name=$2

cargo build --release --locked --target-dir target
binary="target/release/$tool"
package=$(cargo pkgid --locked -p "$tool")
version=${package##*[#@]}
min_os=$(vtool -show-build "$binary" | awk '$1 == "minos" {print $2}')

work=$(mktemp -d target/filedeck-bundle.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
iconset="$work/FileDeck.iconset"
mkdir "$iconset"
sips -s format png ../filedeck/assets/filedeck.svg --out "$work/icon.png" >/dev/null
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
    <key>CFBundleName</key><string>$name</string>
    <key>CFBundleDisplayName</key><string>$name</string>
    <key>CFBundleIdentifier</key><string>com.wsp1911.awesome-tools.$tool</string>
    <key>CFBundleExecutable</key><string>$tool</string>
    <key>CFBundleIconFile</key><string>FileDeck.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${version}</string>
    <key>CFBundleVersion</key><string>${version}</string>
    <key>LSMinimumSystemVersion</key><string>${min_os}</string>
</dict>
</plist>
PLIST

plutil -insert CFBundleDocumentTypes -json '[{"CFBundleTypeName":"Folder","CFBundleTypeRole":"Viewer","LSHandlerRank":"Alternate","LSItemContentTypes":["public.folder"]}]' "$work/Info.plist"

app="target/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -S -m 755 "$binary" "$app/Contents/MacOS/$tool"
install -S -m 644 "$work/FileDeck.icns" "$app/Contents/Resources/FileDeck.icns"
install -S -m 644 "$work/Info.plist" "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $app"
