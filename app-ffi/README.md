# iot-app C ABI

`iot-app-ffi` is the generic native boundary owned by `iot-kit/sdk`. It exposes only
`connect`, `send(method, params)`, `recv`, and `close`; Qt/QML state models remain in
maker-desktop and no business action is added to this ABI.

The library owns one MQTT connection per app principal and multiplexes main/camera
handles by the Frame source address. Call every function for an `iot_app` from one
dedicated native worker thread. The complete ownership, error, cancellation, and
explicit reconnect contract is in [`include/iot_app.h`](include/iot_app.h).

Build and compile a Qt-consumable native library/header pair:

```sh
cargo build -p iot-app-ffi --release
cc -std=c99 -I app-ffi/include -c app-ffi/smoke/smoke.c -o /tmp/iot-app-smoke.o
```

On macOS the dynamic library is `target/release/libiot_app_ffi.dylib`; Linux uses
`libiot_app_ffi.so`, and static consumers use `libiot_app_ffi.a`.
