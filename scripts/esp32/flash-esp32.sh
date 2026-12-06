#!/usr/bin/env bash
set -euo pipefail

xt_device_script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
device_root="$(cd "${xt_device_script_dir}/../.." && pwd)"

project_dir="${device_root}"
port="${ESP32_PORT:-}"
esp_idf_dir="${ESP_IDF_DIR:-${IDF_PATH:-}}"
idf_tools_path="${IDF_TOOLS_PATH:-${HOME}/.espressif}"
run_monitor=1
build_only=0

usage() {
    cat <<EOF
Usage: $(basename "$0") [options]

Build, flash, and monitor an ESP-IDF project with the XT-Line toolchain.

Options:
  -p, --port PORT          Serial port (defaults to ESP32_PORT)
  -C, --project-dir DIR    ESP-IDF project directory (defaults to this device repository)
      --no-monitor         Build and flash, then exit
      --build-only         Build only; do not access the serial port
  -h, --help               Show this help

Environment overrides:
  ESP_IDF_DIR              ESP-IDF source directory (or active IDF_PATH)
  ESP32_PORT              Serial port for hardware checks or flashing
  IDF_TOOLS_PATH           Espressif tools directory (default: ~/.espressif)

The ESP-IDF environment is activated only in this script process. It does not
modify PATH in the caller, ~/.zshrc, or Cargo configuration.
EOF
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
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
        --no-monitor)
            run_monitor=0
            shift
            ;;
        --build-only)
            build_only=1
            shift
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

if [ "${build_only}" -eq 1 ] && [ "${run_monitor}" -eq 0 ]; then
    die "--build-only and --no-monitor cannot be used together"
fi

if [ "${project_dir#/}" = "${project_dir}" ]; then
    project_dir="$(pwd)/${project_dir}"
fi

[ -d "${project_dir}" ] || die "project directory not found: ${project_dir}"
[ -f "${project_dir}/CMakeLists.txt" ] || die "not an ESP-IDF project (missing CMakeLists.txt): ${project_dir}"
[ -n "${esp_idf_dir}" ] || die "set ESP_IDF_DIR to your ESP-IDF checkout or activate IDF_PATH"
[ -f "${esp_idf_dir}/export.sh" ] || die "ESP-IDF export.sh not found: ${esp_idf_dir}/export.sh"
[ -d "${idf_tools_path}" ] || die "IDF_TOOLS_PATH not found: ${idf_tools_path}"

if [ "${build_only}" -eq 0 ]; then
    [ -n "${port}" ] || die "select a serial port with --port or ESP32_PORT"
    [ -e "${port}" ] || die "serial port not found: ${port}"
fi

activate_esp_idf() {
    local xt_device_start_dir="$PWD"

    export IDF_TOOLS_PATH="${idf_tools_path}"
    export IDF_SKIP_CHECK_SUBMODULES=1
    export ESP_IDF_LEGACY_EXPORT=1

    cd "${esp_idf_dir}"
    set +u
    # shellcheck disable=SC1091
    source ./export.sh
    local source_status=$?
    set -u
    cd "${xt_device_start_dir}"

    return "${source_status}"
}

printf 'Activating ESP-IDF from %s\n' "${esp_idf_dir}"
if ! activate_esp_idf; then
    die "failed to activate ESP-IDF; run: ESP_IDF_DIR='${esp_idf_dir}' IDF_TOOLS_PATH='${idf_tools_path}' '$(dirname "$0")/check-esp32.sh'"
fi

command -v idf.py >/dev/null 2>&1 || die "idf.py is not available after activating ESP-IDF"

cd "${project_dir}"

printf 'Project: %s\n' "${project_dir}"
printf 'Build:   idf.py -B build build\n'
idf.py -B build build

if [ "${build_only}" -eq 1 ]; then
    printf 'Build complete. No serial port was accessed.\n'
    exit 0
fi

printf 'Flash:   idf.py -B build -p %s flash\n' "${port}"
idf.py -B build -p "${port}" flash

if [ "${run_monitor}" -eq 1 ]; then
    printf 'Monitor: idf.py -B build -p %s monitor\n' "${port}"
    printf 'Press Ctrl-] to exit the monitor.\n'
    idf.py -B build -p "${port}" monitor
else
    printf 'Flash complete; monitor skipped (--no-monitor).\n'
fi
