# Studio 相机定位与 Qt IoT 接入 MVP

状态：待总架构审核，仅冻结一期契约与实施边界；本文件不代表 camera 已实现或真机已验证。

## 场景与范围

Cavo 一期在同一工程内完成：选择社区模板，获取设备工作区照片，在照片对应的毫米坐标中
布置多块材料上的文字、图案和图片，生成并预览 CAM，再经现有 IoT 链路下载、装载、启动，
展示真实进度与结果。手动操作与 AI 都调用同一宿主能力；AI 修改工程后仍走 `check ->
refresh`，不能绕过照片有效性、CAM 失效或设备状态检查。

本规格只覆盖：

- 拍照请求、异步状态、图像资产和断线恢复；
- 像素到设备毫米工作区的标定与照片定位有效性；
- Qt 6/QML 宿主调用现有 `iot-app` 的最小原生接缝；
- 照片定位与既有 job 下载、装载、加工状态的一致性。

不覆盖社区社交、账号体系、视频流、OCR、三维内雕、桌子装配、Flutter 应用同步交付或
ESP32。Electron 只作已验证行为参考，不是新实现结构。

## 已有事实与冻结边界

- `AppSdk` 已支持多 `DeviceHandle`、通用 `send(method, params)`、`recv/poll_all`、`close`
  及 Response/Event/Failed；业务动作继续是数据，不增加 capture/download 等专用 SDK API。
- 底层 `Session` 有 `reconnect_tick`，但当前 `AppSdk`/`DeviceDispatchService` 门面既不驱动或
  暴露该 tick，也不发连接状态事件；Qt adapter 不能据此假定自动重连已经发生或成功。
- C 虚拟设备已跑通单一状态源、HTTP 下载、loopback HTTP/WebSocket、MQTT 云授权和
  `job.state`/`jog.position` 快照，但没有 camera domain、照片或标定能力。
- classical 文档已有 camera 蓝图，完整 method 为 `device.camera.*`；当前 Router 未注册
  CameraDomain，调用 `device.camera.capture` 会得到 `MethodNotFound`。
- camera 是与主控平级的独立逻辑端点。它可与虚拟主控同进程运行，但必须使用独立
  `camera_id`/设备 principal，并由云侧绑定到 `device_id`，不能把 payload 内的 ID 当鉴权。
- Frame、Router、Domain trait、`device-sdk/rust/src`、cloud relay 和 App SDK 门面冻结。

## 主链路

```text
Qt/QML
  -> maker-sdk Qt host adapter
  -> iot-app worker (main handle + camera handle)
  -> MQTT -> maker-cloud Grant -> camera endpoint
  -> presigned PUT 直传图像到对象存储
  -> camera state/captured Event 只回元数据
  -> presigned GET 获取照片
  -> 标定变换到毫米工作区 -> 工程编辑 -> CAM
  -> 既有 main handle 下载/装载/启动 -> job.state
```

图像字节不进入 Frame、MQTT relay 或 cloud service；MQTT 只携带短元数据和短期预签名
URL。现有 cloud `PresignUpload`/`PresignDownload` 与 owner-scoped opaque `object_key` 作为
一期数据面基础，`image_id` 对应这个稳定不透明标识，URL 只是一段会过期的访问能力。
当前本机 S3 兼容存储就是该数据面，不引入另一套云产品。

权限与传输顺序固定为：

1. App 用现有登录身份/owner 调 `POST /v1/files/uploads`（或同一 cloud facade）申请
   `image/jpeg` 的短期 PUT，取得 `object_key`、URL、必需 headers 和 expiry。
2. App 以 `image_id=object_key` 发 capture；camera 只持有这次上传所需的短期 PUT，
   不持有对象存储长期凭据。预签名 URL 和 headers 不得进入普通日志。
3. camera 拍摄并按签名 headers 上传，确认 PUT 成功后才提交 ready/captured Event；上传
   超时、过期或内容校验失败必须提交 failed，不能先报 ready 再补传。
4. App 收到 ready 后用同一 owner 和 `object_key` 调 `POST /v1/files/downloads`；cloud
   先核对对象归属与存在性，再返回短期 GET。GET 过期后按 `image_id` 重签，不改工程引用。

## Camera 协议契约

以下均是 target 为 camera endpoint 的 Frame method。Frame source/target 是身份权威；
params 内的 `device_id`/`camera_id` 只用于关联，并须与云绑定一致。

### 拍摄与取消

`device.camera.capture` params：

```json
{
  "capture_id": "cap-uuid",
  "device_id": "A",
  "workspace_id": "bed-main",
  "image_id": "opaque-object-key",
  "upload": {
    "url": "https://object-store/presigned-put",
    "method": "PUT",
    "headers": {"Content-Type": "image/jpeg"},
    "expires_at": "2026-11-08T12:00:00Z"
  }
}
```

- `capture_id` 由宿主生成并在重试、Response、Event 和快照中保持稳定；同一 runtime 内
  重复 ID 必须幂等返回同一作业或明确冲突，不能拍出两张无法关联的图。
- Frame `request_id` 关联同步 accepted/failed Response；异步 Event 额外回带原始
  `request_id`。连接重建后 request ID 可重新计数，因此长期关联以 `capture_id` 为准。
- 成功 Response 只表示受理：`{accepted:"capture", capture_id, runtime_id}`，不表示
  图像已拍摄、上传或可用于定位。
- `device.camera.cancel {capture_id}` 只取消尚未 ready 的拍摄。终态必须由 state
  `cancelled` 或 `failed` 证明；断线和本地超时不能伪装成取消成功。
- `device.camera.get_status {}` 的 Response 后发送当前 `device.camera.state` 快照，并把
  request source 登记为后续 camera Event 的观察者。

### 权威状态与照片事件

`device.camera.state` 是权威状态，phase 取：

```text
idle -> capturing -> uploading -> ready
any active phase -> failed | cancelled
```

最小 shape：

```json
{
  "device_id": "A",
  "camera_id": "camera-A",
  "runtime_id": "camera-boot-7f2c",
  "device_seq": 18,
  "request_id": 41,
  "capture_id": "cap-uuid",
  "phase": "ready",
  "image": {
    "image_id": "opaque-object-key",
    "image_url": null,
    "content_type": "image/jpeg",
    "width_px": 1920,
    "height_px": 1080,
    "size_bytes": 245760,
    "sha256": "hex",
    "captured_at": "2026-11-08T11:59:42Z",
    "clock_quality": "synchronized"
  },
  "calibration": {},
  "placement_revision": "placement-27",
  "reason": null,
  "simulated": false
}
```

- `runtime_id` 在 camera 进程重启时变化；`device_seq` 在同一 runtime 内对提交状态单调
  增长。消费者按 `(camera_id, runtime_id, device_seq)` 去重，runtime 变化即清空旧水位。
- `device.camera.captured` 是 ready 的兼容终态通知，携带同一 device/camera/runtime/seq、
  原始 `request_id`、`capture_id`、`image`、`calibration` 和 `placement_revision`；UI 状态
  仍以 `camera.state` 为准。
- `image_url` 可省略或仅为短期 presigned GET，稳定身份是 `image_id`。宿主需要显示时
  通过 owner 授权重新签 GET，不能把过期 URL 存成工程资产身份。
- `reason` 仅 failed 非空，最少包含 `{code, message, retryable}`；不能只给无法处理的
  “unknown error”。cancelled 不是 failed，也不删除已经成功上传的对象。
- `captured_at` 必须声明时钟质量。时钟未同步时用 `unsynchronized`，宿主同时记录收到
  Event 的本地时间，不把不可信设备时间用于新旧判断。

## 图像定位与标定

工程和 CAM 使用设备定义的毫米 XY 工作坐标。照片只能通过明确的标定变换成为参考背景，
禁止把图片拉伸铺满工作区后宣称定位准确。

`calibration` 最小字段：

```json
{
  "calibration_id": "cal-A-12",
  "mode": "device_rectified",
  "status": "valid",
  "workspace_id": "bed-main",
  "workspace": {
    "width_mm": 500.0,
    "height_mm": 300.0,
    "origin": "device_profile",
    "axes": "device_profile"
  },
  "pixel_to_workspace_mm": [1,0,0, 0,1,0, 0,0,1],
  "calibration_asset_id": null,
  "valid_for": {
    "device_id": "A",
    "camera_id": "camera-A",
    "device_config_revision": "config-9"
  },
  "measured_error_mm": 0.4
}
```

- `device_rectified`：设备上传的图已校正，客户端直接应用齐次 3x3
  `pixel_to_workspace_mm`。
- `client_rectification_required`：上传原图；`calibration_asset_id` 必填，宿主先按经审核的
  标定资产校正，再应用同名矩阵。本规格不为此提前引入 OpenCV。
- `status` 为 `valid|stale|missing`。只有 valid 且设备、camera、workspace、配置 revision
  全匹配时才能生成依赖照片定位的 CAM；矩阵不可逆、尺寸不符或误差无依据均视为 invalid。
- 工作区原点、轴向、边界来自设备能力/profile，不能由 Qt 画布自行猜测；跨设备打开工程
  必须重新匹配 profile 与标定。

照片还绑定 `placement_revision`，表示本次材料/工作区摆放。设备明确上报工作区变化、
加工完成、相机/床配置变化或用户确认移动材料时，旧 revision 立即 stale。若硬件没有材料
移动传感依据，状态必须是 unknown/stale 并要求重新拍摄，不能靠 UI 时间戳猜“仍然准确”。

工程保存 `{image_id, capture_id, calibration_id, placement_revision, project_revision}`；照片
只作不参与加工的背景。新照片、标定/摆放失效或工程几何变化使旧 CAM stale。开始下发前
必须同时满足照片上下文有效、CAM 的 project revision 当前、设备能力仍匹配。

## 虚拟相机与真实证据

- 无硬件相机时，C 虚拟设备只能使用版本化样本图、固定设备 profile 和已知标定矩阵；
  Event 必须 `simulated=true`，资产和 UI 明示“模拟定位样本”。
- 虚拟验收验证协议、资产数据面、矩阵映射、失效和状态收敛，不等于真机相机精度验证。
- 没有样本/矩阵、上传失败或标定缺失时返回 failed；不得生成彩色占位图并报告 ready。
- 真机验收必须记录相机/设备/标定 revision、测试点和实测毫米误差。硬件与误差阈值尚未
  统一前，不作真机定位已完成的声明。

## Qt 原生接入

Qt/QML 不直接操作 MQTT、Rust 对象或 protocol Frame。最小路径是 maker-sdk 的 Qt host
adapter 包装现有 `iot-app`：

1. 一个专用 native worker 线程独占 `AppSdk` 和 `MqttTransport`；main 与 camera 使用
   两个独立 `DeviceHandle`，复用 `poll_all`。
2. 原生边界只有通用 `connect`、`send(handle, method, params_json)`、`poll/subscribe`、
   `close`；若架构审核决定补 reconnect/lifecycle hook，它也必须是所有 domain 共用的连接
   生命周期能力。若 iot-kit 提供 C ABI，只映射这些通用能力和既有 `AppMessage` JSON，
   不增加 camera/job 专用函数。
3. worker 把 Response/Event/Failed 经有界队列和 Qt queued signal 投递到主线程；QML
   订阅的是宿主状态模型。析构时先停止订阅，再 close handle、终止 worker 并丢弃旧
   generation 的晚到消息，禁止回调已销毁 QObject。
4. 当前门面不能通知“重连成功”。worker 只能在新建/重建 handle 的 `connect` 明确成功后，
   或未来经审核的通用 lifecycle 事件明确 restored 后，分别发送 camera/main 的
   `device.camera.get_status`/`device.device.get_status`；不能从 poll 静默、定时器或 MQTT
   状态自行编造成功。连接恢复且收到权威快照前 UI 保持恢复中，不重放 capture/start 等副作用。
5. 请求表以 `(handle, request_id)` 匹配 Response；camera 异步状态以 capture ID 和
   runtime/seq 收敛。断线让 pending request 显式 Failed，不把本地排队当设备已受理。

Qt 模块沿用已批准的 Core/GUI/QML/Quick 动态链接 LGPLv3 路线；本规格不新增 Qt 模块、
WebEngine、Quick 3D、OpenCV 或第三方依赖。具体 C ABI 产物归属和分发方式须与 maker-sdk
规格统一，不能复制 Electron napi bridge。

## 与加工状态的一致性

- camera ready 只证明图像资产与标定可用，不代表 CAM 或加工已完成。
- 下载/装载/启动继续使用 main handle 与既有 `device.job.*`。Response 只表示 accepted，
  UI 以 `job.state` 的 downloaded/loaded/running/finished/failed/cancelled 推进。
- 开始下发时固化 `{project_revision, cam_revision, capture_id, placement_revision}`。其中任一
  失效则阻止新 start；已运行的 job 不因 UI 失效假装取消，只能发真实 `job.cancel` 并等
  `job.state` 终态。
- camera 和 main 各自有 runtime/seq 水位；不能把两个 endpoint 的 seq 混成一个全局序号。

## 主要实现（审核后）

- protocol/classical：新增独立 CameraDomain 和 shape tests，只注册 `device.camera.*`；不改
  Frame、Router、Domain trait。
- C virtual runtime：增加独立 camera endpoint 状态机、已知标定样本、上传 host action、
  snapshot 和故障注入；不把图像字节放入 C Frame 队列。
- cloud/maker-cloud：复用 owner-scoped 文件预签名与现有 Grant；补 camera-main 绑定、
  camera principal/provision 和必要的 capability/profile 查询，不新增第二套对象存储。
- maker-sdk/Qt host：实现通用 iot-app native adapter、双 handle 生命周期、状态 reducer 与
  工程/CAM 失效联动；先经架构审核决定显式重建 handle，还是为 App SDK 补通用
  reconnect/lifecycle 能力；QML 只消费宿主模型。

## 验收

1. 协议 shape 覆盖 accepted、ready、failed、cancelled、get_status 快照、runtime 切换和
   seq 去重；camera 未实现时不得再把 MethodNotFound 当成功。
2. 图像 PUT/GET 走真实数据面，MQTT trace 无图像字节；下载内容的 size/hash 与 Event 一致。
3. 已知虚拟样本的控制点经矩阵映射到预期毫米坐标，误差在样本声明阈值内；错误矩阵、
   stale calibration 和 placement 变化均阻止 CAM/start。
4. 断线后通过显式重建 handle 或经审核的通用 lifecycle 确认恢复，camera/main 再分别通过
   快照收敛；恢复中不重复拍摄、不重复启动、不展示旧 runtime。
5. capture cancel/failure、上传过期、无相机、无标定都可见且不产生假照片。
6. Qt worker 销毁后无晚到回调，主线程无阻塞 MQTT/FFI；通用 send 可同时承载 camera 和 job。
7. 共享真实 broker/cloud + 虚拟相机验收必须标 simulated；真机相机单独按实测标定证据验收。

## 任务

- [ ] 总架构统一 camera endpoint/binding、设备 profile 坐标约定和标定资产格式。
- [ ] protocol 实现 CameraDomain 与最小 shape/vector 测试。
- [ ] cloud/provision 补 camera principal、main-camera 绑定与 owner-scoped image 资产流程。
- [ ] C 虚拟 camera 接入已知样本、上传 action、state/captured snapshot 和失败/取消。
- [ ] 总架构决定 App SDK 通用 reconnect/lifecycle 接缝：由 worker 显式重建 handle，或补
  domain 无关的 tick/连接状态；未决定前不宣称自动重连成功。
- [ ] maker-sdk/Qt host 接入通用 iot-app worker、订阅生命周期与工程/CAM 失效规则。
- [ ] 完成隔离协议/矩阵/生命周期检查，再由总架构安排共享云闭环；真机硬件另行验收。

## 待总架构统一

- camera principal/ID 命名、main-camera 云绑定和 capability/profile 的权威来源。
- 设备毫米坐标的 origin/axes、工作区边界、真机标定流程与允许误差。
- `client_rectification_required` 的 calibration asset 格式和由哪一层执行校正。
- camera 端如何取得/使用 presigned PUT headers，以及 ready 后 GET URL 的签发时机。
- iot-app 通用 C ABI 由 iot-kit 还是 maker-sdk 产出、动态库签名/分发与 Qt 宿主归属。
- `AppSdk` reconnect 由 Qt worker 显式 close/connect 重建 handle，还是由 SDK 暴露通用
  lifecycle 驱动与 restored/failed 状态；该决定不能引入 camera/job 专用 API。
- 相机时钟同步来源，以及没有材料移动传感器时 placement 失效的保守触发规则。
