#!/bin/bash
# Builds the iPhone and iPad app. Needs a Mac with Xcode.
#   ios/build.sh       dist/snake-engine-unsigned.ipa, for real devices (it still has to be signed)
#   ios/build.sh sim   target/ios/Snake Engine.app, for the simulator (extra words go to cargo)
set -euo pipefail
cd "$(dirname "$0")/.."
export IPHONEOS_DEPLOYMENT_TARGET=15.0
if [ "${1:-}" = sim ]; then
  # The simulator runs apps made for the Mac's own kind of processor.
  [ "$(uname -m)" = arm64 ] && T=aarch64-apple-ios-sim || T=x86_64-apple-ios
  SDK=iphonesimulator; shift
else T=aarch64-apple-ios SDK=iphoneos; fi
rustup target add $T
cargo build --release --bin snake-engine --target $T "$@"
APP="target/ios/Snake Engine.app"; rm -rf target/ios; mkdir -p "$APP" dist
cp target/$T/release/snake-engine "$APP/"
cp ios/Info.plist "$APP/"
xcrun actool ios/Assets.xcassets --compile "$APP" --platform $SDK --minimum-deployment-target $IPHONEOS_DEPLOYMENT_TARGET \
  --target-device iphone --target-device ipad --app-icon AppIcon --output-partial-info-plist target/ios/icons.plist
/usr/libexec/PlistBuddy -c "Merge target/ios/icons.plist" "$APP/Info.plist"
# The App Store wants to know what the app was built with.
/usr/libexec/PlistBuddy -c "Add :DTPlatformName string $SDK" -c "Add :DTSDKName string $SDK$(xcrun --sdk $SDK --show-sdk-version)" \
  -c "Add :DTXcodeBuild string $(xcodebuild -version | awk 'END{print $3}')" "$APP/Info.plist"
plutil -convert binary1 "$APP/Info.plist"
if [ $SDK = iphonesimulator ]; then
  codesign --force --sign - "$APP"; echo "$APP"
else
  rm -rf target/ios/Payload; mkdir target/ios/Payload; cp -R "$APP" target/ios/Payload/
  (cd target/ios && zip -qry ../../dist/snake-engine-unsigned.ipa Payload); echo dist/snake-engine-unsigned.ipa
fi
