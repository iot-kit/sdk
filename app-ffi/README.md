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

## Mobile packages

The mobile build script uses only installed Rust targets, the local Cargo cache,
and the platform toolchain. It never installs a target or dependency:

```sh
ANDROID_NDK_HOME=/path/to/ndk app-ffi/scripts/build-mobile.sh android-arm64
app-ffi/scripts/build-mobile.sh ios-sim-arm64
app-ffi/scripts/build-mobile.sh ios-device-arm64
```

Android defaults to API 24 and can be overridden with `ANDROID_API_LEVEL`. iOS
defaults to deployment target 15.0 and can be overridden with
`IOS_DEPLOYMENT_TARGET`. The packaged header and libraries are written to:

- `target/mobile/android-arm64-v8a/{include,lib}`
- `target/mobile/ios-simulator-arm64/{include,lib}`
- `target/mobile/ios-device-arm64/{include,lib}`

Android consumers normally package `libiot_app_ffi.so` under
`jniLibs/arm64-v8a`; its platform dependencies are `libc` and `libdl`. Static
consumers may use `libiot_app_ffi.a`. iOS consumers link `libiot_app_ffi.a` plus
the `Security` and `SystemConfiguration` frameworks. Device and simulator
archives are different platform slices and must not be substituted for each
other.

Every package uses the same [`include/iot_app.h`](include/iot_app.h). One native
worker thread must own an `iot_app` and all of its handles. Call `close` before
replacing a handle, release every returned byte value with `iot_app_free_bytes`,
and call `iot_app_free` only after the owning worker has stopped accessing it.
