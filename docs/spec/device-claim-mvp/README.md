# Virtual device claim seam proposal

Status: proposal for architecture and maker-cloud review. No endpoint in this
document is implemented or advertised as available.

## Existing truth

- The virtual panel currently consumes pre-provisioned `device:A` and
  `device:camera-A` credentials. It does not register or claim devices.
- The C runtime remains the only mutable job, position, camera, runtime ID, and
  sequence source. Rust owns MQTT/HTTP adapters and loopback panel projection.
- `POST /v1/devices` creates a cloud resource record but does not create a
  broker principal or bind a real user. It is not a first-boot API.
- The current panel supports status, explicit simulated home, jog start/stop,
  job download/load/start/cancel, and camera capture/cancel/status.

## Proposed ownership

- maker-cloud owns claim sessions, PIN/QR issuance, expiry, real-user binding,
  one-time credential delivery, device listing, and presence projection.
- The virtual-device Rust host calls the claim HTTP seam and persists only the
  minimum credential material approved by the host platform. It never moves
  claim state into C.
- C continues to own operational state. Claim and display metadata never alter
  runtime/job/camera sequences.
- The UI renders host/cloud state and sends commands. It does not create a
  second job, position, claim, or retry state machine.

## Proposed first-boot flow

1. The device authenticates with a manufacturing/bootstrap credential that is
   distinct from its eventual MQTT password.
2. It creates an idempotent claim attempt using a stable `claim_attempt_id`,
   current `boot_id`, suggested display name, simulated flag, and capabilities.
3. Cloud returns an opaque `claim_id`, short PIN, HTTPS claim URI suitable for
   QR encoding, expiry, poll interval, and opaque poll token. QR/PIN never
   contains MQTT credentials.
4. A logged-in user completes the claim with a real user JWT. Cloud atomically
   binds ownership, provisions the main/camera principals and grants, and makes
   the device visible in that user's list.
5. The device polls with the opaque token until `claimed`, `expired`, or
   `cancelled`. A claimed response may deliver credentials exactly once through
   an encrypted/host-approved envelope; replay returns metadata, not secrets.
6. The device establishes independent main and camera MQTT sessions, requests
   authoritative snapshots, and only then reports operational readiness.

Proposed cloud shapes for review:

```text
POST /v1/device-claim-attempts
GET  /v1/device-claim-attempts/{claim_id}
POST /v1/device-claim-attempts/{claim_id}/complete
POST /v1/device-claim-attempts/{claim_id}/cancel
GET  /v1/me/devices
```

The create request needs at least:

```json
{
  "claim_attempt_id": "uuid",
  "boot_id": "boot-opaque",
  "device_id": "hardware-or-demo-id",
  "camera_ids": ["camera-id"],
  "suggested_name": "Cavo Virtual Device",
  "simulated": true,
  "capabilities": ["status", "jog", "job", "camera_still"]
}
```

The response state is one of `pending`, `claimed`, `expired`, or `cancelled`.
Every response includes `claim_id`, `claim_attempt_id`, `expires_at`, and a
monotonic claim revision. PIN and poll token are returned only where required.

## Correlation and safety

- `claim_attempt_id` is stable across HTTP retry; a different payload with the
  same ID is a conflict. Expired/cancelled attempts never become claimed.
- `boot_id` identifies one host process. Operational command IDs remain scoped
  to the panel session and map to protocol request IDs; asynchronous state is
  ordered only by `(runtime_id, device_seq)` or camera runtime/sequence.
- A disconnect fails pending commands. Reconnect obtains snapshots and never
  replays jog, home, capture, download, load, start, or cancel side effects.
- PIN, bootstrap material, MQTT passwords, poll tokens, and presigned URLs are
  redacted from logs, snapshots, QR diagnostics, and committed files.
- Rate limits, PIN attempt limits, single-use completion, expiry, and claim
  takeover rules are cloud requirements, not UI conventions.

## Home and presence boundaries

- Current MQTT keepalive is transport liveness only. Cloud needs a reviewed
  presence source and fields such as connection generation and last-seen time;
  database resource `status=active` must not be displayed as online.
- The virtual runtime implements the reviewed `device.device.home {}` shape and
  reports `unknown|homing|homed|failed` additively on authoritative position.
  It is explicitly `simulated=true`, resets to unknown on boot, and can never
  claim physical limit-switch confirmation or physical coordinate accuracy.
- Real-device home execution, hardware evidence, and failure mapping remain a
  separate device delivery contract.

## Review decisions required

1. Bootstrap credential issuer, storage, rotation, and revocation.
2. Claim endpoint authentication and the real user JWT/owner mapping.
3. One-time MQTT credential delivery and recovery after host reinstall.
4. Whether main and camera are claimed atomically and how partial failure rolls
   back.
5. Presence authority: broker lifecycle events, application heartbeat, or both.
6. Real-device home execution and physical limit-switch evidence.
