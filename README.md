# iot-kit SDK

`iot-kit/sdk` 按角色排布，根目录是 Rust workspace：

| 目录 | 内容 |
|---|---|
| `common-sdk/` | Rust，crate `iot-common`：Transport、Session、重连、Frame 传输与 IPC。 |
| `device-sdk/rust/` | Rust，crate `iot-device`：冻结设备核，以及承载网络和 UI adapter 的 examples。 |
| `device-sdk/c/` | C99 设备交付实现：有界 Frame、虚拟 runtime、G-code 模拟与一致性测试。 |
| `app-sdk/` | Rust，crate `iot-app`：应用侧多设备 handle、dispatch 与 IPC 门面。 |
| `app-ffi/` | Rust + C header，crate `iot-app-ffi`：Qt 等原生宿主使用的通用 app C ABI。 |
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

`iot-panel` 以 C runtime 作为设备、作业和坐标的唯一可变状态源。Rust example
只承载一条 device MQTT 连接、真实 HTTP(S) 下载、C ABI 和 loopback HTTP/WebSocket，
不再运行第二套 `VirtualIo` 状态机或内置 AppSdk。浏览器只连接本机 panel；设备 MQTT
仍经过真实 maker-cloud relay 与 Grant 授权路径。

必需环境变量：

```sh
export IOT_TEST_BROKER_URL='mqtt://127.0.0.1:1883'
export IOT_TEST_DEVICE_A_PASSWORD='<device:A password>'
```

可选配置：

```sh
export IOT_TEST_DEVICE_A_USERNAME='device:A'
export IOT_PANEL_ADDRESS='127.0.0.1:8787'
export IOT_PANEL_TIME_SCALE='5'
```

`IOT_TEST_DEVICE_A_USERNAME` 必须保持冻结 principal `device:A`，panel 地址必须是
loopback，`time_scale` 只加速显式标记为 simulated 的加工与坐标。

启动：

```sh
cargo run -p iot-device --features mqtt --example iot-panel
```

打开 <http://127.0.0.1:8787/>。

## Panel HTTP / WebSocket

页面通过 `GET /api/ws` 先收完整 snapshot，再收 C runtime 的实时完整小状态；它不轮询
或自行生成进度。`GET /api/state` 是同一事实源的只读诊断视图。自动化可用
`POST /api/command` 发送与 WebSocket 相同的 v1 command envelope：

```sh
curl -s http://127.0.0.1:8787/api/state

curl -s -X POST http://127.0.0.1:8787/api/command \
  -H 'content-type: application/json' \
  -d '{"v":1,"type":"command","id":"status-1","method":"device.device.get_status","params":{}}'
```

C runtime 会从预签名 URL 流式下载真实 HTTP(S) 字节，再解析受限的标准 G-code
子集并按同一单调时钟模拟加工。完整阶段为 `empty -> downloading -> downloaded ->
loading -> loaded -> running -> finished`；不支持的模式（包括 `G91`）明确进入
`failed`，不把 runtime 宣称为通用 G-code 解释器。详细边界见
[`device-sdk/c/design.md`](device-sdk/c/design.md) 和
[`runtime-contract.md`](device-sdk/rust/examples/support/panel/runtime-contract.md)。

## Cloud MQTT 有序入口

cloud-sdk 保留 Paho `SetOrderMatters(true)`，但 ordered callback 只复制 topic/payload
并非阻塞写入容量 256 的单 worker FIFO；relay 授权和同步下游 Publish 在 worker 中
执行，避免 callback 内等待 PUBACK 形成约 5 秒一条的循环阻塞。

成功入队后才手动 ACK。队列满时返回 `ErrIngressQueueFull`，用 Go 标准日志只记录
topic 与错误（不记录 payload 或凭据），随后 fail-closed：拒绝且不 ACK 后续入口，
drain 已接收 FIFO 后断开 channel，需重启服务。相同持久 ClientID 重启时 broker 可
重投未 ACK 消息；随机 ClientID 不承诺补投。正常 `Close` 同样先 drain 再断开。
该修复不改变协议核、relay 业务规则或 SDK 门面。

## 一期验收边界（2026-11-05）

- C CTest 亲验 `3/3`；隔离 MQTT + HTTP + WebSocket 命令级闭环亲验 `1/1`。
- protocol workspace 亲验 `33/33`。classical 只增加权威 `job.state`、运行时排序字段
  和 `jog.position` additive 字段；Frame、Router、Domain trait 未改。
- cloud-sdk Go 实际为 pass `59`、skip `12`、fail `0`，不是“71 全通过”；作者另跑过
  `go test -race ./...` 与 `go vet ./...`。
- 总架构已亲跑共享真实 native app A + maker-cloud 授权/S3 + C runtime：`ok=true`，
  六阶段到 `finished/100%`；61 条 job 与 5 条 position 的 MQTT/WS 状态精确匹配，
  `G91` 明确 failed，原生断连重连后的快照一致。
- `device-sdk/rust/src` 全程冻结、零差异；ESP32 未验证且不属于本轮交付。真实共享链路
  复现脚本固化在 maker-desktop，不在 SDK 复制第二套。

## 边界

- panel 只用于本机链路验收，不带鉴权，不得改为公网监听。
- MQTT 依赖只存在于 `iot-common/mqtt` 的 std 传输特性；common/device 的 no_std 核保持不变。
- panel 在 MQTT 断线后显示真实错误；浏览器 WebSocket 重连只重新读取 C snapshot，
  不在 web 层实现第二套设备状态机。
