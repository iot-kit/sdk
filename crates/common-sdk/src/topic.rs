//! MQTT topic / principal 契约（iot-cloud spec-04 冻结，SDK 不得单方面改）。
//!
//! 本质：这是 app↔云↔device 能通的地基接缝。本模块把冻结契约**代码化为纯函数**——topic 构造、
//! ID 校验、principal 命名。纯逻辑、no_std 友好、无 IO，供 app/device 两面的传输实现共用
//! （共性沉 common，不在两面重复）。
//!
//! 冻结方向表（云居中，app↔device 必经云中转）：
//! | 方向       | 发布者 | publish topic          | 订阅 topic                |
//! |-----------|-------|------------------------|---------------------------|
//! | app 入云   | app   | `app/{app_id}/send`    | 云订阅 `app/+/send`        |
//! | 云→device | cloud | `iot/{device_id}/down` | device 订阅 `iot/{id}/down`|
//! | device 入云| device| `iot/{device_id}/up`   | 云订阅 `iot/+/up`          |
//! | 云→app    | cloud | `app/{app_id}/recv`    | app 订阅 `app/{app_id}/recv`|
//!
//! 硬规则（见各函数）：app 只碰 app/* 两条、device 只碰 iot/* 两条；无 wildcard、无直连旁路；
//! Frame.source 必须与 topic principal 一致（云会校验）。

use alloc::format;
use alloc::string::String;

/// ID 允许的最大长度（app_id / device_id，冻结契约）。
pub const MAX_ID_LEN: usize = 128;

/// ID 校验结果的错误原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdError {
    /// 空串。
    Empty,
    /// 超过 128 字符。
    TooLong,
    /// 含非法字符（只允许 A-Za-z0-9._:-）。
    IllegalChar,
    /// 首尾有空白。
    EdgeWhitespace,
}

/// 校验 app_id / device_id 是否符合冻结契约：
/// 非空、≤128 字符、仅 `A-Za-z0-9._:-`、无首尾空白。
///
/// 禁止字符显式含 `/ + #`（MQTT 通配/层级）与控制字符。ID 原样使用，不做 URL 编码或大小写归一。
pub fn validate_id(id: &str) -> Result<(), IdError> {
    if id.is_empty() {
        return Err(IdError::Empty);
    }
    if id.chars().count() > MAX_ID_LEN {
        return Err(IdError::TooLong);
    }
    // 首尾空白（含普通空格与其它 Unicode 空白）。
    let bytes = id.as_bytes();
    if bytes[0].is_ascii_whitespace() || bytes[bytes.len() - 1].is_ascii_whitespace() {
        return Err(IdError::EdgeWhitespace);
    }
    for c in id.chars() {
        let ok = c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-');
        if !ok {
            return Err(IdError::IllegalChar);
        }
    }
    Ok(())
}

// —— app 侧两条 topic（app-sdk 专用，绝不碰 iot/*）——

/// app 上行发布 topic：`app/{app_id}/send`（app → 云）。
pub fn app_send_topic(app_id: &str) -> String {
    format!("app/{app_id}/send")
}

/// app 下行订阅 topic：`app/{app_id}/recv`（云 → app）。
pub fn app_recv_topic(app_id: &str) -> String {
    format!("app/{app_id}/recv")
}

// —— device 侧两条 topic（device-sdk 专用，绝不碰 app/*）——

/// device 上行发布 topic：`iot/{device_id}/up`（device → 云）。
pub fn device_up_topic(device_id: &str) -> String {
    format!("iot/{device_id}/up")
}

/// device 下行订阅 topic：`iot/{device_id}/down`（云 → device）。
pub fn device_down_topic(device_id: &str) -> String {
    format!("iot/{device_id}/down")
}

// —— dynsec principal（连 broker 的 username，带类型前缀）——

/// app 的 broker username：`app:<app_id>`。
pub fn app_principal(app_id: &str) -> String {
    format!("app:{app_id}")
}

/// device 的 broker username：`device:<device_id>`。
pub fn device_principal(device_id: &str) -> String {
    format!("device:{device_id}")
}

/// MQTT QoS（冻结：QoS=1）。用常量固定，传输实现不得改。
pub const QOS: u8 = 1;

/// publish retained 标志（冻结：false）。
pub const RETAINED: bool = false;
