# ESP32-S3 静态库构建与 ESP-IDF 接入

这个目录只把现有 `iot-device-ffi` crate 构建为 ESP32-S3 静态库，并把产物接入
ESP-IDF。目录内不含协议、传输或应用逻辑。

## 工具链

- `espup 0.19.0`
- `cargo +esp 1.97.0-nightly (c980f4866 2026-06-30)`
- `rustc +esp 1.97.0-nightly (8ea53bcd7 2026-07-08)`
- Xtensa GCC `16.1.0`，来源 `esp-16.1.0_20260609`
- Rust target：`xtensa-esp32s3-none-elf`

构建入口显式使用 `cargo +esp`，不要求 `source ~/export-esp.sh`，也不修改当前
shell 的 `PATH`。

## 构建

```bash
iot-kit/sdk/embedded/esp32/build.sh
```

产物：

```text
iot-kit/sdk/dist/esp32/libiot_device_ffi.a
```

首次执行 `build-std` 时需要访问 crates.io 下载标准库构建依赖；之后会复用 Cargo
缓存。

## ESP-IDF 接入

在固件工程的顶层 `CMakeLists.txt` 中加入组件目录：

```cmake
list(APPEND EXTRA_COMPONENT_DIRS
    "${IOT_KIT_SDK}/embedded/esp32/idf_component")
```

调用 C ABI 的组件声明依赖：

```cmake
idf_component_register(
    SRCS "your_source.c"
    INCLUDE_DIRS "."
    REQUIRES idf_component
)
```

组件名由所在目录名决定，因此固件侧依赖写 `idf_component`。该组件公开
`iot_device.h` 的头文件路径，并提供名为 `iot_device_ffi` 的 IMPORTED 静态库
目标，指向 `dist/esp32/libiot_device_ffi.a`。关闭
`CONFIG_IOT_DEVICE_FFI_ENABLED` 可跳过静态库链接。

## 回退

删除 `embedded/esp32/` 和 SDK `.gitignore` 中的 `dist/` 规则；从固件工程移除
`EXTRA_COMPONENT_DIRS` 与 `idf_component` 依赖。生成文件只落在
`iot-kit/sdk/target/` 和 `iot-kit/sdk/dist/`。

回到宿主机的 std 构建时，使用 SDK 原有的 `cargo test` 与 `cargo build`，不要带
`+esp`。
