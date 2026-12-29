#!/bin/bash
# Builds a self-contained, double-clickable PowerTask.app.
#   scripts/bundle.sh [release|debug]
# Outputs: dist/PowerTask.app and PowerTask.app in the project root.
set -euo pipefail
cd "$(dirname "$0")/.."
PROFILE="${1:-release}"
if [ "$PROFILE" = "release" ]; then
    cargo build --release
    BIN="target/release/PowerTask"
else
    cargo build
    BIN="target/debug/PowerTask"
fi
APP="dist/PowerTask.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/PowerTask"
cp assets/AppIcon.icns "$APP/Contents/Resources/PowerTask.icns"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleDisplayName</key><string>PowerTask</string>
    <key>CFBundleExecutable</key><string>PowerTask</string>
    <key>CFBundleIconFile</key><string>PowerTask</string>
    <key>CFBundleIdentifier</key><string>com.powertask.macos</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>PowerTask</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.77</string>
    <key>CFBundleVersion</key><string>1.77</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>PowerTask Recording</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>rec</string>
            </array>
            <key>CFBundleTypeIconFile</key><string>PowerTask</string>
            <key>LSHandlerRank</key><string>Owner</string>
        </dict>
    </array>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>PowerTask — native macOS fork of TinyTask 1.77. Original TinyTask © 2019.</string>
    <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null
codesign --force --deep --sign - --timestamp=none "$APP" >/dev/null
codesign --verify --deep --strict "$APP"
# Publish the freshly signed bundle at the project root as the download.
rm -rf PowerTask.app
ditto "$APP" PowerTask.app
echo "Built $APP and PowerTask.app"
