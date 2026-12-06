# IoT Kit ESP32-S3 固件

ESP32-S3 真机基础工程，用于验证设备启动、16 MB flash、8 MB Octal
PSRAM、ILI9341 显示和 XPT2046 电阻触摸，并通过 WiFi、MQTT 和
`iot-device-ffi` 接入设备协议运行时。

## 当前边界

- 已验证：ESP-IDF 5.4 构建、USB 烧录、启动日志、板级信息、PSRAM
  self-test、LCD 初始化、XPT2046 初始化，以及触摸按下和松开。
- 触摸：四角实按已确认 X/Y 方向正确，不使用轴交换或反相；最终原始坐标范围
  为 500..3800，Z1 阈值为 80，去抖时间为 40 ms。
- 联网：WiFi、MQTT、topic 订阅、Frame 收发和 Rust FFI 适配代码已接入。
  联网闭环验证需要本地 WiFi 和 MQTT 配置。
- 触摸事件目前只更新状态页和触摸计数，不直接生成协议消息。
- 凭据只放在被忽略的本地 `sdkconfig` 中，不提交到仓库。

## 硬件

| 模块 | 型号 / 资源 | 接线 |
| --- | --- | --- |
| MCU | ESP32-S3-DevKitC，N16R8 | 16 MB flash，8 MB Octal PSRAM |
| LCD | ILI9341，240x320 | CS 10，DC 5，RST 4，BL 6 |
| Touch | XPT2046 | CS 7，IRQ 8，低有效 |
| Shared SPI | SPI2 | MOSI 11，MISO 13，SCLK 12 |
| Serial | USB UART | 按本机识别出的设备端口配置 |

## 构建与烧录

将 `iot-kit/sdk` 和 `iot-kit/protocol` 放在同一父目录下，以满足 Cargo 的本地路径依赖。
安装 ESP-IDF 5.4 和 Espressif 工具，设置 `ESP_IDF_DIR` 指向 ESP-IDF checkout，
或复用已激活的 `IDF_PATH`。如果工具目录不是 `~/.espressif`，再设置 `IDF_TOOLS_PATH`。
安装提供 `xtensa-esp32s3-none-elf` target 的 `cargo +esp` 工具链。

在 `device-sdk/esp32/` 运行以下命令：

```bash
./build.sh
./scripts/esp32/check-esp32.sh
./scripts/esp32/flash-esp32.sh --build-only
```

`build.sh` 将 Rust FFI 构建为 SDK 根目录下的 `dist/esp32/libiot_device_ffi.a`。
首次构建 Rust 标准库依赖时需要访问 crates.io。环境检查脚本同时检查工具链和 FFI
符号，传入 `--port` 时也检查串口。固件输出在本目录的 `build/`。

烧录时使用 `./scripts/esp32/flash-esp32.sh --port /dev/cu.usbserial-XXXX`。
可用 `ESP32_PORT` 配置端口，或用 `--no-monitor` 在烧录完成后退出。
退出串口监视用 Ctrl-]。

板级 GPIO、屏幕尺寸、SPI 频率和触摸映射参数在
[`main/Kconfig.projbuild`](main/Kconfig.projbuild) 中配置。默认值对应当前
接线；修改硬件后通过 `idf.py menuconfig` 调整。WiFi SSID、MQTT broker、
设备 ID 和密码也在同一菜单中配置，生成的 `sdkconfig` 文件被 Git 忽略。

`idf_component/` 公开 [`iot_device.h`](../ffi/include/iot_device.h)，并链接上述
静态库。固件组件通过 `REQUIRES idf_component` 使用它。关闭
`CONFIG_IOT_DEVICE_FFI_ENABLED` 可跳过静态库链接。

## 目录

- [`main/display.c`](main/display.c)：ILI9341 初始化、PSRAM 画布和 SPI
  DMA 分块刷新。
- [`main/touch.c`](main/touch.c)：XPT2046 采样、压力判断和坐标映射。
- [`main/ui.c`](main/ui.c)：无 LVGL 的状态页和诊断信息。
- [`main/transport.c`](main/transport.c)：WiFi/MQTT 适配、Frame 边界和
  `iot-device-ffi` 调用。
- [`docs/specs/M0-bring-up.md`](docs/specs/M0-bring-up.md)：接线、实测证据和
  验收状态。
- [`docs/specs/transport-boundary.md`](docs/specs/transport-boundary.md)：与
  iot-sdk C ABI 的当前边界。
