# IoT Kit Device

ESP32-S3 真机基础工程，用于验证设备启动、16 MB flash、8 MB Octal
PSRAM、ILI9341 显示和 XPT2046 电阻触摸，并通过 WiFi、MQTT 和
`iot-device-ffi` 接入设备协议运行时。

## 当前边界

- 已验证：ESP-IDF 5.4 构建、USB 烧录、启动日志、板级信息、PSRAM
  self-test、LCD 初始化、XPT2046 初始化，以及触摸按下和松开。
- 触摸：四角实按已确认 X/Y 方向正确，不使用轴交换或反相；最终原始坐标范围
  为 500..3800，Z1 阈值为 80，去抖时间为 40 ms。
- 联网：WiFi、MQTT、topic 订阅、Frame 收发和 Rust FFI 适配代码已接入。
  当前本地 `sdkconfig` 未配置 WiFi/MQTT，因此尚未完成联网闭环验证。
- 触摸事件目前只更新状态页和触摸计数，不直接生成协议消息。
- 凭据只放在被忽略的本地 `sdkconfig` 中，不提交到仓库。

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
接线；修改硬件后通过 `idf.py menuconfig` 调整。WiFi SSID、MQTT broker、
设备 ID 和密码也在同一菜单中配置，生成的 `sdkconfig` 文件被 Git 忽略。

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
