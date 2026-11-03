//! # iot-device
//!
//! Device-side SDK orchestration: the protocol Router validates first, then a
//! DeviceBehavior applies the side effect and decides whether a final Response
//! and Events are sent.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod behavior;
mod runtime;
mod virtual_io;

pub use behavior::{AppliedRequest, BehaviorError, DeviceBehavior};
pub use runtime::{DevicePoll, DeviceRuntime};
pub use virtual_io::{FixtureState, JobState, MachineState, PeripheralState, VirtualIo};
