# Virtual device runtime contract

This document is the single implementation contract for the local virtual
device console. It replaces the former `VirtualIo` demo behavior for
`iot-panel`; the frozen Rust device SDK remains a test oracle.

## Boundaries

- The C device runtime is the only mutable source of device, job, position, and
  simulated camera state. One engine thread serializes MQTT requests,
  WebSocket commands, host I/O callbacks, and monotonic clock ticks.
- In pre-provisioned mode, main (`device:A`) and camera (`device:camera-A`) each use an independent
  `MqttTransport`, credential, and Frame source identity. They may run in one
  process, but never share a principal or connection. The browser WebSocket is
  a loopback-only UI channel and is never used by maker-desktop.
- Rust under `device-sdk/rust/src` is frozen. The Rust example owns only network
  and HTTP adapters, C ABI wiring, and UI projection; it has no second job or
  jog state machine.
- Frame, Router, Domain trait, relay, common SDK, and app SDK facade contracts
  remain unchanged. The classical protocol additions are the CameraDomain,
  camera event shapes, and `job_id` in an accepted download result.
- The panel diagnostic snapshot exposes a bounded display name,
  `simulated=true`, provisioning/registration/claim status, camera MQTT
  capability, presence, and the exact supported method list. These fields are
  host/Cloud projection, not a second device state machine.
- Device-registration mode owns a stable private ID/secret, invokes the exact
  maker-cloud registration/session/presence HTTP DTOs, and activates the main
  MQTT Frame transport only after registration. The loopback browser calls the
  runtime's `POST /api/register`; it never stores the secret or reports
  presence itself. The current Cloud contract does not provision a camera
  principal, so only the pre-provisioned mode has camera MQTT.
- Physical homing is not implemented. The virtual runtime implements only
  explicit simulated `device.device.home`: position state moves
  through `unknown -> homing -> homed|failed`, is reset to `unknown` on boot,
  and never interprets `(0,0,0)` as physical home confirmation.

## State and ordering

Every committed C state transition increments a runtime-local `device_seq`.
One transition may emit both job and position projections with the same
sequence. Consumers therefore keep independent job and position watermarks.
`runtime_id` changes on process restart and resets both watermarks.

Camera ordering is independent: camera transitions increment `camera_seq` and
carry `camera_runtime_id`. Consumers keep a camera watermark separate from job
and position, keyed by `(camera_id, camera_runtime_id)`. The aggregate panel
snapshot exposes both `seq` and `camera_seq`; either advancing publishes a new
WebSocket state.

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

Each endpoint keeps eight observer slots. A successful status request renews
the source's slot for five minutes of endpoint idle time. An accepted operation
that registers its requester renews that slot as well. The machine timer pauses
during download, load, execution, homing and jogging, and the camera timer
pauses during capture and upload. This keeps registered observers through the
terminal projection. Once idle leases expire, later requests can reuse their
slots. Clients that need unsolicited updates across longer idle periods must
renew with the existing status request before the lease expires. A ninth
source still receives an explicit capacity error while all slots are live.


`device.camera.get_status` follows the same response-then-snapshot rule for the
camera endpoint and registers only the requesting camera observer. Capture IDs
remain stable across request retries; a transport reconnect explicitly closes
and recreates the handle/connection, then recovers from authoritative main and
camera snapshots rather than replaying side effects.

## Host I/O and simulated processing

An accepted download asks the host adapter to stream the presigned URL into a
bounded private byte buffer. The host reports byte progress and completion back
to the engine thread. A valid `Content-Length` produces monotonic numeric
percent; without it the state is indeterminate and never fabricates percent.
HTTPS uses normal certificate validation.

An accepted camera capture creates a host upload action containing the exact
presigned PUT URL and signed headers from the request plus the versioned JPEG
fixture. The Rust adapter applies every header and performs a real HTTP PUT.
Only a successful HTTP response calls the C completion callback and permits
`ready`; transport/status errors and the 30-second global timeout call the
failure callback. Cancellation and late callbacks cannot manufacture a ready image. The fixture is
`device_rectified`, explicitly simulated, and is not physical-camera evidence.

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

Home is mutually exclusive with jog and running jobs. Its ACK only accepts the
request; `device.jog.position` is authoritative. The simulated runtime commits
`homing`, completes after 500 ms of injected monotonic time, then commits
`homed` and zero coordinates. A host-injected failure commits `failed` with a
reason. When home began while the same job was loaded, successful completion
also publishes the one-shot job readiness guard. Load and cancel accept an
optional `job_id` for compatibility. Start requires the guard tuple published
by the device. See [the executable job handoff](../../../../../docs/spec/studio-job-execution-mvp/README.md#device-readiness-and-compatibility)
for the wire shape, invalidation and rejection rules.

## Onboarding and presence

`IOT_PANEL_CLOUD_URL` plus an absolute `IOT_PANEL_IDENTITY_PATH` selects device
registration mode. The identity file is private, stable across restarts, and
never exposed through HTTP. First registration is an explicit local action;
stored registrations resume by opening a new boot session rather than calling
registration on every heartbeat.

The local runtime validates Cloud broker access against its own ID, connects
MQTT, and then reports the complete authoritative runtime snapshot every 15
seconds. Presence uses its own strictly increasing session sequence because a
heartbeat must advance even when the C runtime state is unchanged. Session
replacement resets only the presence sequence, not C `device_seq`.

The Cloud registration response contains a token, PIN, and expiry. Those
short-lived values are available only from the loopback diagnostic state for
UI rendering. The runtime encodes exactly
`cavo://device-claim/v1?cloud=<encoded-origin>&device_id=<encoded-id>&claim_token=<encoded-token>&expires_at=<encoded-RFC3339>`
and renders it through loopback-only `GET /api/claim-qr.svg`; the QR never
contains the PIN, JWT, or a long-lived secret. Cloud does not return a
`claim_id`, poll token, or credential envelope, so the adapter does not invent
them.

`claim_state` returned by authenticated device session and presence responses
is authoritative. Optional `claim_expires_at` is valid only for `unclaimed`
while Cloud retains a usable code. The runtime never infers ownership from MQTT
connectivity or from whether a local claim code exists. It aligns the displayed
expiry to Cloud and atomically removes an expired or consumed short-lived code;
that state survives restart. Refreshing an unclaimed registration replaces only
token/PIN/expiry and preserves the stable device ID and secret.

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
{"v":1,"type":"snapshot","runtime_id":"boot-7f2c","seq":43,"camera_seq":8,"state":{"job":{},"position":{},"camera":{}}}
{"v":1,"type":"state","runtime_id":"boot-7f2c","seq":44,"camera_seq":8,"state":{"job":{},"position":{},"camera":{}}}
```

The page renders these messages directly. It does not poll once per second or
animate progress independently. `GET /api/state` remains a read-only diagnostic
view of the same snapshot. `POST /api/register` accepts only `{}` and is present
only in device-registration mode; it calls the local runtime adapter, never
maker-cloud from browser code. Authenticated session/presence changes are sent
as `panel` metadata messages so ownership can update without polling or a
second device state machine.

## Verification

- C vector roundtrip and invalid-frame suites remain green.
- Deterministic C tests inject time and host download updates; they do not wait
  on wall-clock sleeps.
- A command-level integration check uses temporary ports and isolated
  identities to verify the initial WebSocket snapshot, continuous jog and
  stop, real HTTP bytes, all job phases through `finished`, and identical
  runtime/job/sequence/progress observed through MQTT and WebSocket. It also
  receives the fixed JPEG through a real localhost PUT and requires the camera
  to reach ready only afterward.
- The isolated transport check is reported separately from a real
  maker-cloud-authorized app B integration. The latter is never claimed unless
  it actually runs through the shared cloud stack.
