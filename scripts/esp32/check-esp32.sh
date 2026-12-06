#!/usr/bin/env bash
set -uo pipefail

xt_device_script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
device_root="$(cd "${xt_device_script_dir}/../.." && pwd)"

project_dir="${device_root}"
port="${ESP32_PORT:-}"
esp_idf_dir="${ESP_IDF_DIR:-${IDF_PATH:-}}"
idf_tools_path="${IDF_TOOLS_PATH:-${HOME}/.espressif}"
default_ffi_lib="${device_root}/../sdk/dist/esp32/libiot_device_ffi.a"
ffi_lib="${device_root}/../sdk/dist/esp32/libiot_device_ffi.a"

ffi_lib="${FFI_LIB:-${default_ffi_lib}}"
failures=0

usage() {
    cat <<EOF
Usage: $(basename "$0") [options]

Check the ESP32-S3 build, flash, monitor, and Rust FFI prerequisites.

Options:
  -p, --port PORT          Serial port (defaults to ESP32_PORT)
  -C, --project-dir DIR    ESP-IDF project directory (defaults to this device repository)
      --ffi-lib FILE       Rust static library to inspect
  -h, --help               Show this help

Environment overrides:
  ESP_IDF_DIR              ESP-IDF source directory (or active IDF_PATH)
  ESP32_PORT              Serial port for hardware checks or flashing
  IDF_TOOLS_PATH           Espressif tools directory (default: ~/.espressif)
  FFI_LIB                  Rust static library path
EOF
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 2
}

need_value() {
    if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        die "option $1 requires a value"
    fi
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        -p|--port)
            need_value "$@"
            port="$2"
            shift 2
            ;;
        -C|--project-dir|--project)
            need_value "$@"
            project_dir="$2"
            shift 2
            ;;
        --ffi-lib)
            need_value "$@"
            ffi_lib="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown option: $1 (use --help)"
            ;;
    esac
done

if [ "${project_dir#/}" = "${project_dir}" ]; then
    project_dir="$(pwd)/${project_dir}"
fi
if [ "${ffi_lib#/}" = "${ffi_lib}" ]; then
    ffi_lib="$(pwd)/${ffi_lib}"
fi

ok() {
    printf '[ok]   %s\n' "$*"
}

fail() {
    failures=$((failures + 1))
    printf '[fail] %s\n' "$*"
}

fix() {
    printf '       fix: %s\n' "$*"
}

activate_esp_idf() {
    local xt_device_start_dir="$PWD"

    export IDF_TOOLS_PATH="${idf_tools_path}"
    export IDF_SKIP_CHECK_SUBMODULES=1
    export ESP_IDF_LEGACY_EXPORT=1

    cd "${esp_idf_dir}" || return 1
    set +u
    # shellcheck disable=SC1091
    source ./export.sh
    local source_status=$?
    set -u
    cd "${xt_device_start_dir}" || true

    return "${source_status}"
}

printf 'ESP32-S3 environment check\n'
printf 'Project: %s\n' "${project_dir}"
printf 'Port:    %s\n' "${port}"
printf 'ESP-IDF: %s\n' "${esp_idf_dir}"
printf 'FFI lib: %s\n\n' "${ffi_lib}"

if [ -z "${port}" ]; then
    printf '[skip] No serial port configured. Use --port or ESP32_PORT to check a board.\n'
elif [ -e "${port}" ]; then
    ok "serial port exists: ${port}"
else
    fail "serial port not found: ${port}"
    fix "connect the board, then list ports with: ls /dev/cu.*"
fi

if [ -d "${project_dir}" ] && [ -f "${project_dir}/CMakeLists.txt" ]; then
    ok "ESP-IDF project found: ${project_dir}"
else
    fail "ESP-IDF project or CMakeLists.txt missing: ${project_dir}"
    fix "check --project-dir or restore iot-kit/device"
fi

if [ -d "${idf_tools_path}" ]; then
    ok "IDF_TOOLS_PATH exists: ${idf_tools_path}"
else
    fail "IDF_TOOLS_PATH missing: ${idf_tools_path}"
    fix "set IDF_TOOLS_PATH to the directory containing the installed Espressif tools"
fi

if [ -n "${esp_idf_dir}" ] && [ -f "${esp_idf_dir}/export.sh" ]; then
    if activate_esp_idf; then
        ok "ESP-IDF environment activated"
    else
        fail "ESP-IDF export.sh failed: ${esp_idf_dir}/export.sh"
        fix "cd '${esp_idf_dir}' && ESP_IDF_LEGACY_EXPORT=1 source ./export.sh"
    fi
else
    fail "ESP-IDF export.sh missing or ESP_IDF_DIR unset"
    fix "set ESP_IDF_DIR to an ESP-IDF checkout that contains export.sh"
fi

if command -v idf.py >/dev/null 2>&1; then
    ok "idf.py available: $(command -v idf.py)"
else
    fail "idf.py is not available"
    fix "set ESP_IDF_DIR and verify that its export.sh can activate ESP-IDF"
fi

if cargo +esp --version >/dev/null 2>&1; then
    ok "cargo +esp available: $(cargo +esp --version 2>/dev/null)"
else
    fail "cargo +esp is not available"
    fix "espup install; if espup is missing: cargo install espup --locked"
fi

if target_list="$(rustc +esp --print target-list 2>/dev/null)"; then
    if grep -Fqx -- 'xtensa-esp32s3-none-elf' <<< "${target_list}"; then
        ok "Rust target exists: xtensa-esp32s3-none-elf"
    else
        fail "Rust target missing from +esp toolchain: xtensa-esp32s3-none-elf"
        fix "espup update --name esp; then rerun this check"
    fi
else
    fail "cannot query Rust targets with: rustc +esp --print target-list"
    fix "espup install; if espup is missing: cargo install espup --locked"
fi

if [ -f "${ffi_lib}" ]; then
    ok "FFI archive exists: ${ffi_lib}"

    nm_bin=""
    for candidate in xtensa-esp32s3-elf-nm llvm-nm nm; do
        if command -v "${candidate}" >/dev/null 2>&1; then
            nm_bin="$(command -v "${candidate}")"
            break
        fi
    done

    if [ -n "${nm_bin}" ]; then
        symbols="$("${nm_bin}" -g "${ffi_lib}" 2>/dev/null | awk '{print $NF}')"
        missing=""
        for symbol in \
            iot_device_feed_rx \
            iot_device_free \
            iot_device_free_string \
            iot_device_new \
            iot_device_poll_tx \
            iot_device_tick
        do
            if ! grep -Fqx -- "${symbol}" <<< "${symbols}"; then
                if [ -z "${missing}" ]; then
                    missing="${symbol}"
                else
                    missing="${missing}, ${symbol}"
                fi
            fi
        done

        if [ -z "${missing}" ]; then
            ok "FFI symbols complete: 6/6"
        else
            fail "FFI symbols missing: ${missing}"
            fix "'${device_root}/../sdk/embedded/esp32/build.sh'"
        fi
    else
        fail "no nm tool available to inspect FFI symbols"
        fix "activate ESP-IDF so xtensa-esp32s3-elf-nm is on PATH"
    fi
else
    fail "FFI archive missing: ${ffi_lib}"
    fix "'${device_root}/../sdk/embedded/esp32/build.sh'"
fi

printf '\n'
if [ "${failures}" -eq 0 ]; then
    printf 'All checks passed. Build-only smoke test:\n'
    printf "  '%s/flash-esp32.sh' --build-only\n" "${xt_device_script_dir}"
    exit 0
fi

printf '%d check(s) failed. Fix the commands above and rerun.\n' "${failures}"
exit 1
