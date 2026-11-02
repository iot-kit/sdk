# M0 真机 Bring-up

## 目标

在没有网络和 Rust SDK 参与的情况下，确认 ESP32-S3、板载存储、ILI9341、
XPT2046 和最小状态页能独立启动。M0 的成功标准是硬件证据，不用日志代替
屏幕目视结果，也不把状态桩写成协议闭环。

## 硬件与接线

| 信号 | GPIO | 说明 |
| --- | ---: | --- |
| SPI MOSI | 11 | LCD 与触摸共享 |
| SPI MISO | 13 | LCD 与触摸共享 |
| SPI SCLK | 12 | LCD 与触摸共享 |
| ILI9341 CS | 10 | 独立片选 |
| ILI9341 DC | 5 | 命令/数据 |
| ILI9341 RST | 4 | 复位 |
| ILI9341 BL | 6 | 高电平点亮 |
| XPT2046 CS | 7 | 独立片选 |
| XPT2046 IRQ | 8 | 低有效，内部上拉 |

板卡为 ESP32-S3-DevKitC N16R8：16 MB flash、8 MB Octal PSRAM、Xtensa
LX7、双核。USB 串口为 `/dev/cu.usbserial-1120`。

## 实现结构

- `display_init()` 直接发送 ILI9341 初始化命令，不经过 LVGL 或面板框架的
  具体芯片驱动。SPI2 初始频率为 20 MHz。
- 240x320 RGB565 画布为 153,600 字节，优先放在 PSRAM。刷新时逐 16 行转换
  为大端字节序，写入 7,680 字节的内部 DMA 缓冲，再通过 `esp_lcd_panel_io`
  发送。
- `touch_init()` 在同一个 SPI2 总线上添加 1 MHz 的 XPT2046 设备。IRQ 为低
  时读取 Z1、Z2、X、Y，各轴取 5 个有效样本的均值。
- 电阻触摸的原始范围暂设为 200..3900，并从 0..1000 归一化到当前屏幕尺寸。
  实际方向需要通过 `menuconfig` 的 swap/invert 选项校准。
- `ui_render()` 是直接写画布的简单状态页；按下和松开都会重绘。
- `transport_init()` 只设置状态文案，`transport_feed_rx()` 返回
  `ESP_ERR_NOT_SUPPORTED`，`transport_poll_tx()` 返回 0。

## 构建与烧录证据

本机执行：

```bash
source /Users/qy/code/my-github/quickapp-kit-ai/quickapp-embedded/quickapp-device-esp32/activate.sh
idf.py -B build build
idf.py -p /dev/cu.usbserial-1120 flash
```

构建结果：

- ESP-IDF v5.4-dirty，目标 `esp32s3`。
- 编译和链接成功，`-Wall -Wextra -Werror` 通过。
- 应用镜像 `0x413b0` 字节，factory 分区 `0x300000` 字节，剩余约 92%。

烧录结果：

- esptool 识别 `ESP32-S3 (QFN56) revision v0.2`。
- 识别 `Embedded PSRAM 8MB (AP_3v3)` 和 16 MB flash 配置。
- bootloader、partition table、application 均写入成功，三个镜像哈希校验通过。

## 启动日志证据

串口启动时观察到以下关键信息：

```text
boot.esp32s3: SPI Flash Size : 16MB
esp_psram: Found 8MB PSRAM device
esp_psram: SPI SRAM memory test OK
board: mac=44:B1:76:A4:4C:CC device_id=IOTKIT-A44CCC
board: flash=16777216 bytes psram=8388608 bytes
display: ILI9341 240x320 MOSI=11 MISO=13 SCLK=12 CS=10 DC=5 RST=4 BL=6
display: ready: spi=20000000 Hz canvas=153600 bytes chunk=7680 bytes
transport: wifi=NOT CONFIGURED mqtt=FFI STUB ffi_attached=0
transport: network and protocol paths are status stubs in M0
touch: XPT2046 ready: CS=7 IRQ=8 SPI=1000000 Hz raw_range=200..3900
app: status page visible; touch diagnostics are active
```

上述日志证明驱动初始化和主循环启动；其中 `status page visible` 是软件流程
完成节点，不单独证明面板实际显示正确。

## 验收状态

| 项目 | 状态 | 证据 / 待办 |
| --- | --- | --- |
| ESP32-S3 启动 | 通过 | 串口启动日志、芯片与 MAC 信息 |
| 16 MB flash | 通过 | bootloader 日志、烧录参数 |
| 8 MB Octal PSRAM | 通过 | PSRAM 型号、容量和 self-test |
| ILI9341 驱动初始化 | 通过 | 初始化无错误，刷新流程启动 |
| 状态页实际可见 | 待真机目视 | 检查标题、状态带、device ID、footer |
| XPT2046 驱动初始化 | 通过 | SPI 设备挂载和 IRQ 配置日志 |
| 触摸按下原始 ADC | 待物理操作 | 按下时应出现 `press raw_x=... raw_y=... z1=... z2=...` |
| 触摸松开与计数 | 待物理操作 | 松开应出现 `release ...`，状态页计数增加 |
| 坐标方向与精度 | 待校准 | 用四角触摸确定 swap/invert，必要时调整 raw range |
| WiFi/MQTT/FFI | 非 M0 范围 | 当前明确为状态桩 |

## 调试

`idf.py monitor` 中应能看到触摸按下、松开及状态页刷新日志。电阻触摸屏需要
实际按下才能验证 IRQ、XPT2046 事务和坐标映射；仅看到 `XPT2046 ready`
不能替代这一项。

若屏幕不亮，先检查背光高电平、RST 和 SPI 接线；若颜色或方向异常，再检查
`CONFIG_IOTKIT_LCD_INVERT` 和 ILI9341 MADCTL。若触摸坐标颠倒，使用
`CONFIG_IOTKIT_TOUCH_SWAP_XY`、`CONFIG_IOTKIT_TOUCH_INVERT_X/Y` 调整，
不要通过伪造状态事件绕过校验。
