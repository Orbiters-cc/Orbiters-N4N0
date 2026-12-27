# The link between one member's devices: decisions (sync 1130, stream L)

The short-term bridge of `SPEC.md` (night-1119/sync-1130): a member's own devices talk to each other directly, for
small requests (`orbiters/rpc/1`) and for pictures (`orbiters/blobs/1`). The long-term bridge (the Orbiters backend's
encrypted mailbox and direct messages) is stream F's; this crate uses it only to learn where the other devices are.

## Version

- **iroh `=1.5.0`** (released 2026-11-19), with `noq =1.5.0` (n0's QUIC, the fork of quinn under iroh 1.x, taken
  directly only for `StreamAffinity`, which iroh does not re-export). Pinned exactly: iroh's API moved at every minor
  release until 1.0 (discovery became `address_lookup`, `Endpoint::builder` takes a preset, `NodeId`/`NodeAddr` became
  `EndpointId`/`EndpointAddr`), and the stream-affinity API this crate relies on is new in 1.x.
  Built from `vendor/iroh`, with one change of ours (`vendor/iroh/ORBITERS.md`): the path of a connection that closed is not kept for new dials.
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
- **COM on Windows** (2026-12-21): iroh reads the default route through WMI, on threads that join no COM apartment, and
  relies on whichever multithreaded apartment another thread keeps open. `Link::start` holds one for the process
  (`hold_the_apartment`): without it, that other thread's leaving unloaded WMI under the question
  (`tests/com_apartment.rs`).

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
   with none, reset (the receiver keeps what it has and resumes later). The same holds for a blob's request and for a call
   that must go direct, and its reply: iroh closes the paths a connection can do without moments after it was made, and
   what is bound to a closed path is never sent (until 2026-12-26 such a call waited its whole 20 s). The receiver also refuses to ask when it sees no
   direct path (3 s grace for a punch in progress). A relay of anyone's therefore never carries picture bytes, with or
   without decision 1: the rule does not depend on which relays are configured. Proven by
   `tests/relayed.rs::a_relayed_connection_carries_rpc_and_not_one_blob_byte` (a relay in the test; the relay carried
   under 64 KB around a 4 MB blob request, the sender wrote 0 blob bytes).
3. **Finding peers, three ways, no third party**:
   1. *LAN*: our own mDNS with the `mdns-sd` the app already has, service `_orbiters-link._udp`, one TXT value: a BLAKE3
      tag keyed with a LAN key over the device id and the day. Only the member's devices can tell whose tag it is; to
      anyone else on the network it is random and changes every day; instance and host names are the tag's first
      characters, never the computer's name. The LAN key comes from the account sync key (amendment in SPEC.md). Over
      IPv4 only, the only addresses taken from it. An announcement that cannot settle on a name (the daemon still probes
      for one after some twenty seconds) is ended for half an hour and starts anew (`mdns.rs`); looking goes on.
      Why: mdns-sd before 0.22 could rename itself without end (its issue 545). Shown with 0.21.6 and 0.21.7, a queue in place of
      their sockets and a list in place of the system's interfaces: an interface with a link-local and two temporary IPv6
      addresses goes to another network and comes back with its old IPv4 address last in the list, beside two new IPv6
      ones, all found by one look. The known IPv4 address makes the service "announced" while the new ones are probed for,
      so the daemon answers its own probe, looped back by multicast, with its link-local address too, takes that for
      another device's and tries the next name: 10 runs of 10, some 10 KB/s; none with 0.23.1, none without IPv6. A
      device resting this way still finds the others and can dial them; they find it by the address they know or the
      mailbox, and only without both must it call first.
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
   announcements and once a minute, for the day's tag and the look at its own probes; the address publisher wakes on address changes).
8. **One connection per device and protocol, all revoked together** (review 1130, B13): every connection is tracked;
   when two devices dial each other at once both keep the one dialled by the lower id (the same choice on both sides),
   and a device that dials again replaces its own older connection; the loser is closed at once. A removed device loses
   every connection (its transfers end with them), and its requests are refused again after their body arrives and
   before a reply is written; a blob being sent checks the list before every 256 KB.
9. **Bounds against an approved device that misbehaves** (S05): per device 200 requests a second (burst 400) and 16
   handled at once, 64 handled at once in all (RPC, events and blob requests alike; over: `Busy`, or an event dropped);
   64 connections in all; a write that makes no progress for 30 s (a reply, a piece of a blob, the wait for the last
   acknowledgement) ends its stream and frees its upload slot; uploads share 40 MB/s by default; downloads reserve their
   bytes so that two never count the same free space.
10. **The blob folder's files** (S04): never opened through a link or a reparse point (the folders and the partial file
    are checked, files are opened with `O_NOFOLLOW` / `FILE_FLAG_OPEN_REPARSE_POINT`); a cached blob is used only when
    its bytes are still its hash; a verified file is published with a hard link, which fails when the name exists (no
    replace, no gap between a check and a rename; a rename after a look on disks without hard links).
11. **Outbound-only** (the firewall): the platform says whether incoming connections reach the endpoint's port
    (`Config::inbound`; on Windows the firewall's own manager, `INetFwMgr::IsPortAllowed` for the program and the UDP
    port, read-only: no rule, no prompt, no elevation), at start and at each `peers_changed`. Blocked: the device does
    not announce itself on the LAN (it still looks), its `link` record says `outbound_only`, the others do not dial it
    (`LinkError::OutboundOnly`) and wait for its call, after which both ask on that connection. `LinkStatus::inbound`
    and `outbound_only_peers` are for the UI ("this computer only calls out").
12. **The address record** (S06) is published again every day (less up to three hours, at random) without a change,
    well before the mailbox item expires (7 days); a relay-only address is published when relays are allowed; a relay
    named in another device's record is used only when it is one of this device's own relays.
13. **The approved list is the account's verified roster** (B03): `Peers::approved()` decides admission, so it must be
    the roster `orbiters-sync` authenticates (signed additions and removals), never the server's word alone.

## Round 3 (2026-11-30): wired to the account's verified devices (orbiters-sync v2)

14. **Who is admitted is the verified roster.** The desktop's devices actor (one per environment and member, DESIGN-V2
    §7) owns the link while this device is a member of its account's verified device log and the flag is on.
    `Peers::approved()` is that log's roster from the device's own head (minus itself), updated at each of the actor's
    turns; a change closes every connection of a device no longer in it (decision 8). The link's identity is the
    account's device key (DESIGN-V2 A13): another account or environment, signing out, being removed or "Start again"
    (a new key) ends the endpoint, and a new one starts with the new key.
15. **Addresses are the account's `link` items** (`orbiters_sync::link::publish`/`read_all`): encrypted, signed by their
    writer and checked against the log (A3); the link's publisher asks the actor to write them (refresh every day, the
    item lives 7 days). The LAN key is derived from the current epoch's sync key with BLAKE3's purpose-labelled key
    derivation (`lan_key_from`), so it changes at every rekey.
16. **Reverse initiation.** A device that can only call out is asked to call back: over its RPC connection when one is
    open (the built-in `dial` request, which is also how a working RPC connection gets a blob connection), else through
    a `dial` item in the mailbox addressed to it (source `<from>><to>`, 10 minutes; acted on only when its writer — verified by
    the log — is the `from` device and it is a member). The request waits up to 30 s for the call. Two devices that both
    only call out: refused at once (`BothOutboundOnly`).
17. **Only reads are repeated.** A request lost with a connection that lost the tie-break is asked again only when its
    kind is `idempotent` (ping, hello, dial, pictures.index); stream S's kinds are never repeated by the link.
18. **Status for the UI.** `PeerPath::Direct { lan }` (the other end's address is a private one) and `Unreachable` (the
    last try failed); `reach_all` keeps a connection to every reachable member (tried again at most every 5 minutes, at
    once when the roster or the addresses change). Settings, My devices shows one quiet line a device.

## Cost (measured 2026-11-30, Windows 11, release profile of the workspace: thin LTO, one codegen unit, stripped)

| What | Number | How |
|---|---|---|
| Program size added | **≈ 9.4 MB** (of which the port mapper 2.5 MB) | `examples/idle.rs` 15.39 MB against `examples/size_baseline.rs` 5.94 MB, which links the same runtime and the HTTPS stack `orbiters-desktop.exe` already has (reqwest, hyper, rustls with ring); 12.85 MB for `idle` without `port-mapping`. Built in a separate workspace that uses the crate as the desktop does (inside this workspace the crate's dev-dependencies would turn on iroh's `metrics` and `test-utils`). `orbiters-desktop.exe` is about 110 MB. |
| An endpoint at rest | **2.7 MB** private bytes, **1.9 MB** private working set, CPU **< 0.015 %** of one core (under the timer's 15.6 ms in 107 s), 2 more threads | `idle` alone (whole process, runtime included), 20 s to settle then 107 s, `sample.ps1` (Get-Process + `Win32_PerfFormattedData_PerfProc_Process`) |
| Two endpoints linked, at rest | **3.7 MB** private bytes, **2.7 MB** private working set, CPU **< 0.015 %** | `idle --peer`: one open connection (iroh's heartbeat keeps it) |
| First answer on a new connection | **2.7 ms** (loopback, release); 4.1 ms (debug) | `tests/soak.rs`: mailbox read, dial, handshake, one request |
| One request on an open connection | **0.15 ms** | soak |
| Small requests | **≈ 46 000 a second** (5 000, 32 at a time) | soak, release, with the per-device budget lifted (by default one device gets 200 a second, burst 400, 16 at once: decision 9) |
| Blob throughput | **≈ 200 MB/s** (200 MB with a drop at 60 MB, resumed, verified) | soak, release, loopback, upload budget lifted (40 MB/s by default) |

On a LAN the first answer is the network's round trips (one for the QUIC handshake, one for the request) plus the
mailbox read when the address is not yet known; not measured here (no second computer). The soak's numbers come from a longer
form of that test (5 000 requests and a 200 MB blob, timed); the one kept checks the same without timings.

## What a relay or a third party can observe, by mode

| Mode | Orbiters' backend | A relay | Others on the LAN | The router / ISP |
|---|---|---|---|---|
| LAN, no relay (default) | that a `link` item of N bytes changed (contents encrypted) | — | an mDNS service `_orbiters-link._udp` with a daily random tag, its IP and port; encrypted QUIC between two LAN addresses | nothing new |
| Internet, router-mapped, no relay | as above | — | — | a UPnP/PCP mapping request; encrypted QUIC between the two public addresses |
| No direct way, no relay | as above, plus F's direct messages (encrypted, ≤ 8 KB, timing and size) | — | — | HTTPS to the backend only |
| Own relay configured | as above | both device ids, both IPs, when, how much of the small RPC and of the hole punching; never picture bytes | as LAN | encrypted QUIC to the relay, then to the peer |

## Not here (listed, not half-done)

- The link runs only behind `experimental.device_link` (off, not in Settings), inside the account's devices actor of
  `orbiters-sync` v2 (round 3, below); nothing of it shows unless that flag is on.
- No relay: two devices that both can only call out (their firewalls) cannot connect (`LinkError::BothOutboundOnly`,
  "not possible right now" for both); and a device behind a NAT that maps no port cannot be reached from the internet.
- Nothing serves blobs yet in the app (`AccountLink::serve` waits for the picture index, stream P), and no RPC kind has a
  handler beyond the link's own (`ping`, `hello`, `dial`): streams S and P add theirs.
- macOS's application firewall and Linux' are not asked (`Inbound::Unknown`, treated as allowed).
- macOS and Linux do not report metered networks here yet (always unmetered).
- mDNS discovery is not exercised by a test (a test may not listen on the network: Windows' firewall prompt); its tag
  is.
