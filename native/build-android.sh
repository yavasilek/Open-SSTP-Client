#!/usr/bin/env bash
set -euo pipefail

ndk=$1
output=$2
target_dir=$3
manifest="$(dirname "$0")/sstp-wire/Cargo.toml"
case "$(uname -s)" in
    Linux) host=linux-x86_64 ;;
    Darwin) host=darwin-x86_64 ;;
    *) echo "Run the Rust Android build on Linux or macOS." >&2; exit 1 ;;
esac
toolchain="$ndk/toolchains/llvm/prebuilt/$host/bin"
if [[ ! -d "$toolchain" ]]; then
    echo "Install Android NDK 27.3.13750724 in the Android SDK." >&2
    exit 1
fi

build_library() {
    local target=$1 abi=$2 compiler=$3
    local linker="CARGO_TARGET_$(printf %s "$target" | tr "[:lower:]-" "[:upper:]_")_LINKER"
    # Reject missing symbols at link time instead of on Android.
    local flags="-C link-arg=-lc -C link-arg=-Wl,-z,defs,-soname,libsstp_wire.so,-z,max-page-size=16384"
    # ring compiles its C and assembly objects for each target using the NDK.
    # Packed Android relocations are supported since our minimum SDK (23).
    local cc_target=${target//-/_}
    env "$linker=$toolchain/$compiler" \
        "CC_$cc_target=$toolchain/$compiler" "AR_$cc_target=$toolchain/llvm-ar" \
        "RUSTFLAGS=${RUSTFLAGS:-} $flags" \
        cargo rustc --lib --locked --release \
        --manifest-path "$manifest" --target "$target" --target-dir "$target_dir" \
        -- -C link-arg=-Wl,--icf=safe,--pack-dyn-relocs=android
    mkdir -p "$output/$abi"
    install -m 755 "$target_dir/$target/release/libsstp_wire.so" "$output/$abi/libsstp_wire.so"
}

build_library aarch64-linux-android arm64-v8a aarch64-linux-android23-clang
build_library armv7-linux-androideabi armeabi-v7a armv7a-linux-androideabi23-clang
build_library x86_64-linux-android x86_64 x86_64-linux-android23-clang
build_library i686-linux-android x86 i686-linux-android23-clang
