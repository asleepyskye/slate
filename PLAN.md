# slate plan

touchscreen streamdeck-ish thing. the host (sylveon) renders the whole ui on the gpu, jpeg-encodes it, ships it over usb to an esp32-p4. the p4 hw-decodes it into the panel framebuffer and sends touch back.

```
host                                              esp32-p4
gpui (headless wgpu) -> rgba readback -> rotate   usb bulk rx -> hw jpeg decode -> dpi fb
  -> jpeg (baseline 4:2:0) -> usb bulk out  ====> 
touch -> pointer events <- usb bulk in      <==== gt911 touch -> TouchInput msg
```

## where it's at (2026-11-29, end of session)

| phase | status |
|---|---|
| 0 builds + protocol | done, tested |
| 1 firmware fixes | done, **compile-checked only** (no hardware in the loop) |
| 2 host transport | done; usb link untested against a real device |
| 3 gpui spike | done: headless wgpu works, ~2.8ms render + ~6.5ms encode per frame |
| 4 tiles + config | done |
| 5 widgets (media, sysstats, audio) | done; cider untested against a live cider |
| 6 wasm plugins | done |
| 7 packaging | done: nix package, home-manager + nixos modules, flash script |

changes from the original plan, with the reasons in `DESIGN.md`:

- esp-idf is pinned to **5.5.2**, not 6.1 (esp-dev's python env can't do 6.1)
- host and firmware use separate toolchains and dev shells
- plugin nodes support `column/row/text/bar/spacer` with theme colours; no raw-pixel canvas yet
- tile gestures are routed by the deck's own grid geometry, not gpui hit-testing
- `DirectFrame` (partial updates) is still unimplemented on the firmware; the host only sends full frames

## ui library

**gpui, with slint as the fallback.**

- gpui's linux renderer moved from blade to wgpu in feb 2026 (zed #46758)
- linux headless wgpu rendering landed sep 25 2026 (zed #64718): offscreen render target, rgba readback
- catches:
  - gated behind `test-support` / `bench-support` features, meant for tests + benches
  - rejects software adapters by default (fine, sylveon has a real gpu)
  - no input injection mentioned
  - **unverified:** test contexts may use the deterministic test dispatcher, so timers/animations might not tick on wall clock. check this first.
- the plan if that bites: a small `slate-platform` crate that uses the real linux dispatcher + the headless renderer + feeds touch in as mouse events. gpui's platform layer is split into crates now (`gpui_platform`, `gpui_wgpu`) so this is doable, just not a stable api
- pin gpui to a zed git rev, bump on purpose
- `gpui-component` (longbridge) for prebuilt widgets if wanted; `longbridge/gpui-mobile` has an `offscreen` feature worth reading

fallback: slint. custom platform + render-to-buffer + pointer events is a first-class use case there, and `slint-interpreter` can load `.slint` markup at runtime which would suit plugins.

## architecture

```
lib/                protocol (shared with firmware)
firmware/           esp32-p4
software/           host app: usb thread, renderer, tile grid, config
widgets/media/      media data layer (mpris + cider), no ui, testable on its own
widgets/sysstats/   cpu / mem / gpu / temps / net / disk sampler
widgets/audio/      pipewire mixer data layer
widgets/...         other built-in data layers as they show up
plugin-api/         slate.wit + guest helper crate (phase 6)
```

- each widget = a data layer (async, ui-agnostic, owns its dbus/http/etc) + a gpui view that renders a `Tile`
- `Tile` trait: `size_hints()`, `render()`, `on_touch(evt)`, `on_tick()`
- the grid only sees `Tile`; wasm plugins plug in through a `WasmTile` adapter
- gestures are recognised once on the host (tap, long-press, swipe, drag) and delivered as events, so widgets don't each reimplement them

---

## phase 0: builds + protocol fixes

- flake: the esp-idf override set `rev = "v6.1"` but kept esp-dev's default v5.5.2 `sha256`, so nix silently reused the cached 5.5.2 source. it broke once that got gc'd. fixed by pinning the real v6.1 hash. firmware has probably been building against 5.5.2 until now
- delete `software/src/application.rs` (imports things that don't exist)
- build `software` from the root, `firmware` from `firmware/`. the old build.log shows `software` getting linked with `ldproxy`, i.e. the esp target leaked into the host build
- `lib/src/protocol.rs`:
  - `MsgKind::from_u8` is missing `4 => TouchInput`, so `max_metadata_len()` stops early and undercounts (TouchInput is the biggest at 32 bytes)
  - `Header::parse` / `Sendable::parse` use `from_bytes` / `try_from_bytes` on unaligned `[u8]` buffers. that panics, use `pod_read_unaligned`
  - `Header::new` does `last_seq + 1`, which overflows in debug. use `wrapping_add`
  - `Metadata` has no `TouchInput` variant
  - add a max body size to `Header::parse` (there's already a todo)
- `software/src/usb.rs`: endpoints are opened with `0` / `1`, should be `0x01` / `0x81`

verify: both crates build; `cargo test -p lib` round-trips every msg kind through header+metadata encode/parse, including at an odd buffer offset.

## phase 1: firmware that doesn't fall over

- `usb.rs`:
  - `tud_vendor_rx_cb` check is inverted (`!buffer.is_null() && bufsize > 0` returns early whenever there *is* data)
  - one `Vec` alloc per 512b chunk is heavy. swap for a freertos stream buffer / ring buffer
  - payload copy has no bounds check against the decoder `buf_size`, so it overflows on a big frame
  - rx writes into the same buffer the main thread decodes from. double-buffer the jpeg input
  - parse metadata instead of hardcoding `Frame`
  - `send()` never updates `TX_LAST_SEQ` and ignores the written count
  - resync on bad magic: scan forward for `MAGIC`, drop the partial frame
- `main.rs` touch loop:
  - no delay, so it spins a core and hammers i2c. use the gt911 int pin if the board has it, else poll ~10ms
  - `was_down` never gets set, so release is never sent
- orientation: the panel is 720x1280 portrait, `Display` says 1280x720 and the decoder asserts are swapped to match. pick one truth. easiest is the host renders rotated (free on gpu) and touch coords get mapped on the host
- `partitions.csv` is header-only but `espflash.toml` points at it. fill it in or drop the line
- single framebuffer means tearing. `num_fbs = 2` and swap

verify: a host test sender streams 1000 jpegs with no reboot, the fps is logged on device, and touch down/move/up all arrive.

## phase 2: host transport

- usb on its own thread: `frames_out` channel in, `touch_in` channel out
- hotplug + reconnect (nusb watch api)
- jpeg encode: `turbojpeg` (fast) or `jpeg-encoder` (pure rust). baseline, 4:2:0, which the p4 hw decoder takes
- udev rule for `303a:4001` with `uaccess`, so no root. add it to the sylveon config in `~/cfg/nix` when ready

verify: a test pattern hits the screen at 30fps (the panel's dpi config is 30hz) and touch events print on the host.

## phase 3: gpui spike (timebox ~1 week)

- headless render 720x1280 → readback → rotate → encode → device
- check that timers/animations tick on wall clock; if not, build `slate-platform`
- touch → gpui mouse down/move/up
- render only when something changed

go/no-go: a button tap works end-to-end, an animation is smooth, and the whole pipeline is under ~33ms per frame. otherwise switch to slint.

## phase 4: tile grid + config

- `Tile` trait, grid layout, pages, swipe between pages
- config in toml (or kdl), hot reload
- later: partial updates via `DirectFrame` with dirty rects
- first built-ins: clock, command button, page switch, **media** (below)

verify: a config file drives a 2-page deck, buttons run commands, edits reload live.

## phase 5: built-in widgets

each data layer is its own crate with no ui dependency, so all three can be built and tested **now**, in parallel with phases 1–3. they all follow the same shape: an async task owns the source and publishes a `tokio::sync::watch::Receiver<State>`, commands go in through a handle, and a `watch` example prints the state live.

### 5a. music (media player + cider)

#### sources

**mpris (any player, the base layer)**
- `zbus` with the tokio feature (software already uses tokio)
- discover players: list `org.mpris.MediaPlayer2.*` names, and watch `NameOwnerChanged` for players coming and going
- state from `PropertiesChanged` on `org.mpris.MediaPlayer2.Player`: `PlaybackStatus`, `Metadata` (`xesam:title`, `xesam:artist`, `xesam:album`, `mpris:length`, `mpris:artUrl`, `mpris:trackid`), `Shuffle`, `LoopStatus`, `Volume`, `CanGoNext`/`CanGoPrevious`/`CanSeek`/...
- `Position` does **not** emit PropertiesChanged. read it on (re)attach, listen for the `Seeked` signal, and extrapolate in between from `rate * elapsed`
- controls: `PlayPause`, `Next`, `Previous`, `SetPosition(trackid, pos)` (needs `mpris:trackid`), set `Volume` / `Shuffle` / `LoopStatus`
- active player = most recently playing one; long-press cycles through players

**cider (extras, layered on top when cider is the active player)**
- rpc at `http://localhost:10767/api/v1/playback`. the docs say to use `[::1]:10767` if `127.0.0.1` breaks with ipv4 off
- auth: `apptoken: <token>` header (no `Bearer`). token comes from cider → settings → connectivity → manage external application access. read it from the slate config or a secrets file (sops/agenix works fine), never hardcode it
- `GET /active` (204) to check liveness, `GET /now-playing` → `info { name, artistName, albumName, durationInMillis, currentPlaybackTime, inLibrary, inFavorites, shuffleMode, repeatMode, hasLyrics, hasTimeSyncedLyrics, artwork, ... }`
- the extras mpris can't do:
  - `POST /set-rating {"rating": -1|0|1}`: like / dislike
  - `POST /add-to-library`
  - `GET /queue`: up-next list. the docs disagree on 0 vs 1 based indices, so test it before relying on it
  - `POST /play-next` / `/play-later {"type","id"}`
  - high-res artwork: the artwork url is (as far as i know, confirm) an apple template with `{w}x{h}`, swap in 600x600
- no documented event stream, so poll `/now-playing` at ~1hz while cider is active, and immediately after any action. mpris signals still drive the fast stuff (play state, track change)
- if cider isn't running or the token is wrong, the extras quietly disappear and plain mpris carries on

#### state

```rust
struct NowPlaying {
    player: PlayerId,
    status: Status,              // playing / paused / stopped
    title: String,
    artist: String,
    album: String,
    art: Option<ArtHandle>,      // decoded + cached by url
    length: Option<Duration>,
    position: Position,          // last known + timestamp + rate, extrapolated on read
    shuffle: Option<bool>,
    repeat: Option<Repeat>,
    volume: Option<f64>,
    caps: Caps,                  // can_next, can_seek, ...
    cider: Option<CiderExtras>,  // rating, in_library, has_lyrics, queue
}
```

- the data layer publishes a `watch::Receiver<NowPlaying>`; the tile just renders whatever is in it
- artwork: `file://` or `https://` → fetch → decode (`image`) → lru cache keyed by url. a blurred copy for the big tile background

#### tile sizes

- **1x1**: artwork + play/pause overlay. tap = play/pause, swipe = next/prev
- **2x1**: art, title/artist, prev / play / next
- **4x2 (full)**: art, title/artist/album, scrubbable progress bar, prev/play/next, shuffle/repeat, volume slider. with cider: heart (rating) + add-to-library, plus an up-next strip

gestures: tap = play/pause, horizontal swipe = next/prev, drag on progress = seek (on release, not continuously), long-press = player picker.

#### verify

- `cargo test -p media`:
  - spin up a fake mpris player with `mpris-server` on a private session bus (`dbus-run-session`), check that state tracking, `Seeked` handling and position extrapolation work
  - fixture json for `/now-playing` → `CiderExtras` parsing
- `cargo run -p media --example watch`: prints `NowPlaying` diffs live while cider plays. play/pause/skip/like in cider and watch it update
- end-to-end once phase 4 is in: the 4x2 tile on the device follows cider, and every button works

### 5b. system stats

#### sources

- `sysinfo` for cpu (total + per core), mem/swap, load avg, uptime, networks (rx/tx byte counters), disks (space), and temps through its `Components` (hwmon)
- disk io: `/proc/diskstats` read/write sector counters → bytes/s (sysinfo only gives per-process io)
- gpu, picked at runtime from whatever exists:
  - amdgpu: `/sys/class/drm/card*/device/gpu_busy_percent`, `mem_info_vram_used` / `mem_info_vram_total`, and the matching hwmon for `temp1_input` + `power1_average`
  - nvidia: `nvml-wrapper` (dlopens `libnvidia-ml`) behind a cargo feature, so it costs nothing on amd boxes. **not built yet**, sylveon is amd
  - intel/none: the gpu section is just `None`
- counters (net, disk) turn into rates by diffing samples against a monotonic timestamp, never by assuming the interval

#### state

```rust
struct Snapshot {
    at: Instant,
    cpu: Cpu,                    // total %, per-core %, freq
    mem: Mem,                    // used / total, swap used / total
    load: [f64; 3],
    gpus: Vec<Gpu>,              // busy %, vram used / total, temp, watts
    temps: Vec<Temp>,            // label, °c, critical
    net: Vec<NetRate>,           // iface, rx b/s, tx b/s
    disks: Vec<DiskRate>,        // device, read b/s, write b/s
}
```

- sampled at 1hz by default (configurable). the 4x2 tile can ask for 2hz while it's visible
- a fixed ring buffer (~120 samples) of history for sparklines, published alongside the latest snapshot
- configurable filters: which ifaces, disks, temp sensors (by default, skip loopback, virtual ifaces like `veth*`/`docker*`/`virbr*`, and loop/ram devices)

#### tile sizes

- **1x1**: one metric, big number + sparkline behind it (pick cpu / mem / gpu / a temp / net in config). tap cycles to the next metric
- **2x1**: cpu + mem side by side, or net up/down
- **4x2 (dashboard)**: per-core bars, mem + swap, gpu busy/vram/temp/watts, top temps, net up/down sparklines, disk r/w
- long-press any of them: top 5 processes by cpu (sysinfo already has them)

#### verify

- `cargo test -p sysstats`: the rate math (counter deltas, counter wraparound/reset handled as "skip this sample", odd intervals), the ring buffer, iface/disk filtering, and parsing `/proc/diskstats` + amdgpu sysfs from fixture text
- `cargo run -p sysstats --example watch`: prints a line per second. sanity check against `btop` / `nvtop`

### 5c. audio mixer (pipewire)

#### sources

- v1 uses the pipewire/wireplumber cli tools, which are already installed on nixos with pipewire enabled, so there are no native deps and no flake changes:
  - read: one long-running `pw-dump --monitor --no-colors`. it prints a json array of objects, then more arrays as things change; a removed object shows up with `"info": null`. parse the stream with `serde_json::Deserializer::into_iter`, keep a map of id → object
  - write: `wpctl set-volume <id> <0.0-1.5>`, `wpctl set-mute <id> 1|0|toggle`, `wpctl set-default <id>`
- if the cli approach turns out flaky or slow: swap to `pipewire-rs` behind the same api (needs libpipewire + clang in the dev shell)
- what to pull out of the dump:
  - nodes (`PipeWire:Interface:Node`) by `info.props["media.class"]`:
    - `Audio/Sink`: output devices
    - `Audio/Source`: input devices (mics)
    - `Stream/Output/Audio`: apps playing sound
    - `Stream/Input/Audio`: apps recording
  - names: `application.name` → `node.description` → `media.name` → `node.name`, first one that exists. icon: `application.icon-name`
  - volume + mute: `info.params.Props[0]`, with `channelVolumes` (linear) and `mute`. displayed volume = cube root of the average, which matches wpctl / pavucontrol
  - defaults: the `PipeWire:Interface:Metadata` object with `metadata.name == "default"`, keys `default.audio.sink` / `default.audio.source`, value `{"name": <node.name>}`

#### state

```rust
struct Mixer {
    sinks: Vec<Device>,          // id, name, volume, muted, is_default
    sources: Vec<Device>,
    playback: Vec<Stream>,       // id, app name, icon, volume, muted, target sink
    recording: Vec<Stream>,
}
```

- commands go through a `MixerHandle`: `set_volume(id, v)`, `set_mute(id, bool)`, `toggle_mute(id)`, `set_default(id)`
- slider drags get coalesced: at most one `wpctl` call per ~50ms per node, and the last value always gets sent
- optimistic updates: the ui shows the new value right away, and the next pw-dump event confirms or corrects it
- later: move a stream to another sink (`target.object` in the default metadata), peak meters (needs a real pipewire capture stream, so `pipewire-rs`)

#### tile sizes

- **1x1 mic**: big mute toggle, red when muted. the one you'd actually reach for mid-call
- **1x1 output**: default sink volume as a ring, tap = mute, vertical drag = volume
- **2x1**: master volume slider + the default output's name, tap the name to switch output device
- **4x2 (mixer)**: one vertical slider per playback stream + master, app icon on top (tap = mute), output/input device pickers on the side

#### verify

- `cargo test -p audio`: parse a real `pw-dump` captured from sylveon (saved as a fixture), plus a hand-written `--monitor` update sequence (a stream appears, its volume changes, it gets removed, the default changes), and the volume curve math
- `cargo run -p audio --example watch`: prints the mixer; change things in pavucontrol and watch them update. `--example set` runs a volume / mute round-trip on a chosen stream

## phase 6: wasm plugins

- wasmtime + the component model, with the api defined in `plugin-api/slate.wit`
- plugins can't run gpui (wasm + gpu boundary), so they **describe** ui and the host renders it:
  - `render() -> list<node>`: a flat list with parent indices, because wit has no recursive types. nodes: `text`, `icon`, `image(rgba)`, `progress`, `stack`, `grid`
  - `canvas(w, h) -> list<u8>`: an escape hatch for plugins that want to draw their own pixels
  - events: `on-press(id)`, `on-release`, `on-drag`, `on-tick`
  - capabilities are opt-in per plugin in config: `http` (wasi-http), `run-command`, `send-keys`, `state-store`
- a guest template crate (`wit-bindgen`) + one example plugin

verify: drop a `.wasm` in the plugins dir and it shows up without rebuilding the host.

## phase 7: packaging

- flake package for the host + a home-manager module (systemd user service, config path)
- nci output for the firmware build/flash
- udev rule in the sylveon config

---

## widget ideas

**build first** (built-in, they cover most of the plumbing):

| widget | what | how |
|---|---|---|
| media | phase 5a | mpris + cider rpc |
| system stats | phase 5b | `sysinfo`, `/proc/diskstats`, amdgpu sysfs / nvml |
| audio mixer | phase 5c | `pw-dump --monitor` + `wpctl` |
| clock / timer | clock, timer, stopwatch, pomodoro | none |
| command button | run a command, colour by exit code, optional output peek | `tokio::process` |
| workspaces | workspace switcher + focused window title | compositor ipc (niri / hyprland / sway, whichever you're on) |

**good first wasm plugins** (they only need http, so they test the plugin api):

- weather: open-meteo, no api key
- synced lyrics: lrclib.net keyed by title/artist/album/duration from the media widget (cider's own lyrics endpoint is listed as broken). sends track info to an external service, so opt-in
- github: pr / ci status for a few repos
- home assistant: toggles + sensor readouts

**nix-flavoured:**

- flake input age ("nixpkgs is 23 days old"), tap to `nix flake update`
- rebuild button: runs `nixos-rebuild switch` (via sudo/polkit), shows a progress / fail state, plus current generation number
- systemd unit status: green/red dots for chosen units (user + system), tap to restart
- nix store size + a gc button

**desktop / streaming:**

- obs: scene switch, record/stream toggle + timer (obs-websocket)
- discord/vesktop: mute/deafen via keybinds
- clipboard history: last n entries, tap to re-copy (`cliphist`)
- text snippets / macros: types text or key combos (`wtype` / `ydotool`)
- dnd toggle for the notification daemon
- bluetooth: connect/disconnect headphones, battery levels (bluez + upower over dbus)
- screenshot / color picker buttons

**fun / ambient:**

- audio visualiser: pipewire monitor capture → fft bars (costs frames, maybe 1x2 only)
- photo frame / screensaver after idle (also stops burn-in)
- calendar agenda (ics / caldav)
- tiny pet that reacts to cpu load :3

---

## next: smooth, quick transitions

goal: page swipes, opening/closing fullscreen views and slider drags that feel instant (<50ms touch-to-photon) and move at 60 fps.

### where the time goes today

touch poll (10ms) → usb → host gesture → gpui render (~2.5ms) → rotate + dither + jpeg (~7ms) → usb bulk (~150-250kb) → hw jpeg decode → flip on the next vsync. the panel runs at ~55 Hz in 565 mode and ~38 Hz in the new 888 mode; the host currently draws at most 30 fps.

### steps

1. **measure first.** stamp each frame with a sequence number and a host timestamp in `Frame.flags`/metadata, have the firmware log decode + flip times and echo the last shown seq back with touch reports. that gives real touch-to-photon numbers instead of guesses
2. **host animation clock.** run the frame loop at 60 fps while anything is animating, and drop back to on-change when idle. use gpui's `with_animation` + easing for opacity/offset, driven by the existing `advance_clock`. animations: page slide (follow the finger during a drag, spring to the page on release), fullscreen open/close (scale + fade from the tile's rect), slider fills, press highlight fade
3. **follow the finger.** for page swipes, render the drag offset live instead of waiting for the swipe to finish. this matters more for perceived speed than raw fps
4. **cheaper frames while animating.** drop jpeg quality to ~75 during motion and go back to q90 for the settled frame. dither only the settled frame. a pipelined encoder (render frame n+1 while n encodes) keeps render and encode overlapped
5. **firmware pacing.** decode into the back buffer and flip on vsync (`on_refresh_done` callback) instead of immediately, so there's no tearing mid-transition. drop stale frames if a newer one is already queued
6. **panel refresh.** 888 at 60 Hz needs ~1.5 Gbit/s over 2 lanes: try `lane_bit_rate_mbps = 1000` with a ~62 MHz dpi clock. if the hx8394 won't take it, keep 565 + dither for 60 Hz, or accept ~38 Hz in 888
7. **partial updates.** implement `DirectFrame` (dirty rect → small jpeg → ppa blit into the framebuffer) for slider drags and progress bars, where only a small area changes
8. **device-side transitions, if 1-7 aren't enough.** cache the current and next full frames on the device and let the p4's ppa do the slide/fade at panel rate, so animations stop depending on usb + jpeg per frame

verify: the latency numbers from step 1 before and after each step; a target of <50ms touch-to-photon and no dropped frames during a page slide.
