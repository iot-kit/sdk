# C99 device SDK skeleton

## Scope

This directory is the D18 device delivery path. It is the seed of the single
C99 implementation shared by ESP32 and the PC virtual device. The first
milestone is intentionally narrow: Frame codec plus the public ABI shell. It
passes consistency vector groups 1 (`frame-roundtrip`) and 2
(`invalid-frames`) from `../../../protocol/vectors/v0.1.0`.

## Layers

- `src/iot_device.c`: public C ABI and the zero-I/O Frame codec. The Frame
  header is parsed and reconstructed; payload bytes remain opaque.
- `include/iot_device.h`: frozen same-shape ABI. Function names and status
  values match the Rust FFI contract.
- `tests/vector_runner.c`: consumes language-neutral protocol fixtures. It
  never embeds a second copy of expected frame bytes.
- `CMakeLists.txt`: PC test build with C99, `-Wall -Wextra -Werror`.
- `esp-idf/CMakeLists.txt`: component registration for the future ESP32 build.

Transport, session, request/response pairing, queue processing, and retries are
not implemented in this skeleton. `feed_rx` validates an input frame and then
returns a structured `SDK_ERROR`; valid runtime processing starts with the
later vector groups.

## Memory and ownership

The implementation uses no `malloc`, no third-party dependency, and at most
500 physical lines across the production C/H files. The public device handle
is a single static instance reset by `iot_device_new` and released by
`iot_device_free`. `IOT_DEVICE_ARENA_BYTES` is the compile-time fixed arena
and currently stores the validated config. It will hold inbound frame leases
when session processing lands. Error messages are static strings and
`iot_device_free_string` is therefore a no-op.

## Validation

JSON parsing is a bounded C99 parser with explicit depth and input limits.
Missing required Frame fields, malformed JSON, an event carrying
`request_id`, or a request/response without `request_id` is rejected. Method
lookup is separate from Frame decoding: an unknown method is a valid Frame
that resolves to `method_not_found`, matching the Rust oracle rather than
misclassifying it as a malformed frame. More than 8 MiB is rejected before
parsing. The current vector run covers eight roundtrip fixtures and four
invalid-frame cases.

## Build

```sh
cmake -S sdk/device-sdk/c -B sdk/device-sdk/c/build -DCMAKE_BUILD_TYPE=Debug
cmake --build sdk/device-sdk/c/build
ctest --test-dir sdk/device-sdk/c/build --output-on-failure
```

The next C milestone implements vector groups 3-4: request/response pairing
and bounded queue behavior. The two negative vectors remain untouched until a
future protocol decision changes D19.
