# iot-kit Rust SDK

`iot-kit/sdk` 按角色排布，根目录是 Rust workspace：

| 目录 | 内容 |
|---|---|
| `common-sdk/` | Rust，crate `iot-common`：Transport、Session、重连、Frame 传输与 IPC。 |
| `device-sdk/rust/` | Rust，crate `iot-device`：设备侧 Router 后置编排、VirtualIo、虚拟设备 examples 与 `iot-panel`。 |
| `device-sdk/c/` | C99 设备交付实现（CMake + 一致性向量）。 |
| `app-sdk/` | Rust，crate `iot-app`：应用侧多设备 handle、dispatch 与 IPC 门面。 |
| `device-ffi/` | Rust，crate `iot-device-ffi`：C ABI staticlib，过渡用。 |
| `cloud-sdk/` | Go module `github.com/iot-kit/sdk/cloud-sdk`：云侧核心库。 |
| `embedded/esp32/` | ESP32 静态库构建脚本与 idf_component。 |

## 快速验证

```sh
cargo build --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## 虚拟控制台

`iot-panel` 在同一进程运行真实 `AppSdk`、`DeviceRuntime<VirtualIo>` 和两条 MQTT 连接，仅监听
`127.0.0.1:8787`。

必需环境变量：

```sh
export IOT_TEST_BROKER_URL='mqtt://127.0.0.1:1883'
export IOT_TEST_APP_A_PASSWORD='<app:A password>'
export IOT_TEST_DEVICE_A_PASSWORD='<device:A password>'
```

可选 username 覆盖必须保持冻结 principal：

```sh
export IOT_TEST_APP_A_USERNAME='app:A'
export IOT_TEST_DEVICE_A_USERNAME='device:A'
```

启动：

```sh
cargo run -p iot-device --features mqtt --example iot-panel
```

打开 <http://127.0.0.1:8787/>。

## HTTP API

```sh
curl -s http://127.0.0.1:8787/api/state

curl -s -X POST http://127.0.0.1:8787/api/command \
  -H 'content-type: application/json' \
  -d '{"action":"jog"}'

curl -N http://127.0.0.1:8787/api/events
```

动作：`jog`、`stop`、`download`、`load`、`start`、`get_status`。job 从 empty 开始，完整链路为
`download -> load -> start`。

## 边界

- panel 只用于本机链路验收，不带鉴权，不得改为公网监听。
- MQTT 依赖只存在于 `iot-common/mqtt` 的 std 传输特性；common/device 的 no_std 核保持不变。
- 当前 panel 在 MQTT 断线后显示真实错误，不在 web 层实现第二套重连状态机。
