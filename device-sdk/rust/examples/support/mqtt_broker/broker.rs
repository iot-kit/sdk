use std::collections::BTreeSet;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::packet::{
    encode_connack, encode_pingresp, encode_puback, encode_publish, encode_suback, read_packet,
    write_packet, Packet,
};

const IO_POLL_INTERVAL: Duration = Duration::from_millis(20);
const READ_TIMEOUT: Duration = Duration::from_millis(50);

pub struct MockMqttBroker {
    port: u16,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl MockMqttBroker {
    #[allow(dead_code)]
    pub fn start(app_id: impl Into<String>, device_id: impl Into<String>) -> io::Result<Self> {
        Self::start_for_devices(app_id, [device_id.into()])
    }

    pub fn start_for_devices(
        app_id: impl Into<String>,
        device_ids: impl IntoIterator<Item = String>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let state = Arc::new(BrokerState::new(app_id.into(), device_ids));
        let stop = Arc::new(AtomicBool::new(false));

        let accept_state = Arc::clone(&state);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            run_accept_loop(listener, accept_state, accept_stop);
        });

        Ok(Self {
            port,
            stop,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MockMqttBroker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

struct BrokerState {
    app_id: String,
    device_ids: BTreeSet<String>,
    clients: Mutex<Vec<Arc<Client>>>,
    next_packet_id: AtomicU16,
}

impl BrokerState {
    fn new(app_id: String, device_ids: impl IntoIterator<Item = String>) -> Self {
        Self {
            app_id,
            device_ids: device_ids.into_iter().collect(),
            clients: Mutex::new(Vec::new()),
            next_packet_id: AtomicU16::new(1),
        }
    }

    fn add(&self, client: Arc<Client>) {
        lock(&self.clients).push(client);
    }

    fn remove(&self, client: &Arc<Client>) {
        lock(&self.clients).retain(|candidate| !ptr::eq(candidate.as_ref(), client.as_ref()));
    }

    fn forward_topic(&self, topic: &str, payload: &[u8]) -> Option<String> {
        let parts: Vec<_> = topic.split('/').collect();
        match parts.as_slice() {
            ["app", app_id, "send"] if *app_id == self.app_id => {
                let device_id = frame_target_device_id(payload)?;
                self.device_ids
                    .contains(device_id)
                    .then(|| format!("iot/{device_id}/down"))
            }
            ["iot", device_id, "up"] if self.device_ids.contains(*device_id) => {
                Some(format!("app/{}/recv", self.app_id))
            }
            _ => None,
        }
    }

    fn route(&self, sender: &Arc<Client>, topic: &str, payload: &[u8]) {
        let Some(destination) = self.forward_topic(topic, payload) else {
            return;
        };
        let recipients: Vec<_> = lock(&self.clients)
            .iter()
            .filter(|client| {
                !ptr::eq(client.as_ref(), sender.as_ref())
                    && lock(&client.subscriptions).contains(&destination)
            })
            .cloned()
            .collect();

        for recipient in recipients {
            let packet_id = self.allocate_packet_id();
            match encode_publish(&destination, payload, 1, packet_id) {
                Ok(packet) => recipient.write(&packet),
                Err(error) => eprintln!("mock MQTT broker publish encode failed: {error}"),
            }
        }
    }

    fn allocate_packet_id(&self) -> u16 {
        let mut candidate = self
            .next_packet_id
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some(if current == u16::MAX { 1 } else { current + 1 })
            })
            .unwrap_or(1);
        if candidate == 0 {
            candidate = 1;
            self.next_packet_id.store(2, Ordering::Relaxed);
        }
        candidate
    }
}

fn frame_target_device_id(payload: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(payload).ok()?;
    let marker = "\"target\":{\"role\":\"device\",\"id\":\"";
    let target = text.split_once(marker)?.1;
    target.split_once('"').map(|(device_id, _)| device_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_each_frame_to_its_target_device_topic() {
        let state = BrokerState::new(
            "desktop".to_string(),
            ["A".to_string(), "camera-A".to_string()],
        );
        let main =
            br#"{"source":{"role":"client","id":"desktop"},"target":{"role":"device","id":"A"}}"#;
        let camera = br#"{"source":{"role":"client","id":"desktop"},"target":{"role":"device","id":"camera-A"}}"#;
        assert_eq!(
            state.forward_topic("app/desktop/send", main).as_deref(),
            Some("iot/A/down")
        );
        assert_eq!(
            state.forward_topic("app/desktop/send", camera).as_deref(),
            Some("iot/camera-A/down")
        );
        assert_eq!(
            state.forward_topic("iot/camera-A/up", camera).as_deref(),
            Some("app/desktop/recv")
        );
    }
}

struct Client {
    writer: Mutex<TcpStream>,
    subscriptions: Mutex<BTreeSet<String>>,
}

impl Client {
    fn write(&self, packet: &[u8]) {
        if let Err(error) = write_packet(&mut lock(&self.writer), packet) {
            eprintln!("mock MQTT broker client write failed: {error}");
        }
    }
}

fn run_accept_loop(listener: TcpListener, state: Arc<BrokerState>, stop: Arc<AtomicBool>) {
    let mut client_threads = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let client_state = Arc::clone(&state);
                let client_stop = Arc::clone(&stop);
                client_threads.push(thread::spawn(move || {
                    if let Err(error) = handle_client(stream, &client_state, &client_stop) {
                        if !client_stop.load(Ordering::Relaxed) {
                            eprintln!("mock MQTT broker connection failed: {error}");
                        }
                    }
                }));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(IO_POLL_INTERVAL);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                if !stop.load(Ordering::Relaxed) {
                    eprintln!("mock MQTT broker accept failed: {error}");
                }
                break;
            }
        }
    }
    for handle in client_threads {
        let _ = handle.join();
    }
}

fn handle_client(
    mut reader: TcpStream,
    state: &Arc<BrokerState>,
    stop: &AtomicBool,
) -> io::Result<()> {
    reader.set_read_timeout(Some(READ_TIMEOUT))?;
    reader.set_nodelay(true)?;

    let Some(Packet::Connect { client_id }) = read_packet(&mut reader, stop)? else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "first MQTT packet was not CONNECT",
        ));
    };
    let _ = client_id;
    write_packet(&mut reader, &encode_connack(true))?;

    let writer = reader.try_clone()?;
    let client = Arc::new(Client {
        writer: Mutex::new(writer),
        subscriptions: Mutex::new(BTreeSet::new()),
    });
    state.add(Arc::clone(&client));
    let result = run_client_loop(&mut reader, state, stop, &client);
    state.remove(&client);
    result
}

fn run_client_loop(
    reader: &mut TcpStream,
    state: &BrokerState,
    stop: &AtomicBool,
    client: &Arc<Client>,
) -> io::Result<()> {
    while !stop.load(Ordering::Relaxed) {
        let Some(packet) = read_packet(reader, stop)? else {
            return Ok(());
        };
        match packet {
            Packet::Connect { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate MQTT CONNECT",
                ));
            }
            Packet::Subscribe { packet_id, filters } => {
                let mut return_codes = Vec::with_capacity(filters.len());
                let mut subscriptions = lock(&client.subscriptions);
                for (topic, qos) in filters {
                    subscriptions.insert(topic);
                    return_codes.push(qos.min(1));
                }
                drop(subscriptions);
                client.write(&encode_suback(packet_id, &return_codes));
            }
            Packet::Publish {
                topic,
                payload,
                qos,
                packet_id,
            } => {
                if qos == 1 {
                    let packet_id = packet_id.ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "QoS 1 PUBLISH is missing packet id",
                        )
                    })?;
                    client.write(&encode_puback(packet_id));
                }
                state.route(client, &topic, &payload);
            }
            Packet::PingReq => client.write(&encode_pingresp()),
            Packet::Disconnect => return Ok(()),
            Packet::PubAck => {}
            Packet::Other => {}
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
