# Virtual device onboarding adapter

Status: implemented against maker-cloud `9ec5ac1`. The authoritative server
contract is `services/iot/internal/deviceclaim`; this document describes only
the device-side adapter and does not redefine its DTOs.

## Ownership

- The Rust runtime host owns the stable device identity, Cloud HTTP adapter,
  MQTT connection, boot session, and presence heartbeat. The loopback browser
  never reads or stores the long-lived device secret.
- The C runtime remains the only mutable job, position, camera, runtime ID, and
  device sequence source. Onboarding metadata does not change C sequences.
- The browser calls the local runtime with `POST /api/register {}` and reads
  registration, claim-code, session, and presence status through
  `GET /api/state`. It never calls maker-cloud directly.
- Operational control remains the frozen MQTT Frame path after claim grants
  exist. Registration and presence do not create parallel action APIs.

## Stable identity

`IOT_PANEL_IDENTITY_PATH` names an absolute private JSON file. On first use the
runtime generates a 128-bit random `virtual-...` device ID and a 256-bit random
device secret. On Unix the file is created as `0600`; symlinks, loose existing
permissions, malformed JSON, and identity mismatches fail closed. Updates use
a same-directory temporary file, `fsync`, and atomic rename.

The file stores only the device ID, name, secret, validated broker access, and
the latest short-lived claim code. Secrets are never returned by the loopback
API or written to logs. Deleting the file creates a new Cloud identity; there
is no credential recovery or weak fallback.

## Exact Cloud flow

An explicit local registration sends:

```text
POST /v1/device-registrations
POST /v1/device-sessions
```

The runtime validates that the returned `device_id`, broker username, publish
topic, and subscribe topic all match its stable identity before connecting.
The response token, eight-digit PIN, and expiry are kept for loopback display;
there is no invented `claim_id`, poll token, or credential envelope.

A stored broker registration resumes by opening a new boot-bound session. It
does not register again on each heartbeat. Presence then sends the complete C
runtime snapshot every 15 seconds with a host heartbeat sequence:

```text
POST /v1/device-presence
```

The sequence starts at one and strictly increases within the current session.
An unauthenticated/expired session is replaced with `device-sessions`, which
resets the heartbeat sequence. Cloud receive time remains the authority for
`last_seen` and online/offline derivation.

## Claim and camera boundary

The exact Cloud contract lets a real JWT-authenticated app claim with either
the token or PIN. The device does not claim itself and cannot infer the owner
from MQTT connectivity. The Cloud contract currently provisions the main
device principal only; the registered path therefore does not advertise a
Cloud camera MQTT session. The pre-provisioned demo keeps its independent
`device:camera-A` transport until Cloud defines a registered-camera identity.

Cloud does not currently return a canonical QR URI or encoding. The runtime
exposes the exact token/PIN/expiry to the loopback UI, so a later UI can render
the PIN now and add a QR only when that encoding is frozen.
