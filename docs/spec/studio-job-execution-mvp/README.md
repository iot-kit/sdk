# Studio executable job handoff

Status: SDK and virtual-device contract implemented. Desktop orchestration still
needs the guarded load, authoritative home, and guarded start changes described
below. This contract applies to executable `JobArtifact` bytes only. A router
plan, neutral toolpath preview, or assembly preview is not an executable job.

## Ownership and evidence

- maker-sdk/CAM owns creation of the executable artifact and its size, SHA-256,
  MIME type, plan ID, and project revision.
- Desktop owns upload, short-lived download-ticket acquisition, frozen workflow
  ownership, and the one-shot command state machine.
- iot-kit owns the generic app FFI, MQTT Frame transport, virtual-device
  download/load/home/start behavior, and authoritative device state.
- A Response only acknowledges a request. Desktop advances the workflow only
  from `device.job.state` and `device.jog.position` events.
- The virtual runtime is explicitly `simulated=true`; its homing result is not
  evidence of a physical limit switch or machine calibration.

The checked-in C runtime accepts the standard demo subset used by the known
laser fixtures: comments, `G21`, `G90`, `G0`/`G1`, `X`/`Y`/`Z`/`F`/`S`,
`M3`/`M4`/`M5`, and `M8`/`M9`. Unsupported modes such as `G91` fail visibly.

## Recovery snapshot and ordering

After each successful native connection, send:

```json
{"method":"device.device.get_status","params":{}}
```

Remain in `recovering` until both authoritative events arrive:

```json
{"method":"device.job.state","params":{"runtime_id":"boot-id","device_seq":10,"job_id":null,"phase":"empty","progress":{"mode":"indeterminate"},"reason":null,"simulated":true,"time_scale":100.0}}
{"method":"device.jog.position","params":{"runtime_id":"boot-id","device_seq":10,"x":0.0,"y":0.0,"z":0.0,"homing":"unknown","simulated":true}}
```

Keep independent job and position watermarks keyed by `runtime_id`. One device
commit can project job and position with the same `device_seq`, so a single
shared watermark would incorrectly discard one projection. When `runtime_id`
changes, reset both watermarks and recover from the new snapshots.

## One-shot execution state machine

Desktop must issue each side effect once. Repeated state events and a Response
arriving beside the corresponding state must not resend a command.

```text
recovering
  -> ready
  -> awaiting_download_acceptance
  -> awaiting_downloaded
  -> awaiting_loaded
  -> awaiting_homed
  -> awaiting_running
  -> running
  -> finished | failed | cancelled | terminal_unknown
```

The exact command/state sequence is:

1. Upload the real artifact bytes and obtain a short-lived presigned GET URL.
   Freeze `{owner_context_id, project_revision, plan_id, artifact_sha256,
   device_id}` before dispatch.
2. Request download:

   ```json
   {"method":"device.job.download","params":{"file_url":"https://objects.example/presigned-get"}}
   ```

   Require an accepted Response containing a non-empty stable job ID:

   ```json
   {"accepted":"download","job_id":"boot-id-job-1"}
   ```

   Add that job ID to the frozen workflow ownership. Wait for
   `device.job.state {job_id:"boot-id-job-1", phase:"downloaded"}`.
3. Load with the reviewed job ID, exactly once:

   ```json
   {"method":"device.job.load","params":{"job_id":"boot-id-job-1"}}
   ```

   Wait for the matching authoritative `phase:"loaded"`. A load ACK or
   `phase:"loading"` is not sufficient.
4. Request home, exactly once:

   ```json
   {"method":"device.device.home","params":{}}
   ```

   The `{accepted:"home"}` Response is not proof of home. Wait for a newer
   matching-runtime `device.jog.position` with `homing:"homed"`. Coordinates
   `(0,0,0)` alone are never proof of home.
5. Start with the same job ID, exactly once:

   ```json
   {"method":"device.job.start","params":{"job_id":"boot-id-job-1"}}
   ```

   Wait for the matching authoritative `phase:"running"`, then render progress
   only from later matching `device.job.state` events.
6. Finish only on matching `phase:"finished"`. Treat `failed` and `cancelled`
   as visible terminal results and preserve their reason. Do not infer success
   from local elapsed time, progress 100, an ACK, or a closed connection.

`job_id` remains stable from accepted download through terminal state. New
hosts always send it on load/start/cancel even though the current virtual
runtime retains optional-ID compatibility for older clients. A mismatched ID
must fail rather than operating on the current device job.

## Failure and disconnection rules

- Download transport/status failure enters authoritative job `failed`; show the
  device reason and require a new dispatch.
- G-code parse or unsupported-dialect failure enters authoritative job
  `failed`; never fall back to a router/preview artifact.
- `homing:"failed"` is a visible workflow failure. Do not send start.
- A failed Response for load, home, or start ends the local dispatch attempt
  visibly; do not retry the side effect automatically.
- Disconnect during download/load/home/start/running is `terminal_unknown`.
  Preserve frozen ownership and job ID, close/recreate native handles, request
  fresh snapshots, and reconcile. Never replay download/home/start implicitly.
- If recovery returns the same runtime and job ID, resume observation from its
  authoritative phase. A changed runtime, missing job ID, or conflicting job
  remains unknown until product policy explicitly resolves it.

## Desktop adapter delta

The current Desktop `DeviceSession` already performs real artifact upload,
ticket acquisition, download dispatch, state ordering, and terminal ownership.
Its remaining execution delta is:

1. Replace `{}` load/start params with the frozen `m_activeJobId`.
2. Track dispatch stage so downloaded/loaded events and Responses cannot issue
   duplicate side effects.
3. Consume `device.jog.position` with an independent
   `(runtime_id, device_seq)` watermark.
4. After matching `loaded`, issue home once and wait for `homed`; on `failed`,
   surface the reason and do not start.
5. After matching `homed` while the guarded job is still loaded, issue guarded
   start once.
6. Keep an active dispatch unresolved across transport close and runtime
   recovery. Do not clear it or report completion without a device terminal.

Tests should assert the exact outgoing sequence and parameters, reject stale
job IDs, prove home ACK is insufficient, cover homing failure, and cover
disconnect at home/start/running as terminal-unknown.

## Native configuration shape

`CAVO_IOT_APP_CONFIG` is a JSON value, not a file path:

```json
{"app_id":"desktop-app-id","broker":{"host":"127.0.0.1","port":1883,"password":"redacted","tls":false,"connect_timeout_ms":5000}}
```

Targets are also JSON values:

```text
CAVO_IOT_MAIN_TARGET={"role":"device","id":"A"}
CAVO_IOT_CAMERA_TARGET={"role":"device","id":"camera-A"}
```

The password is optional only when the broker allows it. Production credentials
must come from the authorized app identity and must not be committed, printed,
or stored in QML. Cloud registration currently provisions only the main device
principal; it does not yet make the new-path camera MQTT handle available.

## Executable fixtures

The following artifacts are real G-code and pass the C virtual runtime:

| Artifact | SHA-256 |
|---|---|
| `device-sdk/c/fixtures/gcode/sample-raster.gcode` | `de2c9f4bdbbb414f6a78c235249214746dfc47c01a4400b7df2c055fca7ff4b4` |
| maker-kit `cut-engrave-fixed-timestamp/expected/fixed.gcode` | `b665312691e43843615aca428add49cf0b4dac2ab0973172a8e96b0792e7c57f` |
| maker-kit `raster-25d-varying-power/expected/fixed.gcode` | `a0744863160c5260a23134804a44b7dabffd0274207ccc2a5525397ff7aaf858` |

Until router CAM supplies a real compatible job reader/artifact, the demo must
use a legal 2D/laser `JobArtifact` for the executable IoT segment. It may show
3D assembly/router preview earlier in the narrative, but must not label that
preview as the bytes executed by the device.
