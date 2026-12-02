#!/bin/sh
# Generate wrapper scripts for the target-prefixed names cc-rs expects and print their directory.
set -eu

NDK_DIR="${NDK:-${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-}}}"
if [ -z "$NDK_DIR" ] || [ ! -d "$NDK_DIR" ]; then
    echo "error: set NDK or ANDROID_NDK_ROOT to your Android NDK directory" >&2
    exit 1
fi

HOST_TAG="linux-x86_64"
if [ "$(uname -s)" = "Darwin" ]; then
    HOST_TAG="darwin-x86_64"
fi

TC="$NDK_DIR/toolchains/llvm/prebuilt/$HOST_TAG/bin"
OUT="$PWD/target/ndk-bin"
mkdir -p "$OUT"

cat > "$OUT/aarch64-linux-android-clang" <<SH
#!/bin/sh
exec "$TC/clang" --target=aarch64-linux-android26 "\$@"
SH
cat > "$OUT/aarch64-linux-android-clang++" <<SH
#!/bin/sh
exec "$TC/clang++" --target=aarch64-linux-android26 "\$@"
SH
ln -sf "$TC/llvm-ar"     "$OUT/aarch64-linux-android-ar"
ln -sf "$TC/llvm-ranlib" "$OUT/aarch64-linux-android-ranlib"
chmod +x "$OUT"/aarch64-linux-android-clang*
"$OUT/aarch64-linux-android-clang" --version | head -n 1 >&2
echo "$OUT"
