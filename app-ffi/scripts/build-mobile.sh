#!/bin/sh
set -eu

app_ffi_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
workspace_root=$(CDPATH= cd -- "$app_ffi_root/.." && pwd)
profile=release

usage() {
  echo "usage: $0 android-arm64 | ios-sim-arm64 | ios-device-arm64" >&2
  exit 2
}

require_target() {
  if ! rustup target list --installed | grep -qx "$1"; then
    echo "Rust target $1 is not installed; no toolchain changes were made" >&2
    exit 1
  fi
}

package_artifacts() {
  package_dir=$1
  target_dir=$2
  shift 2
  mkdir -p "$package_dir/include" "$package_dir/lib"
  install -m 0644 "$app_ffi_root/include/iot_app.h" \
    "$package_dir/include/iot_app.h"
  for artifact in "$@"; do
    install -m 0644 "$target_dir/$profile/$artifact" \
      "$package_dir/lib/$artifact"
  done
  echo "$package_dir"
}

build_ios() {
  rust_target=$1
  package_name=$2
  deployment_target=${IOS_DEPLOYMENT_TARGET:-15.0}
  require_target "$rust_target"
  IPHONEOS_DEPLOYMENT_TARGET="$deployment_target" \
    cargo build \
      --manifest-path "$workspace_root/Cargo.toml" \
      --locked \
      --offline \
      --release \
      --target "$rust_target" \
      -p iot-app-ffi
  package_artifacts \
    "$workspace_root/target/mobile/$package_name" \
    "$workspace_root/target/$rust_target" \
    libiot_app_ffi.a
}

case ${1:-} in
  android-arm64)
    rust_target=aarch64-linux-android
    require_target "$rust_target"
    if [ -z "${ANDROID_NDK_HOME:-}" ]; then
      echo "ANDROID_NDK_HOME must point to an installed Android NDK" >&2
      exit 1
    fi
    host_tag=darwin-x86_64
    toolchain="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$host_tag/bin"
    api_level=${ANDROID_API_LEVEL:-24}
    clang="$toolchain/aarch64-linux-android${api_level}-clang"
    clangxx="$toolchain/aarch64-linux-android${api_level}-clang++"
    ar="$toolchain/llvm-ar"
    if [ ! -x "$clang" ] || [ ! -x "$clangxx" ] || [ ! -x "$ar" ]; then
      echo "Android NDK LLVM tools were not found under $toolchain" >&2
      exit 1
    fi
    CC_aarch64_linux_android="$clang" \
    CXX_aarch64_linux_android="$clangxx" \
    AR_aarch64_linux_android="$ar" \
    CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$clang" \
      cargo build \
        --manifest-path "$workspace_root/Cargo.toml" \
        --locked \
        --offline \
        --release \
        --target "$rust_target" \
        -p iot-app-ffi
    package_artifacts \
      "$workspace_root/target/mobile/android-arm64-v8a" \
      "$workspace_root/target/$rust_target" \
      libiot_app_ffi.a \
      libiot_app_ffi.so
    ;;
  ios-sim-arm64)
    build_ios aarch64-apple-ios-sim ios-simulator-arm64
    ;;
  ios-device-arm64)
    build_ios aarch64-apple-ios ios-device-arm64
    ;;
  *)
    usage
    ;;
esac
