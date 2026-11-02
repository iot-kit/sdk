#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk_root="$(cd "${script_dir}/../.." && pwd)"
dist_dir="${sdk_root}/dist/esp32"
archive="${dist_dir}/libiot_device_ffi.a"

cd "${sdk_root}"

cargo +esp build \
    -p iot-device-ffi \
    --target xtensa-esp32s3-none-elf \
    --no-default-features \
    --features alloc \
    -Z build-std=core,alloc \
    --release \
    --locked

mkdir -p "${dist_dir}"
install -m 0644 \
    "${sdk_root}/target/xtensa-esp32s3-none-elf/release/libiot_device_ffi.a" \
    "${archive}"

printf 'built %s (%s bytes)\n' "${archive}" "$(stat -f '%z' "${archive}")"
