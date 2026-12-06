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
- `touch_init()` 在同一个 SPI2 总线上添加 1 MHz 的 XPT2046 设备，并配置
  IRQ 双边沿触发。触摸活跃时每 20 ms 采样，空闲时每 200 ms 兜底采样；
  每个样本读取 Z1、Z2、X、Y，各轴取 5 次有效样本的均值。
- 电阻触摸的原始范围设为 500..3800，Z1 阈值为 80。候选状态连续稳定
  40 ms 后才发布按下或松开，并从 0..1000 归一化到当前屏幕尺寸。
- 四角实按确认 X 随左到右增大、Y 随上到下增大，因此
  `SWAP_XY`、`INVERT_X`、`INVERT_Y` 均保持关闭。
- `ui_render()` 是直接写画布的简单状态页；按下和松开都会重绘。
- 本阶段的传输层只负责状态展示和触摸事件计数；M1 已将 WiFi/MQTT、
  Frame 边界和 Rust FFI 接入 `transport`，其验收见
  [transport-boundary](transport-boundary.md)。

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
- 应用镜像 `0x83d30` 字节，factory 分区 `0x300000` 字节，剩余约 83%。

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
transport: WiFi SSID is not configured
touch: XPT2046 ready: CS=7 IRQ=8 SPI=1000000 Hz raw_range=500..3800
app: status page visible; touch diagnostics are active
```

上述日志证明驱动初始化和主循环启动；其中 `status page visible` 是软件流程
完成节点，不单独证明面板实际显示正确。

## 触摸四角证据

用户已实际按压四角，确认触摸能够触发并松开。串口诊断日志记录的原始值如下：

| 角 | raw_x | raw_y | Z1 | Z2 |
| --- | ---: | ---: | ---: | ---: |
| 左上 | 687 | 553 | 319 | 1302 |
| 右上 | 3595 | 620 | 1272 | 1982 |
| 右下 | 3561 | 3671 | 2191 | 3597 |
| 左下 | 582 | 3712 | 591 | 3419 |

这组数据来自软件日志，方向结论由四个实按位置与日志值共同确认。上述
映射坐标是在旧原始范围 200..3900 下得到的；最终范围 500..3800 下尚未重新
采集映射坐标，因此不把计算预计值写成实测值。

## 验收状态

| 项目 | 状态 | 证据 / 待办 |
| --- | --- | --- |
| ESP32-S3 启动 | 通过 | 串口启动日志、芯片与 MAC 信息 |
| 16 MB flash | 通过 | bootloader 日志、烧录参数 |
| 8 MB Octal PSRAM | 通过 | PSRAM 型号、容量和 self-test |
| ILI9341 驱动初始化 | 通过 | 初始化无错误，刷新流程启动 |
| 状态页实际可见 | 待真机目视 | 检查标题、状态带、device ID、footer |
| XPT2046 驱动初始化 | 通过 | SPI 设备挂载和 IRQ 配置日志 |
| 触摸按下原始 ADC | 通过 | 用户四角实按，诊断日志记录 raw/Z1/Z2 |
| 触摸松开 | 通过 | 用户实按后松开，软件发布松开状态 |
| 坐标方向 | 通过 | 四角 raw 数据确认无需 swap/invert |
| 坐标映射精度 | 已调整 | 新范围下尚未重新采集末版映射坐标 |
| WiFi/MQTT/FFI | 构建通过 | 联网闭环待在本地配置后验证 |

## 调试

`idf.py monitor` 默认不打印触摸状态转换日志。临时诊断时可启用
`CONFIG_IOTKIT_TOUCH_DIAG_LOG_TRANSITIONS`，重新构建并烧录后再观察
`TOUCH STATE`；最终固件应关闭该选项。电阻触摸屏需要实际按下才能验证
IRQ、XPT2046 事务和坐标映射；仅看到 `XPT2046 ready` 不能替代这一项。

若屏幕不亮，先检查背光高电平、RST 和 SPI 接线；若颜色或方向异常，再检查
`CONFIG_IOTKIT_LCD_INVERT` 和 ILI9341 MADCTL。若触摸坐标颠倒，使用
`CONFIG_IOTKIT_TOUCH_SWAP_XY`、`CONFIG_IOTKIT_TOUCH_INVERT_X/Y` 调整，
不要通过伪造状态事件绕过校验。
