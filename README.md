# iot-kit SDK

`iot-kit/sdk` 按角色排布，根目录是 Rust workspace：

| 目录 | 内容 |
|---|---|
| `common-sdk/` | Rust，crate `iot-common`：Transport、Session、重连、Frame 传输与 IPC。 |
| `device-sdk/rust/` | Rust，crate `iot-device`：冻结设备核，以及承载网络和 UI adapter 的 examples。 |
| `device-sdk/c/` | C99 设备交付实现：有界 Frame、虚拟 runtime、G-code 模拟与一致性测试。 |
| [`device-sdk/ffi/`](device-sdk/ffi/) | Rust，crate `iot-device-ffi`：C ABI staticlib。 |
| [`device-sdk/esp32/`](device-sdk/esp32/README.md) | ESP32-S3 固件、FFI 静态库构建脚本与 ESP-IDF 组件。 |
| `app-sdk/` | Rust，crate `iot-app`：应用侧多设备 handle、dispatch 与 IPC 门面。 |
| `app-ffi/` | Rust + C header，crate `iot-app-ffi`：Qt 等原生宿主使用的通用 app C ABI。 |
| `cloud-sdk/` | Go module `github.com/iot-kit/sdk/cloud-sdk`：云侧核心库。 |

## 快速验证

```sh
cargo build --workspace --all-targets --all-features
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## 虚拟控制台

`iot-panel` 以 C runtime 作为设备、作业、坐标和虚拟相机的唯一可变状态源。Rust example
承载 main/camera 两个独立 principal 的 MQTT 连接、真实 HTTP(S) 下载/上传、C ABI 和
loopback HTTP/WebSocket，不再运行第二套 `VirtualIo` 状态机或内置 AppSdk。浏览器只连接
本机 panel；设备 MQTT 仍经过真实 maker-cloud relay 与 Grant 授权路径。

预置身份模式使用：

```sh
export IOT_TEST_BROKER_URL='mqtt://127.0.0.1:1883'
export IOT_TEST_DEVICE_A_PASSWORD='<device:A password>'
export IOT_TEST_CAMERA_A_PASSWORD='<device:camera-A password>'
```

可选配置：

```sh
export IOT_TEST_DEVICE_A_USERNAME='device:A'
export IOT_TEST_CAMERA_A_USERNAME='device:camera-A'
export IOT_PANEL_DEVICE_NAME='Cavo Virtual Device A'
export IOT_PANEL_ADDRESS='127.0.0.1:8787'
export IOT_PANEL_TIME_SCALE='5'
```

两个 username 必须分别保持冻结 principal `device:A` 与 `device:camera-A`；二者是独立
身份和连接，即使由同一进程托管也不能共享认证。panel 地址必须是 loopback，`time_scale`
只加速显式标记为 simulated 的加工与坐标。

真实设备注册模式不设置上述 `IOT_TEST_*` 凭据，改为：

```sh
export IOT_PANEL_CLOUD_URL='http://127.0.0.1:8080'
export IOT_PANEL_IDENTITY_PATH='/absolute/private/path/iot-panel-identity.json'
```

该模式由 runtime 生成并以 Unix `0600` 文件稳定保存随机 device ID 和 256-bit secret。
浏览器不接触 secret，也不直接请求 Cloud。首次注册由本机 `POST /api/register {}` 显式触发；
成功后 runtime 使用 Cloud 返回且已核对身份的 broker 配置连接 MQTT、打开 boot session，
并每 15 秒以独立严格递增序号上报完整 runtime snapshot。重启复用已保存注册并只打开新
session，不把 heartbeat 变成重复注册。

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

curl -s -X POST http://127.0.0.1:8787/api/register \
  -H 'content-type: application/json' \
  -d '{}'
```

`GET /api/state` 还暴露设备显示名、`simulated=true`、provisioning/registration/claim、
camera MQTT capability、session/presence 和当前真实支持的方法列表。注册响应的 token/PIN/
expiry 只投影到 loopback API 供 UI 展示，不包含长期 secret；`GET /api/claim-qr.svg` 使用
锁定的 `qrcode 0.14.1` 编码冻结的 `cavo://device-claim/v1` envelope。session/presence 返回的
`claim_state` 是绑定事实源，`ready` 后 runtime 会清除已落盘的短期 claim code；不根据本地
code 是否存在猜测绑定。预置 principal 仍不冒充首次注册，模拟回零也不冒充物理限位确认。

C runtime 会从预签名 URL 流式下载真实 HTTP(S) 字节，再解析受限的标准 G-code
子集并按同一单调时钟模拟加工。完整阶段为 `empty -> downloading -> downloaded ->
loading -> loaded -> running -> finished`；不支持的模式（包括 `G91`）明确进入
`failed`，不把 runtime 宣称为通用 G-code 解释器。详细边界见
[`device-sdk/c/design.md`](device-sdk/c/design.md) 和
[`runtime-contract.md`](device-sdk/rust/examples/support/panel/runtime-contract.md)。
Desktop 的可执行作业编排、回零门控、断线终态未知规则和真实 fixture 见
[`studio-job-execution-mvp`](docs/spec/studio-job-execution-mvp/README.md)。

虚拟 camera 使用版本化 `device_rectified` JPEG 样本和固定像素到毫米矩阵。capture 依次
进入 `capturing -> uploading`，Rust host 使用请求中原样保留的预签名 URL 与 headers 执行
真实 PUT；只有成功 HTTP 响应回调 C 后才进入 `ready` 并发出 `device.camera.captured`。
上传失败、取消或晚到成功均不会产生假 ready。该样本显式 `simulated=true`，只验证协议、
数据面与坐标契约，不是真机定位精度证据。

`device.device.home {}` 是显式模拟回零：权威 `device.jog.position.homing` 从 `unknown`
进入 `homing`，在确定性 tick 后提交 `homed` 并把模拟坐标置零；失败为 `failed` 并带 reason。
回零不与 jog 或 running job 并发，重启恢复为 `unknown`，坐标为零本身绝不推断为 homed。

## Cloud MQTT 有序入口

cloud-sdk 保留 Paho `SetOrderMatters(true)`，但 ordered callback 只复制 topic/payload
并非阻塞写入容量 256 的单 worker FIFO；relay 授权和同步下游 Publish 在 worker 中
执行，避免 callback 内等待 PUBACK 形成约 5 秒一条的循环阻塞。

成功入队后才手动 ACK。队列满时返回 `ErrIngressQueueFull`，用 Go 标准日志只记录
topic 与错误（不记录 payload 或凭据），随后 fail-closed：拒绝且不 ACK 后续入口，
drain 已接收 FIFO 后断开 channel，需重启服务。相同持久 ClientID 重启时 broker 可
重投未 ACK 消息；随机 ClientID 不承诺补投。正常 `Close` 同样先 drain 再断开。
该修复不改变协议核、relay 业务规则或 SDK 门面。

## 一期验收边界（截至 2026-11-13）

- C CTest 亲验 `3/3`；iot-panel Rust 测试 `15/15`，其中隔离 MQTT + HTTP + WebSocket
  闭环包含真实 localhost camera PUT、上传字节校验与 ready 状态，并覆盖稳定私有身份、
  本机注册入口和 maker-cloud registration/session/presence 精确 DTO。
- protocol workspace 亲验 `44/44`。classical 增加 CameraDomain、home/job guard vectors、
  权威 `job.state`、运行时排序字段和 `jog.position` additive 字段；Frame、Router、
  Domain trait 未改。
- cloud-sdk Go 实际为 pass `59`、skip `12`、fail `0`，不是“71 全通过”；作者另跑过
  `go test -race ./...` 与 `go vet ./...`。
- 总架构已亲跑共享真实 native app A + maker-cloud 授权/S3 + C runtime：`ok=true`，
  六阶段到 `finished/100%`；61 条 job 与 5 条 position 的 MQTT/WS 状态精确匹配，
  `G91` 明确 failed，原生断连重连后的快照一致。
- `device-sdk/rust/src` 全程冻结、零差异；ESP32 未验证且不属于本轮交付。共享真实
  maker-cloud/S3 camera 授权闭环需要其服务凭据，未在本仓库冒充通过；本地隔离测试实际
  执行了 HTTP PUT，且 runtime 没有绕过上传成功的 ready 路径。

## 边界

- panel 只用于本机链路验收，不带鉴权，不得改为公网监听。
- MQTT 依赖只存在于 `iot-common/mqtt` 的 std 传输特性；common/device 的 no_std 核保持不变。
- panel 在 MQTT 断线后显示真实错误；浏览器 WebSocket 重连只重新读取 C snapshot，
  不在 web 层实现第二套设备状态机。
