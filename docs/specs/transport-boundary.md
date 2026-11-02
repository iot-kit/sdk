# Transport 边界

## M0 状态

M0 的 `transport` 模块是可编译、可展示的状态占位层，不是网络实现。

```text
WiFi: NOT CONFIGURED
MQTT: FFI STUB
ffi_attached: false
```

以下入口明确无效：

- `transport_feed_rx(data, length)` 返回 `ESP_ERR_NOT_SUPPORTED`。
- `transport_poll_tx(buffer, capacity)` 返回 0。
- `transport_tick()` 不执行网络或协议工作。

当前固件不包含 WiFi 凭据、MQTT client、topic 订阅、Rust 静态库符号或协议
编解码逻辑。状态页上的 `NOT CONFIGURED` 和 `FFI STUB` 必须保留，直到对应
能力真正接入并通过链路验证。

## 后续接入约束

1. `iot-sdk` 通过 C ABI 提供给 C 侧的边界时，应保持字节流输入、字节流输出
   与显式错误码，不在 `transport.c` 中复制协议语义。
2. MQTT 适配器负责连接、topic、重连和 TLS 策略；协议核不感知信道。
3. `transport_feed_rx()` 只负责把收到的字节交给 SDK；解码、合法帧判断和
   业务分派由 SDK/协议层完成。
4. `transport_poll_tx()` 只负责取出 SDK 待发字节；不得把硬件触摸事件直接
   当作协议消息。
5. 网络失败、未配置、连接中和协议错误必须可区分，不能用在线文案掩盖。

具体的 C ABI 名称、结构体布局和错误码尚未冻结；本文件记录边界，避免 M0
提前制造第四种协议接口。
