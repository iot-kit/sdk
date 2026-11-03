# Transport 边界

## 当前实现

`transport.c` 现在包含 ESP-IDF WiFi、MQTT 和 `iot-device-ffi` 适配，但
连接参数来自本地生成的、被 Git 忽略的 `sdkconfig`。

```text
WiFi: 状态页首帧显示后启动独立 worker；连接超时 15 秒，
      失败后按 2/4/8/16/30 秒退避
MQTT: 获取 IP 后启动，订阅 iot/<device>/down
Uplink: iot/<device>/up
FFI: iot_device_new / feed_rx / tick / poll_tx
```

当前实现约束：

- `transport_feed_rx(data, length)` 接收一个完整 Frame JSON，并复制到有界
  接收队列；协议解码、请求响应和事件生成由 Rust FFI 完成。
- `transport_start_network()` 在状态页首帧呈现后创建 `wifi-mgr` worker。
  WiFi 重连、连接超时和指数退避由该 worker 负责。
- `transport_tick()` 根据 WiFi 状态停止或启动 MQTT，把接收队列交给 FFI，
  并把 FFI 产生的 Frame 发布到 uplink topic。
- MQTT 用户名为 `device:<device ID>`，client ID 为
  `device-<device ID>`。设备 ID、app ID 和凭据都在 `Kconfig.projbuild`
  中配置。
- 下行 Frame JSON 上限由
  `CONFIG_IOTKIT_TRANSPORT_MAX_FRAME_BYTES` 控制，默认 16 KiB。
- 关闭 `CONFIG_IOT_DEVICE_FFI_ENABLED` 时，固件仍可构建和启动，传输层
  返回 `ESP_ERR_NOT_SUPPORTED`，不会启动联网路径。

当前本地配置没有 WiFi SSID 和 MQTT broker URI，因此真机启动会显示
`NO SSID CONFIGURED` / `BROKER NOT CONFIGURED`。设备会停留在离线路径并
记录退避重试，不会发起真实 WiFi 连接。联网和 MQTT 闭环仍未经真机验证。

## 接入约束

1. `iot-sdk` 通过 C ABI 提供给 C 侧的边界时，应保持字节流输入、字节流输出
   与显式错误码，不在 `transport.c` 中复制协议语义。
2. MQTT 适配器负责连接、topic、重连和认证；协议核不感知信道。
3. `transport_feed_rx()` 只负责把收到的完整 Frame 交给 SDK；解码、合法帧
   判断和业务分派由 SDK/协议层完成。
4. FFI 返回的 Frame 由 `transport_tick()` 取出并发布；不得把硬件触摸事件
   直接当作协议消息。
5. 网络失败、未配置、连接中和协议错误必须可区分，不能用在线文案掩盖。

具体 C ABI 名称、结构体布局和错误码以
[`iot_device.h`](../../../sdk/device-ffi/include/iot_device.h) 为准。
