# Studio executable job handoff

Status: C virtual-runtime and panel readiness implemented. Hosts must adopt the
guarded start request below before this runtime is deployed to them. This
contract applies to executable `JobArtifact` bytes only. A router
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
{"method":"device.job.state","params":{"runtime_id":"boot-id","device_seq":10,"job_id":null,"phase":"empty","progress":{"mode":"indeterminate"},"reason":null,"simulated":true,"time_scale":100.0,"readiness":{"ready_seq":null,"reason":"job_not_loaded"}}}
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
  -> awaiting_start_confirmation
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
   matching-runtime `device.jog.position` with `homing:"homed"` and a matching
   `device.job.state` with a non-null readiness sequence. Coordinates
   `(0,0,0)` alone are never proof of home. Both projections at home completion
   share the same commit sequence.
5. After both projections arrive, enter the host-only
   `awaiting_start_confirmation` stage. Show an explicit confirmation that is
   bound to the frozen runtime ID, job ID and readiness sequence. Do not send
   any start request while the dialog is pending. A disconnect, change of
   transport or change to any component of the guard invalidates confirmation.
6. Only after the user explicitly confirms, send the frozen guard once:

   ```json
   {"method":"device.job.start","params":{"runtime_id":"boot-id","job_id":"boot-id-job-1","ready_seq":"18"}}
   ```

   Wait for the matching authoritative `phase:"running"`, then render progress
   only from later matching `device.job.state` events.
7. Finish only on matching `phase:"finished"`. Treat `failed` and `cancelled`
   as visible terminal results and preserve their reason. Do not infer success
   from local elapsed time, progress 100, an ACK, or a closed connection.

`job_id` remains stable from accepted download through terminal state. Hosts
always send it on load/start/cancel. Load and cancel retain optional-ID
compatibility. The guarded C runtime requires all three start fields.

### Device readiness and compatibility

- The `readiness` object on `device.job.state` contains either
  `{"ready_seq":"18","reason":null}` or a null sequence and one blocking
  reason (`job_not_loaded`, `homing`, `homing_failed`, `jog_active`,
  `home_required`). `reason` at the outer job-state level remains the job
  failure reason. An older snapshot without `readiness` cannot enable guarded
  start, and an unknown reason must also be handled as blocked.
- A readiness sequence is the positive commit sequence of a successful home
  begun while this same job was loaded. It travels as a canonical decimal
  string so it survives a JS round-trip. A status refresh repeats the current
  guard. Starting home again, jogging, replacing the job, or accepting start
  invalidates the existing guard. A later home generates a new guard.
- Start errors keep the existing Response envelope. The C runtime returns
  `start_guard_required` for missing or incorrectly typed guard fields,
  `start_target_mismatch` for a different runtime or job, the current blocking
  reason for a non-ready job, and `start_readiness_stale` for a superseded
  sequence. Admission may also fail when the output queue cannot carry the
  start commit. No rejected start transitions the job to running.
- Protocol owner synchronization covers additive `JobState.readiness`
  serialization with absent-field compatibility and optional guarded Start
  decoding for historical runtimes. Any supplied guard fields must form a
  complete valid tuple. Required vectors cover old state and old start decode,
  ready and blocked snapshots, malformed readiness, guarded start round-trip,
  partial/non-string guards and status replay preserving readiness. Runtime
  tests own stale identifiers, superseded sequences and motion conflicts.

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

1. Send `job_id` for load and the frozen readiness guard for start.
2. Track dispatch stage so downloaded/loaded events and Responses cannot issue
   duplicate side effects.
3. Consume `device.jog.position` with an independent
   `(runtime_id, device_seq)` watermark.
4. After matching `loaded`, issue home once and wait for matching `homed` and
   ready projections. Surface failures and blocking reasons.
5. After both projections confirm this runtime and job, enter
   `awaiting_start_confirmation`. Issue no device command until the user
   confirms the exact runtime/job pair.
6. After valid explicit confirmation, issue guarded start once.
7. Keep an active dispatch unresolved across transport close and runtime
   recovery. Do not clear it or report completion without a device terminal.

Tests should assert the exact outgoing sequence and parameters, reject stale
job IDs, prove home ACK is insufficient, cover homing failure, and cover
disconnect at home/confirmation/start/running as terminal-unknown. Tests must
also prove that time passing and repeated `homed` events do not send start
before confirmation.

## Progress projection

Desktop and the local device panel render only device-authoritative progress:

- `downloading` uses the reported determinate percentage when content length is
  known, otherwise the reported indeterminate byte count.
- `loading`, `loaded`, `homing`, and `homed` show their real phase/state without
  inventing a numeric percentage.
- `running` uses only `device.job.state.progress`; `finished` is shown only from
  the authoritative terminal phase.

The panel is a local device control/status surface backed by the same C runtime.
It observes Desktop-issued MQTT commands and state transitions; it does not
reimplement an App SDK or maintain a second job timeline.

## Optional camera handle

The executable job chain requires only the main target. An app-ffi owner may
connect only `{role:"device", id:"A"}` and run status/download/load/home/start.
The camera handle is optional and gates only capture functionality. This is
required for the Cloud registration path that currently provisions a main
principal but no camera principal.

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

## Surface-bound engraving compatibility

The current maker-sdk surface CAM uses the same executable job handoff. A
surface-bound job is eligible for this virtual runtime only when its frozen
plan and artifact metadata identify `cavo-virtual-c-v1` version `1`,
`physicalMachine=false`, and `validation=virtual-runtime-only`. The executable
bytes remain `text/x-gcode`; hosts must not invent a second surface-specific
MQTT payload or infer execution from the 3D/assembly preview.

For that profile, maker-sdk accepts surface-bound `engraveLine`, `engraveFill`,
and `raster` operations and rejects surface-bound `cut`. It resolves the
surface binding into surface-local millimeter toolpaths before producing the
JobArtifact. The IoT runtime does not reinterpret the 3D binding, material, or
surface transform. It downloads the exact frozen artifact and validates the
resulting G-code against its bounded dialect during `device.job.load`.

The supported executable dialect is comments, `G21`, `G90`, `G0`/`G1`,
`X`/`Y`/`Z`/`F`/`S`, `M3`/`M4`/`M5`, and `M8`/`M9`. The virtual runtime uses
the parsed motion for authoritative simulated progress. It accepts laser power
and air-assist words as profile-compatible instructions but does not claim
physical power calibration, material removal, workholding, limits, focus, or
collision safety. A physical-machine profile therefore remains a separate,
unimplemented device-domain contract.

The host keeps the normal ownership guards: source revision, plan hash,
artifact SHA-256 and size, device ID, runtime ID, and the job ID returned by
download acceptance. After dispatch, only matching monotonic
`device.job.state` and `device.jog.position` events advance the workflow.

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
