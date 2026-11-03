//! Local browser console for the real MQTT virtual-device round trip.
//!
//! Required environment:
//! - `IOT_TEST_BROKER_URL`: `mqtt://host:port` or `mqtts://host:port`
//! - `IOT_TEST_APP_A_PASSWORD`: password for dynsec principal `app:A`
//! - `IOT_TEST_DEVICE_A_PASSWORD`: password for dynsec principal `device:A`
//!
//! Optional identity checks:
//! - `IOT_TEST_APP_A_USERNAME`, default `app:A`
//! - `IOT_TEST_DEVICE_A_USERNAME`, default `device:A`
//!
//! Run with:
//! `cargo run -p iot-device --features mqtt --example iot-panel`
//!
//! Then open <http://127.0.0.1:8787/>.

#[path = "support/panel/mod.rs"]
mod panel;

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::thread;

use iot_app::AppSdk;
use iot_common::{MqttConfig, MqttTransport, ReconnectPolicy, Session};
use iot_device::{DeviceRuntime, VirtualIo};
use iot_proto_core::Addr;
use panel::model::{PanelHub, PanelSnapshot};
use panel::settings::PanelSettings;

const PANEL_ADDRESS: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 8787);

fn main() {
    if let Err(error) = run() {
        eprintln!("iot-panel: {error}");
        let mut source = error.source();
        while let Some(cause) = source {
            eprintln!("  caused by: {cause}");
            source = cause.source();
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let settings = PanelSettings::from_env()?;
    let broker = settings.broker.display_url();
    let app_addr = Addr::new("client", settings.app_id());
    let device_addr = Addr::new("device", settings.device_id());
    let hub = Arc::new(PanelHub::new(PanelSnapshot::connecting(
        broker.clone(),
        settings.app_id().to_string(),
        settings.device_id().to_string(),
    )));

    let mut app = AppSdk::new(app_addr.clone());
    let handle = app.connect(
        device_addr.clone(),
        Box::new(MqttTransport::new(
            MqttConfig::app(
                settings.app_id(),
                settings.broker.host.clone(),
                settings.broker.port,
            )
            .with_credentials(settings.app_username.clone(), settings.app_password.clone())
            .with_tls(settings.broker.tls),
        )),
    )?;

    let mut device = DeviceRuntime::new(
        Session::new(
            device_addr,
            app_addr,
            Box::new(MqttTransport::new(
                MqttConfig::device(
                    settings.device_id(),
                    settings.broker.host,
                    settings.broker.port,
                )
                .with_credentials(settings.device_username, settings.device_password)
                .with_tls(settings.broker.tls),
            )),
            ReconnectPolicy::default(),
        ),
        iot_proto_classical::router(),
        VirtualIo::new(),
    );
    device.connect()?;

    hub.set_connected();
    hub.log(
        "system",
        "info",
        None,
        None,
        format!("MQTT app and device sessions connected to {broker}"),
    );

    let listener = panel::http::bind(PANEL_ADDRESS)?;
    let (commands, command_receiver) = panel::engine::channel();
    let http_hub = Arc::clone(&hub);
    let http_thread = thread::Builder::new()
        .name("iot-panel-http-listener".to_string())
        .spawn(move || panel::http::serve(listener, commands, http_hub))?;
    println!("iot-panel listening on http://{PANEL_ADDRESS}/");
    println!("broker: {broker}");
    panel::engine::run(app, device, handle, hub, command_receiver);
    match http_thread.join() {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err("HTTP server thread panicked".into()),
    }
}
