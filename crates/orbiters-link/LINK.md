# The link between one member's devices: decisions (sync 1130, stream L)

The short-term bridge of `SPEC.md` (night-1119/sync-1130): a member's own devices talk to each other directly, for
small requests (`orbiters/rpc/1`) and for pictures (`orbiters/blobs/1`). The long-term bridge (the Orbiters backend's
encrypted mailbox and direct messages) is stream F's; this crate uses it only to learn where the other devices are.

## Version

- **iroh `=1.5.0`** (released 2026-11-19), with `noq =1.5.0` (n0's QUIC, the fork of quinn under iroh 1.x, taken
  directly only for `StreamAffinity`, which iroh does not re-export). Pinned exactly: iroh's API moved at every minor
  release until 1.0 (discovery became `address_lookup`, `Endpoint::builder` takes a preset, `NodeId`/`NodeAddr` became
  `EndpointId`/`EndpointAddr`), and the stream-affinity API this crate relies on is new in 1.x.
- **MSRV 1.91** (ours: 1.99). **Licence MIT OR Apache-2.0** (iroh, noq, iroh-relay, n0-*), as the rest of the
  dependencies it brings (checked by `scripts/third_party_licenses.py`).
- Features: `default-features = false`, `tls-ring` (ring, as the rest of the workspace), and `portmapper` through our
  default feature `port-mapping` (a phone build can leave it out). Off: `metrics` (counters we do not read),
  `fast-apple-datapath` (private Apple socket calls; a phone build must pass store review).
- It brings 74 crates the workspace did not have (of 247 under the crate; tokio, rustls, ring, reqwest and the
  `windows` crate were already there). Cost in program size and at rest: "Cost" below.

## What was found (iroh's 1.5 source and docs, read 2026-11-30)

- **Identity**: an endpoint's id is its Ed25519 public key; TLS uses raw public keys, so a connection proves the other
  end holds the secret of the id it claims. The device key of stream F is that secret, so device and peer are one.
- **Admission**: `EndpointHooks::after_handshake` runs for every connection, ours and theirs, after TLS and before the
  connection is handed to anything (`Accepting` resolves only after it); `before_connect` runs before any packet of a
  dial. That is where a device that is not approved is refused.
- **Relays** forward encrypted QUIC packets by endpoint id. A relay sees: both endpoint ids, both IP addresses and
  ports, when and how much. It cannot read anything. A relay is configured per endpoint (`RelayMode`), **not per ALPN
  or per connection**: there is no switch to keep one protocol off relays.
- **Paths**: a connection in iroh 1.x is multipath; `Connection::paths()` / `paths_stream()` say which paths are open
  (IP or relay) and which one is selected, and change during a connection's life (relay first, then direct after hole
  punching; back to relay if the direct path dies). **`SendStream::set_affinity(StreamAffinity::Sticky(path))`** binds
  a stream's frames to one path and `StreamAffinity::Block` holds them; iroh's own example
  `stream_affinity_direct.rs` is "keep application data off the relay".
- **Hole punching needs a relay** in iroh 1.x: the peers first meet through a relay (which also tells each endpoint its
  public address, "QAD"), then punch. With no relay, a connection is possible only to an address that is reachable as
  it is: the same LAN, a port the router mapped (UPnP/PCP/NAT-PMP, iroh's port mapper), or a public address.
- **Discovery**: iroh 1.5 has address lookup by DNS/pkarr (n0's `iroh.link` servers: a third party publishing every
  endpoint's addresses) and an in-memory lookup (`MemoryLookup`). Local-network discovery is not in iroh 1.5; n0 ships
  it as a separate crate (`iroh-mdns-address-lookup`, over `swarm-discovery`), which announces the endpoint id in the
  clear.
- **n0's public relays** (the `N0` preset): "suitable for development and testing", rate limited, no guarantee, older
  versions dropped at any time; production is n0's paid shared/dedicated relays or one's own.
- **Self-hosting** `iroh-relay` (the same crate, a binary and a Docker image): HTTP 80 (ACME), HTTPS 443 (the relay),
  UDP 7842 (QAD), a certificate (Let's Encrypt built in); an access control hook (which endpoints may use it); per-client
  rate limits (`ClientRateLimit`). Its cost is bandwidth: only what is relayed.
- **Windows firewall**: the endpoint binds UDP on all interfaces (an ephemeral port). Outbound-initiated traffic,
  replies and simultaneous hole punching pass a stateful firewall without any rule; a dial *into* this computer from the
  LAN needs the program to be allowed. The first time a program listens beyond loopback, Windows asks the person (the app
  already meets this for its mDNS of VRChat's OSC, which is the same program, the tray service). Nothing asks for
  elevation.

## Decisions

1. **No relay by default** (`RelayPolicy::Off`). Without relays, no third party and no server of ours sees anything of a
   connection: it is the LAN, a router-mapped port or a public address, or nothing. When there is no direct way, small
   RPC goes through **the backend's direct messages** (stream F, §5: encrypted, ≤ 8 KB, never pictures), which the
   caller chooses on `LinkError::Unreachable` (stream S's job); pictures say "direct connection not possible right now".
   - `RelayPolicy::Own(urls)` is ready for **an iroh-relay that Orbiters would run itself**, for hole punching and small
     RPC: with it, two devices behind ordinary NATs at different places connect, and pictures still go only on the
     punched direct path (decision 2). Its cost does not grow with pictures. Running it is the owner's decision (a
     server, a domain, UDP 7842 open, and it sees which device talks to which, and when); it is not set up here.
   - **Never n0's public relays or n0's DNS discovery**: a third party, and not meant for production.
2. **Blobs only on a direct path, enforced by the sender**: a blob request on a connection with no IP path is answered
   `NotDirect` and nothing else is written. Otherwise the stream is made sticky to a direct path *before its first byte*;
   when that path closes the stream moves to another direct path or is blocked (`StreamAffinity::Block`) and, after 20 s
   with none, reset (the receiver keeps what it has and resumes later). The receiver also refuses to ask when it sees no
   direct path (3 s grace for a punch in progress). A relay of anyone's therefore never carries picture bytes, with or
   without decision 1: the rule does not depend on which relays are configured. Proven by
   `tests/relayed.rs::a_relayed_connection_carries_rpc_and_not_one_blob_byte` (a relay in the test; the relay carried
   under 64 KB around a 4 MB blob request, the sender wrote 0 blob bytes).
3. **Finding peers, three ways, no third party**:
   1. *LAN*: our own mDNS with the `mdns-sd` the app already has, service `_orbiters-link._udp`, one TXT value: a BLAKE3
      tag keyed with a LAN key over the device id and the day. Only the member's devices can tell whose tag it is; to
      anyone else on the network it is random and changes every day; instance and host names are the tag's first
      characters, never the computer's name. The LAN key comes from the account sync key (amendment in SPEC.md).
   2. *Mailbox*: each device publishes `link/<device_id>` (a `LinkRecord`: its id, direct addresses, a relay if any, a
      time) whenever its addresses change, at most every 30 s; peers read the records when they need an address, when a
      dial fails, and when F's event stream says a `link` item changed. Encrypted under the sync key by `orbiters-sync`.
   3. *Router port mapping* (iroh's port mapper) for direct paths across the internet without a relay; hole punching
      proper when an own relay is configured.
4. **Admission**: the hooks refuse, after TLS and before anything of ours, any connection whose other end is not in
   `Peers::approved()` or that names another protocol; we never dial a device that is not approved. Every incoming
   request asks the list again, so a device removed is refused at its next request even before `Link::peers_changed()`
   closes its connections (which the device list calls on F's `devices_changed`/`removed`).
5. **RPC**: one bidirectional stream per request, one unidirectional stream per event; frames `version, kind, length`,
   bodies postcard; every kind with its limits in `wire::KINDS`; unknown kinds answered `Unknown` (`Reply::Ignored`) or
   dropped, never an error; a newer frame version answered `Version`. Built in: `ping`, `hello`. Reserved for later
   streams: `vrchat.session.ask`, `vrchat.host.events`, `vrchat.rate.slot` (S), `pictures.index` (P).
6. **Blobs**: content-addressed by BLAKE3; resumable from the length of `<blob dir>/partial/<hash>.part`; the whole file
   verified before it is renamed to `<blob dir>/<hash>` (never over an existing file; a name is a hash in hex, so no
   path from a peer is ever used); two uploads and two downloads at once (more: `Busy`, or wait); a shared upload
   bandwidth budget (token bucket); metered networks: background fetches refused, what the person asked for goes; the
   disk keeps 1 GB free or nothing is written (`NoSpace`).
7. **Lightweight**: one tokio worker thread and two blocking threads (`Background`), no polling (the LAN thread wakes on
   announcements or every 10 minutes for the day's tag; the address publisher wakes on address changes).

## Cost (measured 2026-11-30, Windows 11, release profile of the workspace: thin LTO, one codegen unit, stripped)

| What | Number | How |
|---|---|---|
| Program size added | **≈ 9.4 MB** (of which the port mapper 2.5 MB) | `examples/idle.rs` 15.39 MB against `examples/size_baseline.rs` 5.94 MB, which links the same runtime and the HTTPS stack `orbiters-desktop.exe` already has (reqwest, hyper, rustls with ring); 12.85 MB for `idle` without `port-mapping`. Built in a separate workspace that uses the crate as the desktop does (inside this workspace the crate's dev-dependencies would turn on iroh's `metrics` and `test-utils`). `orbiters-desktop.exe` is about 110 MB. |
| An endpoint at rest | **2.7 MB** private bytes, **1.9 MB** private working set, CPU **< 0.015 %** of one core (under the timer's 15.6 ms in 107 s), 2 more threads | `idle` alone (whole process, runtime included), 20 s to settle then 107 s, `sample.ps1` (Get-Process + `Win32_PerfFormattedData_PerfProc_Process`) |
| Two endpoints linked, at rest | **3.7 MB** private bytes, **2.7 MB** private working set, CPU **< 0.015 %** | `idle --peer`: one open connection (iroh's heartbeat keeps it) |
| First answer on a new connection | **2.7 ms** (loopback, release); 4.1 ms (debug) | `tests/soak.rs`: mailbox read, dial, handshake, one request |
| One request on an open connection | **0.15 ms** | soak |
| Small requests | **≈ 46 000 a second** (5 000, 32 at a time) | soak, release |
| Blob throughput | **≈ 200 MB/s** (200 MB with a drop at 60 MB, resumed, verified) | soak, release, loopback |

On a LAN the first answer is the network's round trips (one for the QUIC handshake, one for the request) plus the
mailbox read when the address is not yet known; not measured here (no second computer).

## What a relay or a third party can observe, by mode

| Mode | Orbiters' backend | A relay | Others on the LAN | The router / ISP |
|---|---|---|---|---|
| LAN, no relay (default) | that a `link` item of N bytes changed (contents encrypted) | — | an mDNS service `_orbiters-link._udp` with a daily random tag, its IP and port; encrypted QUIC between two LAN addresses | nothing new |
| Internet, router-mapped, no relay | as above | — | — | a UPnP/PCP mapping request; encrypted QUIC between the two public addresses |
| No direct way, no relay | as above, plus F's direct messages (encrypted, ≤ 8 KB, timing and size) | — | — | HTTPS to the backend only |
| Own relay configured | as above | both device ids, both IPs, when, how much of the small RPC and of the hole punching; never picture bytes | as LAN | encrypted QUIC to the relay, then to the peer |

## Not here (listed, not half-done)

- The desktop runs the link only behind `experimental.device_link` (off, not in Settings) and, until stream F's
  `orbiters-sync` is merged, on an identity made per run with an empty device list: it admits nobody. Wiring: F's
  `Peers` and `link::publish`/`read_all` into `Peers`/`Signalling`, the device key from F's store, `peers_changed` on
  `devices_changed`/`key_changed`/`removed`, `signalling_changed` on `mailbox_changed` of kind `link`, the LAN key from
  the sync key.
- The RPC fallback through F's direct messages (a `Courier` beside `Link::call`) is stream S's (the only users of small
  RPC across the internet are its session hand-over and event host).
- No Windows Firewall rule is read: whether inbound LAN dials are allowed is not detected, so the status cannot yet say
  "this computer only dials out". Both sides dial on demand, so a pair where one side allows inbound still connects.
- macOS and Linux do not report metered networks here yet (always unmetered).
- mDNS discovery is not exercised by a test (a test may not listen on the network: Windows' firewall prompt); its tag
  is.
