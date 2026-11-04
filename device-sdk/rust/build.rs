fn main() {
    if std::env::var_os("CARGO_FEATURE_MQTT").is_none() {
        return;
    }

    let c_root = std::path::Path::new("../c");
    for source in [
        "src/iot_device.c",
        "src/iot_gcode.c",
        "src/iot_projection.c",
        "src/iot_runtime.c",
        "include/iot_device.h",
        "src/iot_frame.h",
        "src/iot_gcode.h",
        "src/iot_runtime_internal.h",
    ] {
        println!("cargo:rerun-if-changed={}", c_root.join(source).display());
    }

    cc::Build::new()
        .include(c_root.join("include"))
        .include(c_root.join("src"))
        .files([
            c_root.join("src/iot_device.c"),
            c_root.join("src/iot_gcode.c"),
            c_root.join("src/iot_projection.c"),
            c_root.join("src/iot_runtime.c"),
        ])
        .std("c99")
        .warnings(true)
        .extra_warnings(true)
        .compile("iot-device-c");

    #[cfg(unix)]
    println!("cargo:rustc-link-lib=m");
}
