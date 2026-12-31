#!/bin/sh
# Builds dist/snake-engine.apk (arm64). Needs ANDROID_HOME with an NDK, build-tools and platform android-35, a JDK,
# plus: rustup target add aarch64-linux-android
# Set KEYSTORE and KEYSTORE_PASS to sign with your own key; otherwise a debug key is made.
set -e
cd "$(dirname "$0")/.."
NDK=$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)/toolchains/llvm/prebuilt/$(uname | tr A-Z a-z)-x86_64/bin
BT=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
JAR=$ANDROID_HOME/platforms/android-35/android.jar
export CC_aarch64_linux_android="$NDK/aarch64-linux-android28-clang" AR_aarch64_linux_android="$NDK/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK/aarch64-linux-android28-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
cargo build --release --lib --target aarch64-linux-android
W=target/apk; rm -rf $W; mkdir -p $W/lib/arm64-v8a dist
cp target/aarch64-linux-android/release/libsnake_engine.so $W/lib/arm64-v8a/
"$BT/aapt2" compile --dir android/res -o $W/res.zip
"$BT/aapt2" link -o $W/base.apk -I "$JAR" --manifest android/AndroidManifest.xml $W/res.zip
javac --release 11 -classpath "$JAR" -d $W/classes $(find android/java -name '*.java')
"$BT/d8" --release --min-api 28 --lib "$JAR" --output $W $(find $W/classes -name '*.class')
(cd $W && zip -q0 base.apk lib/arm64-v8a/libsnake_engine.so && zip -q base.apk classes.dex)
"$BT/zipalign" -f -P 16 4 $W/base.apk $W/aligned.apk
if [ -z "$KEYSTORE" ]; then
  KEYSTORE=target/debug.keystore; KEYSTORE_PASS=android
  [ -f $KEYSTORE ] || keytool -genkeypair -keystore $KEYSTORE -storepass android -alias snake -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Snake Engine Debug"
fi
"$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:$KEYSTORE_PASS" --out dist/snake-engine.apk $W/aligned.apk
echo "dist/snake-engine.apk"
