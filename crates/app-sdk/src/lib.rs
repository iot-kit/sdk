//! # iot-app
//!
//! App-side SDK facade: handles isolate device Sessions, method + params remain
//! data, and the dispatch service exposes the JSON seam used by maker adapters.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod device;
mod dispatch;
mod ipc;

pub use device::{AppMessage, AppSdk, DeviceHandle, DevicePoll};
pub use dispatch::{DeviceDispatchService, DispatchAccepted};
pub use ipc::{AppIpcCommand, AppIpcReply};
