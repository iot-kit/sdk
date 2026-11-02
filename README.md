# IoT Kit Device M0

ESP32-S3 真机基础工程，用于验证设备启动、16 MB flash、8 MB Octal
PSRAM、ILI9341 显示和 XPT2046 电阻触摸。M0 不依赖 LVGL、QuickApp
runtime 或 Rust SDK。

## 当前边界

- 已验证：ESP-IDF 5.4 构建、USB 烧录、启动日志、板级信息、PSRAM
  self-test、LCD 初始化、XPT2046 初始化。
- 真机目视：状态页内容、颜色、方向和触摸坐标映射仍以
  [M0 bring-up](docs/specs/M0-bring-up.md) 的验收记录为准。
- 未实现：WiFi、MQTT、iot-sdk FFI、协议收发和业务指令。状态页会明确显示
  `WIFI NOT CONFIGURED` 与 `MQTT FFI STUB`。

## 硬件

| 模块 | 型号 / 资源 | 接线 |
| --- | --- | --- |
| MCU | ESP32-S3-DevKitC，N16R8 | 16 MB flash，8 MB Octal PSRAM |
| LCD | ILI9341，240x320 | CS 10，DC 5，RST 4，BL 6 |
| Touch | XPT2046 | CS 7，IRQ 8，低有效 |
| Shared SPI | SPI2 | MOSI 11，MISO 13，SCLK 12 |
| Serial | USB UART | `/dev/cu.usbserial-1120` |

## 构建与烧录

先激活本机 ESP-IDF 环境：

```bash
source /Users/qy/code/my-github/quickapp-kit-ai/quickapp-embedded/quickapp-device-esp32/activate.sh
idf.py -B build build
idf.py -p /dev/cu.usbserial-1120 flash
idf.py -p /dev/cu.usbserial-1120 monitor
```

板级 GPIO、屏幕尺寸、SPI 频率和触摸映射参数在
[`main/Kconfig.projbuild`](main/Kconfig.projbuild) 中配置。默认值对应当前
接线；修改硬件后通过 `idf.py menuconfig` 调整。

## 目录

- [`main/display.c`](main/display.c)：ILI9341 初始化、PSRAM 画布和 SPI
  DMA 分块刷新。
- [`main/touch.c`](main/touch.c)：XPT2046 采样、压力判断和坐标映射。
- [`main/ui.c`](main/ui.c)：无 LVGL 的状态页和诊断信息。
- [`main/transport.c`](main/transport.c)：M0 状态桩，不连接网络。
- [`docs/specs/M0-bring-up.md`](docs/specs/M0-bring-up.md)：接线、实测证据和
  验收状态。
- [`docs/specs/transport-boundary.md`](docs/specs/transport-boundary.md)：与
  后续 iot-sdk C ABI 的边界。
