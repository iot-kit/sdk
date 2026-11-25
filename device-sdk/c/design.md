# C99 device runtime

## Scope

This directory is the C delivery/runtime implementation for the PC virtual
device. The C core owns the only mutable job, motion, position, and simulated
camera state; the Rust example is a thin host shell for MQTT, HTTP download and
camera upload I/O, WebSocket, and UI projection. The shared behavior and ordering contract lives in
[`../rust/examples/support/panel/runtime-contract.md`](../rust/examples/support/panel/runtime-contract.md).

ESP32 delivery is outside this change. The existing `esp-idf` component
registration remains a future integration seam, not a claim that the virtual
runtime has been validated on ESP32.

## Domains

- `src/iot_device.c` and `src/iot_frame.h`: bounded Frame JSON codec and the
  direct-field JSON scanner used at the ABI boundary.
- `src/iot_runtime.c`: serialized command handling, monotonic ticks, host
  actions, job phases, jog integration, simulated plan execution, and the
  camera capture/upload state machine.
- `src/iot_gcode.c`: bounded parser for the supported maker-desktop G-code
  subset and the resulting motion plan.
- `src/iot_projection.c`: Responses, compatibility Events, authoritative
  `job.state` / `jog.position` / `camera.state` projections, endpoint-specific
  observers, and snapshot JSON.
- `include/iot_device.h`: public C ABI for frame input/output, host callbacks,
  ticks, and diagnostic snapshots.
- `tests/vector_runner.c` and `tests/runtime_test.c`: protocol vectors plus the
  deterministic runtime scenario, including the real maker-desktop raster
  sample and a surface-bound virtual-profile engraving job through guarded
  download, load, start, and authoritative completion.

Transport remains outside C. MQTT and browser commands both arrive as the same
Frame shape, while downloads and camera PUT uploads cross explicit
host-action/callback seams. Main and camera are independent principals and may
be hosted by the same process without sharing identity, sequence, or observers.

## Memory and ownership

Production C uses one static device instance, fixed-capacity observer/output/
host-action queues, and a fixed motion plan of at most 2048 segments. It does
not allocate heap memory or retain caller buffers. Polled frame bytes remain
owned by the runtime until the next poll. Error strings are borrowed and
`iot_device_free_string` remains a no-op.

The Rust host bounds downloaded G-code at 16 MiB before passing a borrowed byte
slice to the synchronous load callback. Camera upload actions borrow the fixed
fixture path plus the exact URL and signed-header JSON stored by C; the host
copies them before starting asynchronous I/O. The C parser bounds JSON depth,
Frame size (8 MiB), line length, segment count, and output frame capacity.

## Supported behavior

The runtime implements download, load, start, cancel, continuous jog, stop,
explicit simulated home, status snapshot/observer registration, download
progress, explicit failure, and time-scaled G-code simulation. The parser accepts comments, `G21`, `G90`,
`G0`/`G1`, `X`/`Y`/`Z`/`F`/`S`, `M3`/`M4`/`M5`, `M8`/`M9`, and return-to-origin
motion. Unsupported motion modes and words fail the job explicitly; this is
not a general-purpose or xTool-dialect interpreter.

Home is authoritative position state, not a coordinate shortcut. It starts at
`unknown` on every boot, commits `homing`, and completes deterministically as
`homed` after 500 ms of injected monotonic time; failure carries an escaped
reason. It is mutually exclusive with jog and running jobs, and its simulated
zero never claims physical limit-switch confirmation.

The camera endpoint implements `capture`, `cancel`, and `get_status` with its
own runtime ID, monotonically increasing sequence, and observer set. Capture
transitions through `capturing` and `uploading`; `ready` and the compatibility
`captured` event are committed only after `iot_device_camera_upload_complete`.
Upload failures become structured `failed` state, cancellation is distinct,
and a late success callback after cancellation is rejected. Repeating the same
capture ID is idempotent within the runtime.

The versioned fixture is
`fixtures/camera/bed-main-v1.jpg`: a deterministic 500 x 300 JPEG paired with
an identity pixel-to-workspace matrix over a 500 x 300 mm bed. Its state is
always `simulated=true` with conservative `unsynchronized` clock quality. It
validates the `device_rectified` data and coordinate contracts only; it is not
physical-camera accuracy evidence and does not use OpenCV.

## Validation and build

The Frame parser rejects malformed or duplicate required fields, nested fields
masquerading as direct params, embedded NUL strings at the C boundary, invalid
request/event IDs, and oversized input. Unknown methods remain valid Frames
and receive a structured protocol error from the runtime.

From the SDK repository root:

```sh
cmake -S device-sdk/c -B /tmp/iot-device-c-build -DCMAKE_BUILD_TYPE=Debug
cmake --build /tmp/iot-device-c-build
ctest --test-dir /tmp/iot-device-c-build --output-on-failure
```

The Rust `mqtt` feature also compiles these C sources through `build.rs`; no
separate installed C library is required for the panel example.
