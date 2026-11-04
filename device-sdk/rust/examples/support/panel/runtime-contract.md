# Virtual device runtime contract

This document is the single implementation contract for the local virtual
device console. It replaces the former `VirtualIo` demo behavior for
`iot-panel`; the frozen Rust device SDK remains a test oracle.

## Boundaries

- The C device runtime is the only mutable source of device, job, and position
  state. One engine thread serializes MQTT requests, WebSocket commands, host
  download callbacks, and monotonic clock ticks.
- MQTT still uses `MqttTransport` and the existing maker-cloud relay and grant
  path. The browser WebSocket is a loopback-only UI channel and is never used
  by maker-desktop.
- Rust under `device-sdk/rust/src` is frozen. The Rust example owns only network
  and HTTP adapters, C ABI wiring, and UI projection; it has no second job or
  jog state machine.
- Frame, Router, Domain, relay, common SDK, and app SDK facade contracts remain
  unchanged. The classical protocol change is additive and event-only, except
  for the additive `job_id` in an accepted download result.

## State and ordering

Every committed C state transition increments a runtime-local `device_seq`.
One transition may emit both job and position projections with the same
sequence. Consumers therefore keep independent job and position watermarks.
`runtime_id` changes on process restart and resets both watermarks.

`job_id` is assigned when a download is accepted and remains stable through a
terminal phase. Job phases are:

```text
empty -> downloading -> downloaded -> loading -> loaded -> running
                                                       -> finished
any active phase -> failed
running -> cancelled
```

The authoritative event is `device.job.state` with the frozen fields from the
classical protocol. Existing lifecycle events remain compatibility notices;
the UI never derives a second timeline from them.

`device.device.get_status` keeps its existing request shape. After its Response
the runtime sends the current `device.job.state` and `device.jog.position` to
the request source and registers that source as an observer for later state
events. Reconnect uses this snapshot; sparse sequence gaps do not trigger an
automatic refresh.

## Host I/O and simulated processing

An accepted download asks the host adapter to stream the presigned URL into a
bounded private byte buffer. The host reports byte progress and completion back
to the engine thread. A valid `Content-Length` produces monotonic numeric
percent; without it the state is indeterminate and never fabricates percent.
HTTPS uses normal certificate validation.

Load parses the current standard demo dialect: absolute-coordinate `G0`/`G1`
motion with `X`, `Y`, `Z`, and `F`. Unsupported motion modes fail explicitly;
this runtime is not advertised as a complete G-code interpreter. Parsed
segments drive the single simulation clock. Running position, segment,
percent, and ETA come from the same plan and monotonic tick. Acceleration is
allowed only with explicit `simulated=true` and `time_scale` in every job
snapshot.

Jog uses the same position state. One `device.jog.start` begins continuous
motion along `axis` and `direction` at `feedrate`; `device.jog.stop` stops that
axis. Ticks publish position at approximately 100 ms intervals. Job motion and
jog cannot run concurrently.

## WebSocket v1

The endpoint is `GET /api/ws` on `127.0.0.1:8787`. A client command is:

```json
{"v":1,"type":"command","id":"ui-17","method":"device.jog.start","params":{"axis":"x","direction":"+","feedrate":1200}}
```

The server replies with the same command id:

```json
{"v":1,"type":"command_result","id":"ui-17","ok":true,"accepted_seq":43}
```

After atomically registering the connection, the server first sends a complete
snapshot and then complete small state messages:

```json
{"v":1,"type":"snapshot","runtime_id":"boot-7f2c","seq":43,"state":{"job":{},"position":{}}}
{"v":1,"type":"state","runtime_id":"boot-7f2c","seq":44,"state":{"job":{},"position":{}}}
```

The page renders these messages directly. It does not poll once per second or
animate progress independently. `GET /api/state` remains a read-only diagnostic
view of the same snapshot.

## Verification

- C vector roundtrip and invalid-frame suites remain green.
- Deterministic C tests inject time and host download updates; they do not wait
  on wall-clock sleeps.
- A command-level integration check uses temporary ports and isolated
  identities to verify the initial WebSocket snapshot, continuous jog and
  stop, real HTTP bytes, all job phases through `finished`, and identical
  runtime/job/sequence/progress observed through MQTT and WebSocket.
- The isolated transport check is reported separately from a real
  maker-cloud-authorized app B integration. The latter is never claimed unless
  it actually runs through the shared cloud stack.
