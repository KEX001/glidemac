#!/bin/sh
set -e
cd "$(dirname "$0")/.."

cargo build --release --bins

APP="release/Glide Mac.app"
rm -rf "$APP" "release/Glide.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/release/Glide "$APP/Contents/MacOS/Glide"
cp target/release/GlidePanel "$APP/Contents/MacOS/GlidePanel"

cat > "$APP/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Glide Mac</string>
    <key>CFBundleDisplayName</key>
    <string>Glide Mac</string>
    <key>CFBundleIdentifier</key>
    <string>com.kex001.glidemac</string>
    <key>CFBundleVersion</key>
    <string>1.2.0</string>
    <key>CFBundleShortVersionString</key>
    <string>1.2.0</string>
    <key>CFBundleExecutable</key>
    <string>Glide</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

# Build AppIcon.icns from ui/icon.png
ICONSET="/tmp/Glide.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
sips -z 16 16     ui/icon.png --out "$ICONSET/icon_16x16.png" >/dev/null
sips -z 32 32     ui/icon.png --out "$ICONSET/icon_16x16@2x.png" >/dev/null
sips -z 32 32     ui/icon.png --out "$ICONSET/icon_32x32.png" >/dev/null
sips -z 64 64     ui/icon.png --out "$ICONSET/icon_32x32@2x.png" >/dev/null
sips -z 128 128   ui/icon.png --out "$ICONSET/icon_128x128.png" >/dev/null
sips -z 256 256   ui/icon.png --out "$ICONSET/icon_128x128@2x.png" >/dev/null
sips -z 256 256   ui/icon.png --out "$ICONSET/icon_256x256.png" >/dev/null
sips -z 512 512   ui/icon.png --out "$ICONSET/icon_256x256@2x.png" >/dev/null
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

codesign --force --deep --sign - "$APP"
echo "Built $APP"
