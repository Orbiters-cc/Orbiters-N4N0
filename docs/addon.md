# The VRChat bridge: the app's side of its add-on

The bridge is a program of its own, which this repository does not hold. What is here: what the app and that program say to each
other (`crates/orbiters-addon`), what the app does of what it is asked (`orbiters-desktop/src/controller/addon_host/`), and how the app
gets, checks, starts and ends it (`orbiters-desktop/src/addon/`). Without it the app is whole: an account that has the feature is told
in Settings, Experimental, that none is available, and an agent that still has its address is told that it is not installed.

## The wire (`orbiters-addon`, `wire`), protocol 1

- **Where.** The program's standard input and output: anonymous pipes made for that one start, named nowhere, inherited by it alone.
  Never a TCP port, never a pipe with a name. The app compares the running program's
  image with the file it verified before it says anything.
- **Frames.** A `u32` length (little endian, at most 24 MiB) and JSON. A frame that cannot be read ends the connection.
- **First.** The app says `Welcome` (protocol, a secret made for this start, its version, its language, its word); the program answers
  `Hello` (the protocols it speaks, the same secret, its version) within 10 s, or it is ended. Another protocol is said in Settings.
- **The app's word** (`Authority`): who is signed in to Orbiters (an epoch), whether its server lets that account, Settings' switch,
  Pause. Each change has the next `revision`; whichever arrived last, the higher one holds. `withdrawn` is the last revision that took
  something back.
- **The program asks** (`Ask`, one for each request of `host::Host`), numbered in order, at most 64 at once, each with the revision it
  was made under. Every one is decided here, in `controller/addon_host/`, when it is done and not when it is listed: the grant, Pause,
  the person's permissions and answers, whose game, whose picture, which instance. One made under a revision before `withdrawn` is
  refused as stale, even once all is allowed again.
- **Handles** (games, instances, captures, leases) are the session's: random, and nothing to any other session. The connection is the
  session: its end gives back every lease, the camera first.
- **The person's orders** (Stop, Pause, Resume) come with the word they were given under, and are answered when they are done: within
  4 s, or the program is ended. An order of a word before one already heard changes nothing.
- **Agents' requests** (`McpAsk`): the app keeps the address, the token and the clients' entries (`front_door`), and hands on what is
  asked behind them; a client that goes away is said (`Gone`). The program never has the token.
- **What it says of itself** (`Said`): whether it can be asked, its log, what is wrong. It is shown, never believed for anything.

## Getting it (`orbiters-desktop/src/addon/`)

The contract with the server is `CONTRACT.md` 1.1 of the server's add-on routes; its vectors are `crates/orbiters-addon/tests/vectors`.

- `package`: the strict JSON, the two kinds of signed document (a manifest, a policy; Ed25519, over a prefix and the text, read only
  once the signature holds), and `decide::step`, which says what comes of an answer, a download's end, a start, the clock. Pure.
- `manager`: asks with the account's own credential, offers, fetches when the person presses **Install** (or accepts an update), checks
  every byte, asks once more, puts it in its place, keeps what it accepted in `state.json` before it acts on it. Nothing is installed
  or updated by itself.
- `store`: `<local data>/…/packages/<digest>/`, by environment; a package is never written over another, and its files are held against
  writing and renaming from their check until the program runs.
- `run`: starts the manifest's one program with no argument, without a window, and ends it: asked, then after 4 s made to. One that
  ends by itself three times in two minutes is left alone for five.
- It ends when its account, its environment, the server's yes, the policy or Settings' switch says so, 5 minutes at most after the last
  good answer, by the monotonic clock; a computer that slept asks first.

**The keys.** `orbiters_addon::package::PRODUCTION_KEYS` and `DEVELOPMENT_KEYS` hold the raw Ed25519 public keys, in base64, whose
signature is believed. Both are empty today: nothing is then asked, offered, fetched or started. The private keys are in neither
repository nor on the server.

**When the server has none** for an account it answers 404, the same for every reason, and Settings says that none is available. An
answer that did not come is said as such, and asked again.
