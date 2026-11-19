# Virtual device onboarding adapter

Status: implemented against maker-cloud `50f6c08`. The authoritative server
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

The secret is encoded as base64url without padding (43 characters for 32 bytes),
matching Cloud's registration/session credential contract. Legacy unregistered
hex identities are migrated atomically by re-encoding the same random bytes;
their device ID and name do not change. Already registered legacy credentials
are left unchanged to avoid silently breaking existing MQTT/session passwords.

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
there is no invented `claim_id`, poll token, or credential envelope. Refreshing
registration replaces only that short-lived claim code and preserves the stable
device ID and secret.

The panel shows persistent registration progress/errors directly below the
header, prevents duplicate in-flight clicks, and retains failed attempts in
`last_error` and recent events. WebSocket state updates cannot erase that local
feedback. The page-script regression test runs without a browser or live Cloud:
`node device-sdk/rust/examples/support/panel/html.test.cjs`.

Runtime stderr diagnostics use a fixed JSON schema: timestamp, component, PID,
event, process-local request ID, operation, HTTP status, allowlisted error code,
elapsed milliseconds, state, session epoch, and presence sequence. Local
`panel_registration_received/end` events cover parsed button requests including
rejections; `cloud_request_start/end` cover registration, session and presence
HTTP exchanges (not a claim that semantic validation succeeded). MQTT connect
attempts/results and disconnect transitions, presence transitions, and claim
transitions are logged separately. Remote error messages/codes are never copied
verbatim; unknown codes become `unknown_error`. No payload, credential, PIN,
claim/session token, JWT, endpoint URL or signed URL is included in these records.

Deploying logging changes requires explicitly loading the newly built executable;
a local commit/build does not upgrade a running launchd process. Never replace
the A/8787 executable or occupy the user's 8788 claim flow for automated E2E.
Real account → maker-desktop claim → owned device/session → download/load/home/
start → authoritative virtual job completion requires a separate identity and
an isolated maker-desktop test session. Cloud API smoke tests and the isolated
MQTT/C-runtime test alone do not establish that full product flow.

A stored broker registration resumes by opening a new boot-bound session. It
does not register again on each heartbeat. Presence then sends the complete C
runtime snapshot every 15 seconds with a host heartbeat sequence:

```text
POST /v1/device-presence
```

The sequence starts at one and strictly increases within the current session.
An unauthenticated/expired session is replaced with `device-sessions`, which
resets the heartbeat sequence. Cloud receive time remains the authority for
`last_seen` and online/offline derivation. Authenticated session and presence
responses return `claim_state`; it is the only device-side binding authority.
An optional `claim_expires_at` accompanies only `unclaimed` while Cloud still
has a usable code. The runtime aligns the displayed expiry to that value and
clears an expired/consumed local code when it is absent or state is
`pending|ready`. It never infers binding from MQTT connectivity or local code
presence, including after restart.

## Claim and camera boundary

The exact Cloud contract lets a real JWT-authenticated app claim with either
the token or PIN. The device does not claim itself and cannot infer the owner
from MQTT connectivity. The Cloud contract currently provisions the main
device principal only; the registered path therefore does not advertise a
Cloud camera MQTT session. The pre-provisioned demo keeps its independent
`device:camera-A` transport until Cloud defines a registered-camera identity.

The device/app QR envelope is frozen as:

```text
cavo://device-claim/v1?cloud=<URL-encoded-origin>&device_id=<encoded-ID>&claim_token=<encoded-short-token>&expires_at=<encoded-RFC3339>
```

It contains no PIN, JWT, long-lived device secret, session token, or broker
password. The runtime renders the exact envelope through loopback-only
`GET /api/claim-qr.svg` using pinned `qrcode 0.14.1` with only its `svg` feature
(`MIT OR Apache-2.0`); the image stack remains disabled. The token and QR URI
are redacted from panel diagnostics and never logged.

## LAN discovery and complete offline transport proposal

Status: concrete proposal for architecture review; none of this section is an
implemented or accepted LAN capability. Cloud registration/claim proceeds
independently.

### Discovery boundary

- Propose DNS-SD type `_cavo-device._tcp.local.`. TXT is bounded to `v=1`, the
  stable `device_id`, `proto=frame-json-v1`, `transport=tls-tcp-v1`, and a
  compact capability revision/summary. It never carries a PIN, claim/pairing
  token, secret, JWT, owner, broker credential, or session credential.
- The DNS-SD instance name is a display label, while SRV supplies the candidate
  host and LAN port. Name, address, port, and TXT are untrusted discovery data,
  not authenticated identity.
- Two processes on one Mac use different private identity files, device IDs,
  conflict-resolved instance names, and listener ports. They must be observable
  as two devices rather than aliases of one identity.
- Native/App SDK hosts browse DNS-SD. Ordinary browser code does not. The
  unauthenticated loopback panel on 8787 remains loopback-only and is never the
  LAN transport.

Candidate dependency: `mdns-sd =0.22.0`, `Apache-2.0 OR MIT`, no async runtime
required. The tradeoff is a larger std-only host surface plus platform multicast
and permission behavior that must be verified on macOS; it does not enter the
embedded/no_std core.

### Frame transport and FFI lifecycle

- After authentication, `LanTransport` implements the existing common-sdk
  `Transport`; `Session`, Frame JSON, method names, request IDs, Router, and the
  C99 runtime remain unchanged. The Rust host only adapts accepted bytes and
  C host I/O. It does not add per-action HTTP endpoints or a second state
  machine.
- ALPN is `cavo-frame/1` over TLS 1.3. Each Frame is one unsigned 32-bit
  big-endian byte length followed by that many UTF-8 Frame JSON bytes. Zero
  length and values above `MAX_MESSAGE_BYTES` (8 MiB) are rejected before
  allocation. Large artifacts are forbidden in Frames despite that ceiling.
- Each direction has a bounded 64-frame/8-MiB queue. Whichever limit is reached
  first applies backpressure; a producer that cannot make progress before the
  10-second I/O deadline receives a structured transport error. Frames are
  never silently dropped. Connect/TLS and incomplete-frame deadlines are 10
  seconds; idle sockets use OS keepalive, not fabricated business messages.
- The device listener admits at most eight authenticated apps. One explicit
  control lease may issue mutating requests; other sessions can request status
  and observe events. Lease loss closes pending requests. Reconnect follows the
  existing `Session` policy and performs fresh status snapshots, never automatic
  replay of a side effect.
- Proposed C ABI owns opaque `iot_discovery`, `iot_lan_client`, and
  `iot_lan_listener` handles on one native worker each. Start/stop/connect/send
  enqueue bounded work; callbacks receive copied immutable data valid only for
  the callback. `stop` cancels discovery/connect work, `destroy` joins the
  worker, and no callback may run after destroy returns. Device C runtime calls
  remain serialized on its existing engine thread.

### Offline possession proof and TLS identity

The Cloud `cavo://device-claim/v1` URI proves a Cloud claim only; it is never an
offline pairing credential. Offline first pairing is a separate physical-flow
contract:

1. The device creates a stable Ed25519 identity key/certificate and a separate
   short-lived local pairing PIN. The PIN is displayed locally, lasts at most
   ten minutes, permits five failed attempts, and is never advertised by mDNS.
2. App and device run SPAKE2 over the discovered TCP candidate. The transcript
   binds protocol version, stable device ID, DNS-SD instance, both nonces, and
   the device public-key fingerprint. No control or file byte is accepted on
   this unauthenticated connection.
3. After SPAKE2 proves PIN possession, the app reconnects with TLS pinned to the
   transcript-authenticated device certificate, presents its generated app
   public key, and both sides persist the resulting app grant. Later sessions
   require that pinned device identity and authorized app key. There is no
   disabled certificate verification, possession-free TOFU, or custom crypto.

Dependency candidates, not yet added, are `spake2 =0.4.0`
(`MIT OR Apache-2.0`), `rustls =0.23.46`
(`Apache-2.0 OR ISC OR MIT`), `rcgen =0.14.10`
(`MIT OR Apache-2.0`), and `ed25519-dalek =3.0.0` (`BSD-3-Clause`). SPAKE2 is
stable and avoids sending the low-entropy PIN, but attempt counters must survive
restart. A self-signed pinned certificate supports offline identity but makes
key rotation/recovery an explicit product operation. App private keys belong in
Keychain; device keys use the same private atomic-storage discipline as the
device secret. Cloud ownership and local authorization are displayed as
separate states; offline pairing never marks Cloud claim `ready`.

### Offline artifact data plane

- A separate authenticated TLS byte service, not the 8787 panel and not an
  action API, accepts a bounded `PUT` with declared byte size and SHA-256.
  Bytes stream to a private temporary file, size/hash are checked, then the file
  is fsynced and atomically committed under its digest. Candidate hash
  dependency: `sha2 =0.11.1`, `MIT OR Apache-2.0`.
- Desktop first uploads G-code bytes, then sends the existing
  `device.job.download` with a host-resolved
  `cavo-local://sha256/<digest>?size=<bytes>` URL. The host adapter streams that
  verified local object into the same C runtime download callback. Load, home,
  start, progress, and terminal state stay on existing Frames.
- For camera/photo bytes, Desktop supplies an authenticated local HTTPS PUT
  target in the existing capture upload description. The device performs the
  same real PUT and accepts success only after size/hash receipt verification.
  Large files never enter Frame, MQTT, mDNS, or the pairing transcript.

### Identity, switching, and acceptance

- The private stable `device_id` is identical in Cloud registration, mDNS TXT,
  Frame target, local grants, and persisted app records. A name, IP address, or
  port never maps identities by itself.
- Discovery, possession proof, TLS authorization, and job/position snapshot
  synchronization are separate states. Switching Cloud/LAN first revokes the
  old control lease and obtains fresh `(runtime_id, job_id, device_seq)`
  snapshots. It never replays download/load/home/start, and a pending start
  requires renewed user confirmation after any switch or unknown terminal
  state. The single C runtime serializer and job phase guards reject a second
  start from another channel.
- Initial validation is macOS-only: two independent processes must be found by
  real DNS-SD, paired, and exchange Frames; with Cloud/OSS disconnected they
  must pair, transfer and verify a new G-code file, jog, download/load/home,
  confirm one start, and observe progress/terminal state. Negative cases cover
  bad PIN, wrong device key, stale runtime, queue overflow, disconnect, and no
  side-effect replay.
- macOS/iOS packaging requires `NSLocalNetworkUsageDescription` and
  `_cavo-device._tcp` in `NSBonjourServices`. iOS browsing is foreground-bound
  unless a separately justified background mode applies; background execution
  is not guaranteed merely by declaring Bonjour. No mobile implementation or
  availability claim is made until an actual iOS build and permission flow are
  verified.
