# slate: design + decision log

what got built in the session of 29–30 nov 2026, why it's built that way, what's verified and what isn't, and what this session says about llm-written code in open source. everything in here comes from this repo and this session; there are no outside examples.

`PLAN.md` = what's planned. `PROGRESS.md` = where work stopped. this file = why.

---

## 0. summary + main takeaways

### what exists now

- **a working device.** the human's esp32-p4 + 5" touchscreen runs the firmware from this session and shows the host app's frames over usb. touch works, and the human uses it with their real music player and discord
- **the host app** (`slate`): gpui rendered headless, jpeg'd, sent over usb. pages of tiles + a hero/glance/dock home layout, fullscreen views with open/close animations, widgets for media (any mpris player, plus cider's likes, queue and synced lyrics), system stats, the pipewire mixer, discord voice (who's talking, mute/deafen, per-person volume, quick-join, message toasts), a clock, and sandboxed wasm plugin tiles
- **around it:** a screen mirror over http, a localhost web config editor, nix packaging + home-manager/nixos modules, and a 3d-printable case
- **48 commits** over two days. 14,372 lines of rust, of which 13,749 (96%) come from session commits by `git blame`; 108 tests; 194 more crates in the dependency graph (section 5)
- **open problems:**
  - the device sometimes drops back to its splash screen. the cause was never seen; this session shipped likely fixes plus diagnostics (3.24)
  - the nix package build isn't verified
  - the case's first test fit failed in two places (screw size, display ribbon). both were changed and not re-checked

### takeaways for the talk (details in section 6)

1. **speed outruns review.** a whole product's worth of code, firmware changes, packaging and a physical case arrived over two days, most of it in the first few hours. nobody has reviewed any of it. in an open source project, that review would land on volunteers (6.8)
2. **the tests share the model's blind spots.** the code, the fakes, the fixtures and the tests all came from the same model. discord was "tested" against a fake discord written from the same memory, and broke on first contact. lyrics were "tested" with a token the human's real config never had. the mirror's test checked bytes on the wire, not what a browser shows (6.3, 6.20, 6.21, 6.24)
3. **confident fixes without a root cause.** the disconnect fix and the lyrics-freeze fix are hypotheses, and so are several firmware changes. they were asked for as fixes and they read like fixes. only this document says which ones were never confirmed (6.15, 6.23)
4. **decisions that belong to maintainers arrive pre-made.** these include the esp-idf version downgrade, the dropped zed patch, backdated commits authored as the human, toolchain splits and dependency weight. they were made to get things to build, not argued about in review (6.4, 6.6, 6.10)
5. **upstream pays and gets nothing back.** the model read crates' source, docs and drawings to fix its own out-of-date knowledge. it found bugs in espflash, esp-dev and cider's docs, and reported none of them (6.1, 6.7, 6.12)
6. **it touched real things.** it played audio through the human's machine, made web requests, ran its app against the human's live music player and config (read-only, by choice), and handled a pasted api token. the care taken was the model's own choice. nothing enforced it (6.9, 6.13, 6.16)
7. **the other side is real too.** it found real bugs in the human's code and verified visually instead of assuming. it also flagged its own unverified claims, which this document does all the way through (6.26)

---

## 1. the project

slate is a touchscreen streamdeck-ish device:

- **firmware/**: esp32-p4 + 720x1280 mipi-dsi panel (hx8394) + gt911 touch. receives jpeg frames over usb bulk, hw-decodes them into the framebuffer, sends touch back
- **lib/**: the usb protocol shared by host and firmware
- **software/**: the host app (`slate`): gpui rendered headless, the tile deck, gestures, the usb link, the wasm plugin host
- **widgets/**: ui-free data layers: `media`, `sysstats`, `audio`, `discord`
- **case/**: the 3d-printable enclosure (openscad)
- **plugin-api/** + **plugins/**: the wasm plugin interface and two example plugins
- **nix/**: home-manager + nixos modules

before this session, all of the code (firmware, lib, the iced demo in software, the flake) was written by the human owner. this session (claude opus 5.5 in claude code) rewrote `software/`, wrote everything in `widgets/`, `plugin-api/`, `plugins/` and `nix/`, did the firmware phase 1 rework, changed the flake substantially, and wrote the tests and the markdown docs.

---

## 2. session timeline

all times local (utc-5), 2026-11-29.

| time | what |
|---|---|
| 10:13 | prompt 1: "write a plan for finishing this project", find a modular rust ui lib (gpui preferred), wasm plugins |
| 10:13–10:17 | read the repo, searched the web for gpui headless rendering, sent a subagent to read two zed prs. plan delivered in chat |
| ~10:17 | prompt 2: music widget (media player + cider), widget ideas, write the plan to a file. `PLAN.md` written after reading cider's rpc docs (via a subagent) |
| ~10:20 | prompt 3: add system stats + audio mixer to the plan, start implementing, log progress, git init, backfill commits, don't push |
| 10:20–10:32 | git init, history backfill, dev shell repair (esp-idf hash), plan + progress docs |
| 10:35 | phase 0 committed (protocol fixes + tests) |
| 10:40–10:41 | media crate committed |
| 10:44 | sysstats crate committed |
| 10:48 | audio crate committed |
| ~10:49 | prompts 4–6: write this doc, add usage stats, no external examples |
| 10:50 | `DESIGN.md` committed |
| ~10:51 | prompt 7: "continue / finish it" |
| 10:51–11:01 | firmware build attempts: real esp-idf 6.1 fails python checks, then component manager; pinned to 5.5.2, builds |
| 11:04 | firmware phase 1 committed (compile-checked) |
| 11:04–11:13 | gpui spike: zed needs rust 1.100, which breaks the esp target; then a glibc mismatch with the system's mesa. ended with split toolchains + split nixpkgs, first headless frame rendered |
| 11:21 | host app committed (deck, tiles, gestures, usb, config) |
| 11:25 | wasm plugins committed |
| 11:29 | firmware made flashable (partition table, espflash config, app descriptor, flash.sh) |
| 11:34 | packaging (nix package, modules), docs |
| 11:43 | firmware on the real board: splash screen, touch fixes |
| 12:02–12:29 | fullscreen widgets + visual redesign, banding fix, cider lyrics, transitions, dynamic frame rate |
| 12:37–12:55 | tear-free 60 Hz flips, home layout (hero + glances + dock), mirror, custom backgrounds, lyrics retries |
| 13:01 | web config editor |
| 13:11–13:19 | discord voice: data layer, then the widget |
| 14:36–14:58 | lyrics for library tracks, discord round two (arrpc skip, volume, join/leave, toasts), logging finally wired up, bigger toasts |
| 17:28 | 3d-printable case |
| 23:28–23:33 | mirror one-frame-behind fix, hero without lyrics, smoother lyrics, usb keepalive + reset reason, case v2 (hidden usb-c, thinner) |
| 23:35–23:46 | design doc summary + takeaways, case v3 (debug port hole put back, roomier pocket, rounded edges) |
| **30 nov** 10:57 | case: thin spots fixed, inner screen holes removed |
| 11:19–11:27 | first test fit: M1.6 holes for the P4-Pico, debug port removed, board lowered for the display ribbon |

---

## 3. decisions

each one: what, why, what else was on the table, what it costs.

### 3.1 ui library: gpui (built, see 3.12)

- **what:** gpui, rendered headless on wgpu, read back to rgba, jpeg'd and sent over usb. slint is the fallback
- **why:** the human asked for gpui. gpui's linux backend moved to wgpu, and a headless wgpu renderer landed upstream (zed pr #64718, merged 2026-09-25), which is the missing piece for offscreen rendering
- **resolved:** the renderer is gated behind `test-support`, and the headless context does run on a deterministic test dispatcher. it also exposes `advance_clock`, so the frame loop feeds wall-clock time in (3.12)
- **alternatives:** slint (custom platform + render-to-buffer is a first-class use case), iced (already a dependency, has headless test rendering)
- **cost:** pinning gpui to a zed git revision means tracking an unstable, editor-first api

### 3.2 widgets as ui-free data layers first

- **what:** each widget is its own crate with no ui dependency. an async task owns the source, publishes a `tokio::sync::watch::Receiver<State>`, and takes commands through a handle. each crate has a `watch` example that prints live state
- **why:** the renderer isn't chosen yet (3.1). this way widgets get built and tested now and survive a switch from gpui to slint. it also keeps dbus/http/subprocess code out of render code
- **cost:** one more layer between data and pixels

### 3.3 media: mpris as the base, cider rpc on top

- **what:** zbus watches every `org.mpris.MediaPlayer2.*` name (`NameOwnerChanged`, `PropertiesChanged`, `Seeked`). cider's local rpc (`localhost:10767`, `apptoken` header) is polled about once a second for what mpris can't give: like/dislike, in-library, lyrics flags, up-next
- **why:** mpris covers every linux player. cider's rpc has no documented event stream, so polling is the only option there. mpris signals drive the fast-changing stuff (play state, track changes)
- **details:**
  - on any change signal the whole property set is re-fetched (`GetAll`) instead of applying deltas. one extra round trip, much less state to get wrong
  - `Position` never emits a change signal, so position is stored as (value, timestamp, rate) and extrapolated on read
  - active player = pinned > playing > most recently active
  - `playerctld` is ignored by default, because it re-exports whichever player was used last and would show up as a duplicate (found on the real session bus)
  - if cider's mpris is off but its rpc answers, cider still shows up as a pseudo-player driven entirely over rpc
  - rating / add-to-library always go to cider's rpc, even when cider is reached through mpris
- **alternatives:** cider-only (loses every other player); mpris-only (loses likes and library)
- **cost:** `reqwest` with rustls pulls in `aws-lc-rs`/`aws-lc-sys` (c code, cmake build), just to download album art over https

### 3.4 sysstats: own thread, rates from real time

- **what:** `sysinfo` for cpu/mem/load/temps/net/processes, `/proc/diskstats` for disk io, amdgpu sysfs for the gpu. sampling runs on a plain std thread at 1hz and publishes through tokio `watch`
- **why:** sysinfo is blocking, so it stays off the async runtime. the thread stops by itself once nobody is listening
- **details:**
  - byte counters become rates using the measured time between samples, and a counter that goes backwards (reset / wrap) skips one sample instead of producing a spike
  - history is a fixed ring of plain `f32`s per series (cpu, mem, gpu, net, disk) for sparklines, so publishing it every second is cheap
  - disk: only whole disks (`/sys/block`), skipping loop/zram/dm/md, so nothing is counted twice
  - nix wraps binaries, so processes show up as `.foo-wrapped`, cut to 15 chars (`.tailscaled-wra`). they're unwrapped back to `foo`
- **not built:** nvidia (nvml). the dev machine is amd
- **changed from plan:** `gpu: Option<Gpu>` became `gpus: Vec<Gpu>`

### 3.5 audio: pipewire cli tools, not libpipewire

- **what:** one long-running `pw-dump --monitor` for state, `wpctl` for changes
- **why:** no native deps, no flake changes, and both tools ship with pipewire on nixos. `pipewire-rs` stays as the upgrade path behind the same api
- **details:**
  - `pw-dump --monitor` re-prints the whole object on every change and prints `{"id": N, "info": null}` on removal. learned by capturing real output, not from docs
  - volume = cube root of the average linear `channelVolumes`. checked against `wpctl get-volume` on the real machine (0.013026 → 0.24)
  - slider drags are coalesced into at most one `wpctl` call per 50ms per node, and the last value always gets sent
  - `wpctl` calls run one at a time, so two volume changes can't land out of order
  - optimistic updates: the ui sees the new value right away. if pipewire doesn't confirm it within a second, it reverts
  - the reader restarts `pw-dump` with backoff if it dies and resets the graph, since ids aren't stable across restarts
- **cost:** parsing another tool's json output is a contract nobody promised to keep. stream → sink routing isn't tracked yet

### 3.6 protocol fixes (phase 0)

bugs found by reading `lib/src/protocol.rs` and `firmware/src/usb.rs`. every lib fix has a test that fails on the old code:

- `MsgKind::from_u8` didn't know `TouchInput`, so `max_metadata_len()` undercounted the biggest message
- parsing used `bytemuck::from_bytes` on unaligned buffers, which panics
- `Header::new` did `last_seq + 1`, which overflows in debug
- no validation of kind or body length (now capped at `MAX_BODY_LEN`, the firmware decoder buffer size)
- the host opened usb endpoints `0`/`1` instead of `0x01`/`0x81`
- `software/src/application.rs` didn't compile and was deleted

firmware bugs found but **not fixed yet** (phase 1, needs hardware to verify): the inverted check in `tud_vendor_rx_cb` that drops all incoming data, no bounds check on the decoder buffer, rx and decode sharing one buffer, a touch loop with no delay, and `was_down` never being set.

### 3.7 the flake hash

- the flake overrode esp-idf's `rev` to `v6.1` but kept esp-dev's default `sha256` (for v5.5.2). nix keys fixed-output derivations by hash, so it kept reusing the cached v5.5.2 source. **the firmware has probably been building against esp-idf 5.5.2 the whole time.** it only broke once that store path got garbage-collected
- the fix pins the hash that the fetch reported (`got:`). that's trust-on-first-use: the hash wasn't checked against anything independent

### 3.8 repo + history

- `git init` on a directory that also had a jj repo. `.jj` pointed its git backend at a `./.git` that didn't exist (it had been left behind when the folder was moved). jj in this folder will be confused now. `PROGRESS.md` says how to re-init it
- `firmware/.git` was an empty nested repo (one empty jj commit, no files). it was moved out to the session scratchpad so git could track `firmware/`. note: the scratchpad is temporary, so that "backup" won't last
- the existing code was backfilled into 9 commits grouped by area, **backdated to the files' modification times** (sep 9–25) and authored as the human. the human was asked and picked this option
- `.gitignore` gained `.direnv/` and `build.log`, in a commit of claude's own
- claude's own commits are dated normally and carry a `Co-Authored-By: Claude` trailer. the backfilled ones don't
- nothing was pushed

---

### 3.9 esp-idf 5.5.2, not 6.1

- **what:** the flake pins esp-idf **v5.5.2**. the human's flake asked for v6.1
- **why:** once the hash was fixed (3.7), real v6.1 failed in two places. first, its python requirements check wanted three packages esp-dev doesn't ship (`esp-idf-sbom`, `idf_drivers_gdb`, `rich-click`); patching those out worked. second, `idf-component-manager` 2.2.2 (esp-dev's) doesn't speak v6.1's component-manager interface v5. newer releases need `esp-pylib`, which isn't in nixpkgs, and esp-dev's python env can't be overridden from outside. esp-dev upstream hadn't been updated since january
- **cost:** this reverses a version choice the human made. it's also what the firmware had effectively been building against all along (3.7). getting to 6.1 means packaging esp-dev's python set yourself or waiting for upstream

### 3.10 two toolchains, two dev shells

- **what:** the host uses rust nightly-2026-11-26 (root `rust-toolchain.toml`, `nix develop`). the firmware uses nightly-2026-09-16 (`firmware/rust-toolchain.toml`, `nix develop .#firmware`)
- **why:** zed's gpui at the pinned revision uses apis stabilised in rust 1.100 (`str::trim_prefix`), which the september nightly doesn't have. the november nightly's std doesn't compile for `riscv32imafc-esp-espidf` (`libc::stat` has no `st_mtime`). no single toolchain builds both
- **how:** rust-overlay became a top-level flake input (its pin was from september), and the firmware shell builds its toolchain from the firmware's own toolchain file

### 3.11 two nixpkgs pins

- **what:** `nixpkgs` (host) follows current unstable. `nixpkgs-esp` stays on the exact september tarball the firmware toolchain was built with
- **why:** a host binary built against the old pin's glibc 2.42 can't load the system's mesa vulkan drivers (`GLIBC_2.44 not found`), so wgpu finds no gpu. the esp side has a fragile python environment, so it stays where it's known to work
- **cost:** two nixpkgs to download. the host package also has to keep up with the system's glibc

### 3.12 gpui headless frame loop

- **what:** `HeadlessAppContext::with_platform(CosmicTextSystem, assets, WgpuHeadlessRenderer)` opens a 1280x720 window at scale 1. each frame:
  1. touch → gestures → deck
  2. poll the data layers
  3. `cx.notify()` if anything changed
  4. `advance_clock(real elapsed)` + `run_until_parked()`
  5. only if dirty: `window.draw(cx).clear(cx)` + `render_to_image()`
  6. if the pixels changed: rotate + jpeg on a separate thread, then into a latest-only slot for the usb thread
- **numbers (release, radv on a ryzen ai 840m):** ~2.8ms per render, ~6.5ms per encode. idle, it redraws about twice a second (clock + stats)
- **details:**
  - `window.draw()` returns a token that **must** be `.clear(cx)`'d, or the element arena grows every frame
  - the last frame is re-sent every second from the usb thread while connected, so a rebooted device recovers on its own (it used to be every 3s from the main loop, see 3.24)
- **cost:** it depends on gpui test-support apis, which are explicitly for tests and benchmarks. any zed bump can break this

### 3.13 gestures routed by grid geometry

- **what:** a recogniser turns raw touch into tap / long-press (500ms) / drag-start / drag / drag-end / swipe. the deck hit-tests tiles with its own grid math and hands tiles local coordinates
- **why:** gpui has no long-press or swipe, and its mouse events would need focus/hover plumbing that a touchscreen doesn't have. one recogniser also gives every tile the same feel
- **rules:** a swipe changes page unless the drag started on a tile that takes drags (volume, mixer, media, plugins)

### 3.14 plugins: wasm components, one thread each

- **what:** wasmtime 51 component model + wasi p2. `slate.wit`: plugins export `init`, `render(size) -> list<node>`, `on-event`, `tick`, and import `log`, `now-ms`, `http-get`
- **why:**
  - each plugin instance gets its own thread and store, and every call gets a fuel budget, so slow http or an infinite loop only affects that tile
  - nodes are a flat list with parent indices because wit has no recursive types
  - colours are theme names, so plugins follow the theme
  - `http-get` is refused unless the tile config says `allow = ["http"]`
- **not built:** a raw pixel canvas node, per-plugin storage, more capabilities
- **cost:** wasmtime is a big dependency (compile time, binary size)

### 3.15 flashing via esptool

- **what:** `firmware/flash.sh` builds the app image with `esptool elf2image` and the partition table with esp-idf's `gen_esp32part.py`, then writes bootloader/table/app at 0x2000/0x8000/0x10000
- **why:** espflash 4.6 panics on this elf ("appdesc segment not found") even with the app descriptor present. esp-idf's own `partition-table.bin` comes from sdkconfig, which can't point at `partitions.csv` because esp-idf-sys builds from a generated project dir
- **found along the way:** `partitions.csv` was header-only, `espflash.toml` wasn't valid toml (`[idf format_args]`), and the binary never declared `esp_app_desc!{}`. none of this has been tried on a device

### 3.16 packaging

- **what:** `packages.default` via nixpkgs' `buildRustPackage` (wrapped with vulkan/wayland libs and the pipewire tools on its path), a home-manager module (`services.slate`: user service + generated config) and a nixos module (`hardware.slate.enable`: a uaccess udev rule)
- **details:**
  - config hot reload compares the symlink target as well as mtime, because home-manager swaps a symlink between nix store files that all have the same mtime
  - zed's `async-task` patch (a waker fix) was dropped: it points at a commit nix's `fetchGit` can't reach from the default branch. tests and preview runs are fine without it, but it's a known difference from how zed builds gpui
  - the package isn't built by nci: nci/dream2nix fetches git deps from the default branch only, and zed pins **wgpu** to a commit that isn't on wgpu's `trunk` (and that one can't be dropped). `buildRustPackage` with `allowBuiltinFetchGit` fetches with `allRefs`. nci still provides the dev shell; its export for the `software` crate is switched off
  - tests don't run in the nix build (`doCheck = false`): they need a dbus daemon, a gpu and a cargo that can build wasm plugins

### 3.17 banding: dither for 565, rgb888 for real

- **found by simulation:** `--device-preview` runs the device pipeline on the host (rotate → jpeg → decode → 565 → back) so the result can be looked at, not guessed. it showed the rgb565 panel, not jpeg, was the main cause: 32 levels per channel turn dark gradients into contours
- **host:** a 4x4 ordered dither to 565, with values centred in each bucket so jpeg noise doesn't knock them into the next one. jpeg moved to q90 4:4:4
- **firmware:** rgb888 framebuffer + decoder output by default, at a 40 MHz pixel clock so 24 bpp fits 2 dsi lanes at 700 Mbit/s (≈38 Hz instead of ≈55 Hz). `--features rgb565` keeps the old mode
- **protocol:** `Config` now carries pixel format + size; the device sends it every 2s and the host's `panel = "auto"` turns the dither on or off from it. the human flashed the 888 firmware and the host log confirmed `pixel format 2`

### 3.18 lyrics from cider's read-only proxy

- cider's documented `/lyrics/:id` route answers with a bearer-auth error, but its `amapi/run-v3` proxy returns the apple music catalog lyrics as line-timed ttml. it's a POST to cider's local server, but it only reads data
- parsed with a small hand-written ttml scanner (no xml dependency) and fetched once per track when cider says the song has lyrics
- the human's token was only ever stored in a file in the session scratchpad, never in the repo or the docs. tests use made-up lyric lines

### 3.19 transitions + dynamic frame rate

- page swipes follow the finger; fullscreen views open as a reveal from their tile and close back into it; lyric lines glide and grow; all cubic ease-out, 200–420ms
- the loop runs at 60 fps only while something moves and otherwise sleeps on the touch channel. frames during motion go out at q75 without dither, and a settled frame always follows
- not done (see `PLAN.md`): vsync-paced flips on the device, latency instrumentation, a 60 Hz panel in 888 mode, partial updates

### 3.20 only redraw what's visible

- each view declares the sources it shows (media, stats, mixer, minutes, seconds); only changes to those cause a redraw. media changes are compared by a signature, because cider's poll produces a "new" state every second even when nothing visible changed
- stats sampling slows to 5s when nothing shows stats; cider polling slows to 3s while paused

### 3.21 discord through the official client's local rpc

- the only way to show who's in your voice channel and who's speaking, and to toggle mute/deafen, without a bot or a user token is the desktop client's local ipc socket (`$XDG_RUNTIME_DIR/discord-ipc-N`, also checked under the flatpak and snap paths)
- voice scopes (`rpc.voice.read`, `rpc.voice.write`) are only granted to an app's own developers, so the user creates their own app and puts its id + secret in the config. the first connect makes discord show an approval popup; the oauth token is stored `0600` in `$XDG_STATE_HOME/slate/` and refreshed
- vesktop/equibop/arrpc don't implement voice rpc, so the widget only supports the official client (the human uses that one)
- views: hero (channel, up to 4 people, mute + deafen), glance (channel · count + faces), grid tile, a dock pill that toggles mute, and a fullscreen view with speaking rings and per-person mute/deafen badges. avatars come from discord's cdn and are cut into circles once per user + avatar hash
- the editor treats `discord.client_secret` like the cider token: masked in every api response, restored on save
- second round: per-person volume + local mute (`SET_USER_VOICE_SETTINGS`), leave/join (`SELECT_VOICE_CHANNEL`), quick-join channels from config (`GET_CHANNEL`, refreshed every minute for the people count), ping (`VOICE_CONNECTION_STATUS`), and opt-in message toasts (`NOTIFICATION_CREATE`, needs the extra `rpc.notifications.read` scope, so the stored token is re-authorized when the granted scopes don't cover what's configured)
- events that arrive while a request waits for its reply are queued and handled afterwards, never inside the request (see 6.20)
- sockets whose server answers "unknown command" (arrpc) are skipped instead of treated as errors

### 3.22 mirror over http

- **what:** `--mirror` (or `[mirror] listen`) serves the deck's frames as an mjpeg stream on `127.0.0.1:7373`, for showing the screen in a presentation. one thread per client, latest-frame-only, and frames are only encoded while someone is watching
- **found later:** browsers only display a multipart part once the *next* part starts, so the page always showed the frame before the current one. after a fullscreen view closed, that was the last animation step: a dark card where the tile goes. the human reported it as "widgets show up black after being clicked". the fix re-sends the newest frame once nothing new has come for 100ms. a test checks that the last frame goes out twice
- **checked how:** a tiny fake mjpeg server and headless chromium driven over the devtools protocol, sampling the displayed colour over time. both framings showed the second-to-last frame; sending it twice showed the last one. a variant that sent the next part's headers early made chromium show nothing at all
- the open/close card also fades at both ends now, so the device never shows it as a dark box either
- the page shows the stream centred inside a drawing of the screen's front, with the real panel's border proportions
- touches on the device show up on the page as a dot. they're sent as server-sent events on `/touches` (normalised x/y, or `up`), so they appear even when nothing on screen changes, and nothing is drawn into the frames the device gets. only the first finger is shown, the same one the deck reacts to

### 3.23 web config editor

- **what:** `/config` on the mirror's server: pages/look/integrations/raw tabs, writing `config.toml` through `toml_edit` so comments and formatting survive. the app hot-reloads the result
- **guards:** host header must be localhost, origin must match, writes must be `application/json` (so browsers preflight them). secrets (`cider.token`, `discord.client_secret`) are masked in every response and restored on save
- **cost:** see 6.19. a local http server that can write a file which can contain shell commands

### 3.24 frames reaching the device

- **symptom:** the human sees the device fall back to its splash ("waiting for host") now and then, "maybe tied to system load". the host log at the time only said "0 frames drawn", which is normal when nothing changes
- **what's known:** the kernel log showed no usb disconnects except physical replugs, so the link stayed up and the device stopped getting (or showing) frames for 5s. one disconnect/reconnect 3s apart could have been a device reboot or a quick replug. there's no way to tell which
- **what was weak:** the keep-alive frame came from the main render loop every 3s, against a 5s splash timeout. any stall in the render loop longer than ~2s (gpu busy, memory pressure, a slow frame) was enough. the firmware's three helper threads (usb receive, config sender, touch) ran on the 3 KB pthread default stack and log through the esp logger. a stack overflow there reboots the board
- **changed:**
  - the usb thread re-sends the last frame every second by itself, and once right after (re)connecting, so render stalls no longer starve the device
  - the firmware threads get 12 KB stacks
  - the firmware reports `esp_reset_reason()` in its `Config` message, and the host logs it on connect ("last reset: panic / brownout / …"). a device reboot is now visible without a serial cable
  - the host logs sends slower than 500ms, main-loop passes slower than 1s, and how many frames reached the device every 10s
- **not verified:** the problem was never reproduced in the session, so none of these is a confirmed fix. the firmware changes are compile-checked and **not flashed yet**. if it happens again, the new log lines say whether the host stalled, the usb write stalled, or the device rebooted

### 3.25 lyrics on screen

- the hero no longer shows the current lyric line (the human asked). lyrics stay in the fullscreen media view
- "choppy" lyrics, two causes found by reading the code:
  - the scroll offset used a guessed wrap height for each line (character count ÷ an average glyph width). when the guess was wrong, every line change jumped by a whole line before animating. heights are now measured with gpui's own text shaper at the panel's width
  - in idle the loop only woke every 100ms, so line changes landed up to 100ms late and unevenly. the deck now tells the loop when the next line starts
- not watched while playing: that would have meant pressing play on the human's real player. the change is checked by rendering the paused view

### 3.26 the case

- **what:** `case/`, parametric openscad: a back shell that screws onto the screen's own standoffs, a 60° desk stand, a fit-test plate, and a push-in cover for the P4-Pico's debug usb-c
- **v2 (asked for):** the main usb-c sits in a pocket in the back, like a stream deck. the breakout is mounted upside down above the pocket's end so the plug lies flat and flush with the back, and the cable leaves through a slot in the stand. the shell went from 20 to 14 mm deep (19.6 mm overall with the screen)
- **sources:** the screen's dimension pdf (standoff positions, the back board's 2.2 mm step, the dsi connector at the left edge of the back board) and the P4-Pico's size image (outline, hole spacing, connector layout). the agent's subagent couldn't read either (they're images); the main session read them itself
- **v3 (asked for):** the debug port hole was missing from v2 (see 6.25), the pocket got roomier (15 × 8.6 mm, 34 mm long, bevelled edges), the back edge became a 7 mm round that starts as a 45° bevel so it still prints without supports, and the stand's corners and cut-outs were rounded
- **thin spots:** a ray-casting thickness check on the exported meshes found two real defects. the corner screw counterbores cut into the rounded back edge and left knife-thin slivers at all four corners, which every earlier version had, and the stand's rounded corners trimmed its foot recesses and lip ends to nothing. fixes: a 4.5 mm back round (was 7), smaller stand corners, moved feet. the human also asked for the 4 inner screw holes to go, so the shell now screws to the corner standoffs only. along the way the model first blamed the corner holes for breaking through the side wall. a second look at its own numbers showed they have 4+ mm of material, and that claim was withdrawn before anything was built on it
- **from the first real fitting:** M2 screws don't go through the P4-Pico's holes, so its holes are now sized for M1.6. the debug port hole and its cover were removed (asked for). the DSI ribbon hits the screen: the P4-Pico's DISPLAY connector takes the cable straight up, and the 12 cm cable has to fold in the few mm between the board and the screen. waveshare's board photo shows the underside isn't flat (ESP32-P4, sd slot, a 2-pin speaker plug), so the board can't simply be dropped onto the floor. the human chose to desolder the unused speaker plug; the board's posts went from 2.5 to 1.4 mm with a 0.75 mm pocket under the sd slot, 1.1 mm more room for the ribbon with nothing visible outside. the sd slot's position and height are read off a product photo, not measured; whether 1.1 mm is enough for the ribbon is unknown until it's tried. a short cable was suggested as the bigger fix
- **assumed:** P4-Pico component heights (tallest ≈ 3.4 mm), usb-c plug moulding ≤ 13 × 7 mm, which way the human meant "the flex cable pointing up from the pico" (read as: towards the screen, P4-Pico unchanged). nothing has been printed or test-fitted

### 3.27 a backup demo video

- **what:** `demo/record.sh` runs the real app against stand-ins and records what it renders, so the talk has a video if the live demo fails. `slate --script tour.txt --record DIR` taps and swipes at set times and saves every rendered frame with its timestamp; ffmpeg turns those into a 1080p mp4 that plays in real time
- **stand-ins:** a fake cider (one track, *F\*\*k My Computer* by Ninajirachi, with its real length and cover art from apple's public search api), a fake discord voice channel and three notifications from made-up usernames, and a pipewire capture with app streams added. the human's own name and profile picture are real. cpu/gpu/memory are live from the machine
- **no lyrics:** showing them would have meant the model typing out the song's lyrics into a fake server. `REAL_CIDER=1 demo/record.sh` uses the human's real cider instead, where the app fetches them itself
- **cost:** two new command-line flags and a `[discord] cdn` setting exist mainly for the demo. the video shows the app working against fakes, which is the same limit as the tests (6.20)

### 3.28 the p4's jpeg decoder is limited-range

- **symptom:** the human: "device screen is a bit too dark, preview shows a little more visible. blacks are slightly off"
- **cause:** the firmware asks for `JPEG_YUV_RGB_CONV_STD_BT601`, and in esp-idf 5.5.2 that maps to the 2d-dma colour converter's table `{298, 0, 409, -56906}, …`: video-range bt.601 (y 16–235 → 0–255, ×1.164). slate's jpegs are full range like every jpeg a browser shows. so on the device, everything darker than about 16/255 came out black, and dark greys came out darker; on the mirror they looked right. this ui is mostly dark greys
- **fix (host only, no reflash needed for frames):** frames for the device are converted to video-range ycbcr with the same coefficients as the p4's own rgb→yuv table and handed to the encoder as ycbcr, so the decoder's stretch lands them back on the original values. the mirror keeps full-range jpegs. the splash in `firmware/assets/` was regenerated the same way and only changes on the next flash
- **checked:** a test decodes the jpeg with the hardware table's exact maths: with the old encoding a grey of 10 comes out 0; with the new one greys 0–255 come back within ±3. not yet looked at on the real panel
- **`--device-preview` was wrong too:** it simulated the device by decoding with a normal (full-range) jpeg decoder, so it showed what a browser sees, not what the p4 shows. the banding work in 3.17 was judged with that simulation. it now applies the same range expansion

## 4. what's verified and what isn't

| thing | how it was checked | status |
|---|---|---|
| protocol encode/parse | 7 round-trip tests, including odd buffer offsets | ✅ |
| host software builds | `cargo build -p software` | ✅ |
| mpris tracking + control | integration test: private `dbus-daemon` + fake `mpris-server` player, then discover / play / seek / pause / disappear | ✅ |
| cider rpc parsing | fixture json shaped from cider's docs | ⚠️ fixture is hand-written, see 6.3 |
| cider against a real cider | read-only rpc + lyrics against the human's running cider (never play/skip) | ✅ read-only |
| cider artwork `{w}x{h}` template | from memory, not docs | ❌ unverified |
| sysstats numbers | live run vs `free`, `nproc`, `/proc/loadavg`, amdgpu sysfs | ✅ |
| audio parsing | real `pw-dump` capture from the dev machine | ✅ |
| audio live | read-only `watch` run, output matched `wpctl status` exactly | ✅ |
| audio writes (`wpctl`) | fake `wpctl` script that logs its args | ✅ logic only, never changed real volume |
| lib stream parser | byte-at-a-time + garbage-resync tests | ✅ |
| firmware builds | `cargo build` in the firmware shell on esp-idf 5.5.2 | ✅ |
| firmware image | esptool `elf2image` + `image_info` (checksum + hash valid), partition table decoded back | ✅ |
| firmware on hardware | flashed to the real board several times; boots, enumerates, decodes and shows frames, touch works | ✅ |
| usb link against the device | in daily use by the human | ✅ |
| gpui headless rendering | real frames rendered on sylveon's gpu and inspected as pngs (home, mixer, media, plugin pages) | ✅ |
| media tile | fake mpris player with artwork on a private bus, rendered and inspected | ✅ |
| gestures | recogniser unit tests + `--tap` routing a real tap to a page switch | ✅ |
| rotation + jpeg | inverse/forward tests, baseline sof0, 4:2:0, size under `MAX_BODY_LEN` | ✅ |
| jpeg decodes on the p4's hw decoder | yes, on the real board | ✅ |
| touch → logical coordinates | math tested; the human uses touch on the real panel | ✅ |
| config | validation, typo rejection, hot reload incl. symlink swaps | ✅ |
| wasm plugins | test builds the counter plugin, drives render / tap / long-press / missing file; http refusal tested; weather fetched live once (oslo) | ✅ |
| nixos module | evaluated through `nixosSystem`, rule text checked | ✅ |
| home-manager module | evaluated through `homeManagerConfiguration` (with a stand-in package) | ✅ |
| discord rpc client | rust test against a fake ipc server + fake oauth endpoint: handshake, authorize, token save + reuse, channel, speaking, mute, reconnect | ✅ logic only |
| discord ui | rendered against a python fake ipc server; tapping mute went through the socket and came back as "muted" | ✅ |
| discord against the real client | the human set up their own app and uses it ("ok works now" after the arrpc fix) | ✅ by the human |
| mirror shows the newest frame | headless chromium against a fake stream (3.22) + a byte-level test on the real server | ✅ |
| splash/disconnect fix | never reproduced; diagnostics added (3.24) | ❌ unconfirmed |
| firmware stack + reset-reason changes | compile-checked | ❌ not flashed |
| lyric scrolling smoothness | rendered paused; never watched while playing | ⚠️ |
| dark tones on the device (3.28) | test against the p4 decoder's coefficient table; not yet looked at on the panel | ⚠️ |
| case fit | the human test-fitted it: M2 screws didn't go through the P4-Pico's holes and the display ribbon hit the screen. both were changed (M1.6, board 1.1 mm lower) and not re-checked | ⚠️ |
| case sd-slot pocket | position and height read off a product photo, not measured | ❌ |
| nix package (`nix build`) | failed on `zstd-sys` and got a fix, but the rebuild was stopped and the fix is uncommitted | ❌ |

tests: 108 test functions across `lib/`, `widgets/` and `software/`.

---

## 5. usage stats

### whole session (snapshot 30 nov, 15:03 local)

from the same transcripts as below, summed per api response (deduplicated by message id). wall time 29 nov 10:13 to 30 nov 15:03 local, with long idle stretches: the afternoon and evening of day one, and the night.

| | main session (opus 5.5) | 4 subagents (haiku 5.5) |
|---|---|---|
| api calls | 711 | 13 |
| tool calls | 819 | 19 |
| web searches | 13 | 0 |
| fresh input tokens | 1,524 | 30 |
| cache-write input tokens | 2,683,698 | 200,830 |
| cache-read input tokens | 287,479,709 | 248,123 |
| output tokens | 1,093,397 | 21,760 |

- **total input:** ~291 million tokens, 99% cache reads. **total output:** ~1.1 million tokens
- the biggest single call sent ~965k tokens. the context was summarised twice (around 13:12 and 23:13 on day one); without that the session couldn't have continued
- **code (from the last human commit `43f7d70` to the end of the case work on day two):** rust +13,748 / −234 lines, json fixtures +9,872, openscad +341, html +289. the generated STLs add a lot more text
- **who wrote what's there now:** `git blame` over every `.rs` file gives 623 lines from before the session (of the human's 858) and 13,749 from session commits. caveat: session commits are under the human's git identity with a `Co-Authored-By: Claude` trailer, so blame can't tell lines the human typed during the session from the model's. as far as this session could see, the human didn't edit code during it
- **commits:** 48 session commits, on top of the 9 backfilled ones
- **dependencies:** 473 → 667 crates in `Cargo.lock` (+194)
- **tests:** 108 test functions
- dollar cost: still not computed, for the same reason as below

### first half (snapshot 12:29)

taken from claude code's own session transcripts (`~/.claude/projects/.../<session>.jsonl` plus the two subagent transcripts), summed per api response. snapshot at 12:29 local (17:29 utc). the work after that (this doc update) isn't counted.

### tokens + time

| | main session (opus 5.5) | subagent 1: read zed prs (haiku 5.5) | subagent 2: read cider docs (haiku 5.5) |
|---|---|---|---|
| api calls | 358 | 2 | 5 |
| tool calls | 406 | 4 | 5 |
| web searches | 11 | 0 | 0 |
| fresh input tokens | 766 | 4 | 12 |
| cache-write input tokens | 762,301 | 34,568 | 19,081 |
| cache-read input tokens | 158,132,209 | 3,781 | 57,216 |
| output tokens | 512,310 | 3,276 | 6,516 |
| wall time | 2h 16m (10:13–12:29 local, including time waiting on the human) | 18s | 28s |

- **total input:** ~159 million tokens, 99.5% of it cache reads. every tool call re-sends the whole conversation, so input grows roughly with the square of session length. the cache is what makes that affordable, not what makes it small
- **total output:** ~522k tokens
- the first snapshot (10:49, 35 minutes in) was 15.4M input / 160k output. the remaining ~1h40m cost about 10x the input
- dollar cost: not computed. it depends on the plan/pricing, and making up a number would be worse than leaving it out

### code

diff from the last human commit (`43f7d70`) to the end of the session:

| | lines added | lines removed |
|---|---|---|
| rust | 9,262 | 229 |
| json fixtures | 9,872 | 0 |
| markdown | 944 | 0 |
| toml / wit / nix / sh / c | 412 | 17 |
| Cargo.lock | 3,869 | 1,592 |

- **rust in the repo now:** ~9,900 lines, almost all of it written this session
- **tests:** 81 test functions
- **dependency graph:** 473 → 660 crates in `Cargo.lock` (+187): zbus, reqwest/rustls/aws-lc, image, sysinfo, **gpui from zed's git** (with wgpu from git), wasmtime + wasi, jpeg-encoder, chrono, toml, ureq
- **commits:** 9 backfilled (human code) + 25 written in the session
- **hardware:** flashed to the real board 3 times by claude (once more by the human); host ↔ device verified over usb

### resource usage of the result (host app, idle on the home page, device attached)

| | before optimisation | after |
|---|---|---|
| cpu | 4.8% of one core | 2.0% |
| rss | 133 MB | 127 MB |
| threads | 18 | 18 |
| main-thread wakeups | 36/s | 11/s |
| render / encode per frame | ~2.5ms / ~7-10ms | same; done less often |

caveat: the "before" run may have used the rgb565 dither path and the "after" run ran against the rgb888 firmware (no dither), so part of the gain is the firmware, not the host changes. one "after" run showed a 10-second burst of ~31 redraws/s right after startup that never came back and wasn't explained.

---

## 6. case study: what this session shows about llm-written code in open source

the presentation angle is how llms are hurting open source. these are the things that actually happened in this repo that bear on that. some are claude's own mistakes, written down plainly. a few points at the end go the other way, because leaving them out would make the case study less honest, not stronger.

### 6.1 the model's knowledge was out of date for the libraries it used

- `zbus` was at 6.5 and `sysinfo` at 0.40, both newer than what claude knew well. the first drafts were written against older apis (`Value` instead of `Variant`, builder methods returning `Result`, `cpu_usage()` instead of `usage()`) and failed to compile
- the fix was reading the crates' source in `~/.cargo/registry`, i.e. maintainers' unpaid work, used as reference material with nothing going back to them
- it happened again in the second half: gpui (pinned to a zed git commit), wasmtime 51 and wit-bindgen 0.63 all had apis that differed from what claude expected (renamed types, generated names colliding with imports, a trait needing an empty impl). each was fixed by reading the generated code or the library's source, not docs
- **point for the talk:** code that compiles isn't the risk. code that compiles against a *remembered* version of an api, uses it slightly wrong, and nobody notices is

### 6.2 made-up details that looked real

- claude tried `pw-play --media-name "slate silence"`. **that flag doesn't exist.** it was hallucinated, and the tool rejected it. here the failure was loud. in a script or a ci config it could have been silent
- the cider artwork url template (`{w}x{h}`) is from memory, and is marked unverified in both the code's tests and the plan
- an early `art.rs` draft had a nonsensical condition (`i + 2 < b.len() + 0`) that read fine at a glance. it was caught on re-read, not by a test
- the first version of the nix-wrapper name cleanup didn't handle names cut at 15 chars. the test caught it

### 6.3 fabricated test data with real names

- the cider fixture (`widgets/media/tests/fixtures/now-playing.json`) uses a real song and artist with **invented catalog ids and an invented isrc**. the mpris tests use a real song title too
- it looks exactly like real api output. anyone reading it later has no way to tell which fields were observed and which were made up. that's how hand-written fixtures quietly turn into "documentation" of an api's shape
- the pipewire fixtures, by contrast, are real captures, with two batches hand-edited from real objects (marked as such in `PROGRESS.md`)

### 6.4 provenance got blurry, partly by request

- the human asked for history to be "backfilled". claude offered backdated commits authored as the human, and the human picked that
- result: the repo now claims september commits that were actually created in november, by an ai session, from file timestamps
- claude's own commits carry a `Co-Authored-By` trailer, but that's a convention, not something that's enforced, and nothing marks which *lines* were generated
- **point for the talk:** git history is a big part of how open source establishes trust and authorship. an llm will rewrite it as convincingly as you ask

### 6.5 "trust me" fixes

- the flake fix (3.7) took the hash nix reported and pinned it. that's the standard move and the one an llm will always make, but it means trusting whatever the network served at that moment
- the same flake already had a silent version mismatch (5.5.2 vs 6.1) that nobody caught for months. both the original bug and the fix live in the same blind spot: a hash that's "just copied from the error"

### 6.6 dependency weight is free to add and expensive to own

- one `cargo add reqwest` pulled in ~80 crates, including `aws-lc-sys` (c code built with cmake), to download album art
- +93 crates total in one session. none of them were evaluated, the defaults were simply accepted
- an llm optimises for "it works now". the supply-chain cost lands on whoever maintains the project later

### 6.7 the model leaned on docs and gave nothing back

- cider's rpc docs contradict themselves on queue indexing (1-based in the text, 0-based in the example). this was noted in the plan, but no issue was filed with cider
- the zed pr pages and cider's docs were read by automated subagents, so they got traffic from bots, not people. that's tiny here, but it's the same pattern that, at scale, shifts docs traffic from humans to machines
- while reading cider's docs, a subagent hit a page (the site's `llms.txt` index) that **contained instructions aimed at ai agents** (about making documents and using a plugin). the subagent ignored them and reported it. docs written *for* llms are also a new place to inject instructions

### 6.8 code arrived faster than anyone could review it

- by the end: see section 5 for line counts. most of it was written in under two hours, while the human was busy with other things
- 108 tests, but every one of them was written by the same model that wrote the code. they check that the code does what claude meant, not what a maintainer would want
- nobody has reviewed any of it yet. if this were a pr to someone else's project, a volunteer maintainer would be the one paying for that review
- there's no `LICENSE` file in the repo. nothing in the workflow asked about licensing before generating thousands of lines

### 6.9 it touched the real machine

- to capture realistic pipewire output, claude played 2 seconds of silence at volume 0 through the user's actual audio graph. harmless, but it was a side effect on a real system to make a test fixture, and the user didn't ask for it specifically
- it read the user's live dbus session and audio state
- it rendered frames on the user's gpu and, to check the weather plugin, made a real http request to open-meteo (with oslo's coordinates, not the user's)

### 6.10 it changed decisions that weren't its to make, to get things to build

- the human's flake asked for esp-idf **6.1**. claude switched it to **5.5.2** because 6.1 couldn't be built with the available nix packaging (3.9). it's documented, and it's arguably what was happening anyway, but it's still the model overriding a deliberate version choice
- it dropped zed's `async-task` patch, a correctness fix zed carries on purpose, because nix couldn't fetch it (3.16). the tests still pass, but "tests pass" is the model's own bar
- it bumped `nixpkgs`, `rust-overlay` and the rust toolchain, and split the dev shell in two. every one of those was needed to make something build, and every one is churn a maintainer now has to own and understand
- **point for the talk:** an agent told to "finish it" optimises for "it builds and the tests pass". the trade-offs it makes along the way (versions, patches, pins) are exactly the decisions maintainers normally argue about in review, and they arrive pre-made

### 6.11 bugs it caused, and bugs it only caught by luck

- the `media` crate shipped (and was committed as "done") with a missing zbus feature. its own tests passed because a **dev-dependency** switched the feature on. it only broke when another crate used it as a normal dependency. a test suite written by the same author shared the same blind spot
- gpui's `window.draw()` returns a token that has to be cleared, or memory grows every frame. claude's first loop ignored it; a compiler warning caught it, not understanding
- it put a meaningless test (`unused_hashmap_import_guard`) into the code to silence an import warning, then noticed and removed it. that kind of test pads the count and checks nothing

### 6.12 upstream gets the bill

- zed pins wgpu to a commit that isn't on wgpu's main branch, so anything that depends on gpui inherits a git dependency that standard nix tooling can't fetch without special flags. that's one ecosystem's choice making every downstream packager's life harder
- building the nix package clones the **entire zed repository**, hundreds of thousands of git objects, to compile one ui crate, because the pinned revision isn't on crates.io. every ci run and every user build repeats that against github
- the gpui api it relies on is `test-support`, which zed exposes for its own tests and benchmarks. depending on it is legal but fragile, and when it breaks, the natural place to complain is zed's issue tracker
- it found real problems in tools it used: espflash 4.6 panicking on a p4 elf, esp-dev lagging esp-idf 6.1, cider's docs contradicting themselves. it worked around all three and **reported none of them upstream**

### 6.13 a secret pasted into an ai chat

- to enable lyrics, the human pasted cider's api token straight into the conversation ("don't do anything stupid, readonly")
- claude kept it out of the repo and the docs, but it now exists in the model provider's conversation logs and in local session transcripts. "the model was careful" doesn't undo where the secret went
- **point for the talk:** ai assistants make it normal to paste credentials into a third party's text box, because that's the fastest way to get the feature working

### 6.14 more of the model's own mistakes, caught late or by luck

- a blanket text replacement (`ART.` → `l.art.`) also changed `HEART.` into `HEl.art.`. the compiler caught it
- `pkill -f "target/release/slate"` matched the model's own shell command line and killed it mid-command, so the commands after it in that same call never ran
- the new integer dither had a systematic +4 brightness bias. a test written earlier (by the same model) caught it, which is the good case
- the first resource measurement after "optimising" showed cpu going **up** (17.8%) from a transient burst nobody could explain. a less careful run would have reported whichever number looked best

### 6.15 shipping changes to hardware nobody is looking at

- the "smoothness" firmware raised the mipi lane rate to 1000 Mbit/s and the pixel clock to 60 MHz for 60 Hz in 24-bit colour. it was flashed to the real board; the serial log shows a clean boot, but whether the panel actually displays correctly at that timing is only known to the human looking at it
- the claimed fix for "lyrics freeze every ~10 seconds" (ignoring position reports that differ by <1.5s from the prediction) is a hypothesis. cider was paused during the session, and starting playback would have been acting on the human's player, so the cause was never observed. a confident commit message would hide that
- the lyrics rewrapping bug came from the model's own earlier design (animating font size). the first "fix" then introduced a new bug (two-line lyrics cut in half by flex shrinking) that only showed up because the model rendered and looked at the result

### 6.16 designing by screenshot

- the home layout was built and checked entirely through rendered pngs: claude looked at its own output, decided it looked right, and moved on. the human hasn't seen it yet
- taps in previews were restricted to things that don't touch the human's real music player (open views, switch pages). testing the play/skip buttons would have meant playing and skipping in the human's actual cider session. that's a real limit on how much an agent can verify safely on someone's own machine

### 6.17 a screen-sharing server, added in passing

- "make it so i can mirror the screen for presentations" became an http server inside the app, written in a few minutes with a hand-rolled request parser. it binds to localhost by default, which was a deliberate choice, but a one-line config change (`listen = "0.0.0.0:7373"`) puts the deck's screen (track names, cpu stats, whatever widgets show) on the network with no authentication
- the config editor then put a **write** api on that same server, where config can contain shell commands (6.19). it's the kind of feature growth where a quick convenience becomes an attack surface, one prompt at a time
- the hand-written http handling is ~150 lines with tests for the happy paths only: no limits on header size, no request timeouts on reads, one thread per connection

### 6.18 the model caught its own design bug by looking

- with nothing playing, the new home layout showed two clocks (the hero's fallback and the clock glance). this was only noticed because a mirror test frame happened to show it. no test asserted "no duplicate widgets", and none would have been written for it

### 6.19 the editor: a write api that runs on your desktop

- the config editor turned the mirror's local http server into one that can **write the config**, and config can contain `kind = "command"` entries that run shell commands when tapped. localhost-only isn't enough on its own: any website open in the same browser can POST to `127.0.0.1` (csrf), and dns rebinding can make a foreign page look same-origin
- the guards (host header must be localhost, origin must match, writes must be `application/json` so browsers preflight them) were added because the model thought about it while writing the api, not because anything asked for them. the human's request was "localhost only, web is fine". nobody reviewing a vibe-coded feature would necessarily know to check for this
- the editor's first version shipped a javascript syntax error (one missing parenthesis) that left the page blank. the rust tests all passed; only loading the page in a headless browser and reading the console showed it. the ui code has no tests at all

### 6.20 a discord integration nobody has run against discord

- the discord widget was written from memory of discord's rpc protocol, which is "private beta" and only half documented. every test is against a fake discord the model wrote itself, from the same memory. if the model misremembers a field name, the fake agrees with it and the tests pass anyway
- this is the fixture problem from 6.3 again, one level up: the test double and the code under test share one author and one set of assumptions. the only real test is the human pasting their app id into the config and seeing what breaks
- it did break on first contact, but not where the fakes could have caught it: equibop's built-in arrpc was listening on `discord-ipc-0`, answered the handshake like discord, then rejected the login with "unknown command". the human hit it within minutes. no fake had a second, half-compatible server on the same socket name
- the first version also handled discord events *inside* a pending request, so an event that arrived before a reply could start a nested request that ate the outer reply. the original tests never ordered messages that way; it only surfaced when the second round of tests did (join → "channel changed" event → reply). it was in the code that had already been described as tested
- one small slip while testing: `pkill -f` matched the model's own shell again (same mistake as earlier in the session), killing the command it was running. nothing was lost, but it's the same lesson not sticking. it happened a third time on day two, while cleaning up after the demo recording

### 6.21 "lyrics still don't work": tested only in the setup the model had

- every lyrics test ran with the cider token, which the human had pasted into the chat and the model kept in a scratch config. the human's real config never had a token, so cider answered every request with 403 and slate fell back to plain mpris, which has no lyrics. two rounds of "fixed" lyrics bugs were real bugs, but neither was why the human never saw lyrics
- the reason nobody noticed: the widget crates log through `tracing`, but the app never set up a subscriber, so every warning in the project (cider, discord, plugins) had gone nowhere since the first commit. a 403 is exactly the kind of thing a log line would have shown on day one
- the model's tests checked that the code worked under the model's own conditions. nothing checked the conditions the user actually runs in

### 6.23 debugging a problem nobody could see

- "it randomly disconnects, maybe tied to system load" came with no logs that showed anything. the model couldn't attach the device's serial port, couldn't take over the human's running app to reproduce it, and couldn't load the human's machine on purpose to see what breaks
- so it did what an llm does well and what review should be wary of. it read the code and listed what *could* cause it: a 2-second margin between keep-alive and splash, 3 KB thread stacks, a keep-alive tied to the render loop. then it fixed all of them at once. if the problem goes away, nobody will know which change did it. if it doesn't, the new log lines are the actual value
- the weak margin was the model's own design from earlier in the day. the design doc it wrote at the time even said the resend was every 2s while the code said 3s. same author, and nobody checked one against the other
- the "device preview" that was supposed to show what the device displays (3.17) used a normal jpeg decoder, while the p4's hardware decoder assumes video range. the simulation and the hardware disagreed about the very thing it was built to check, and nobody noticed until the human compared the panel with the mirror by eye (3.28). a simulator written by the same model inherits the same assumption
- **point for the talk:** "fixed" in a commit message from an agent often means "changed the things that looked suspicious". the commit here says "keepalive" and "report why the device last reset" rather than "fix disconnects", but nothing makes an agent word it that carefully

### 6.24 a test that checked the wrong thing, and a harness that almost lied

- the mirror's test confirmed that frames went out over http in the right format. it passed from day one while every browser showed the wrong frame, because what matters is what a browser *displays*, and no test looked at that
- to check the theory, the model built a fake stream and pointed headless chromium at it. the first three attempts reported "still the first frame" for every variant, which could have been read as "the theory is wrong". the harness was the problem: screenshots taken at the wrong moment, and a `file://` page loading the stream. the fourth version (the page served by the same fake server, chromium driven over the devtools protocol, sampled over time) showed the real behaviour. which of those changes fixed the harness wasn't isolated
- **point for the talk:** an agent that writes both the experiment and the reading of it can get a confident wrong answer at either step

### 6.25 a physical object designed from pictures

- the case was designed without anyone measuring a part. positions came from a dimension pdf and an image of the board, read by the model; component heights were assumed. the first version even had to *estimate* the P4-Pico's hole spacing from pixels
- the cost of a wrong guess isn't a failing test, it's an hour of printing and a bag of plastic. that cost lands on the human. the fit-test plate exists because of that, but it can't check heights, cable bends or how a real usb-c plug sits in the pocket
- v2 shipped **without the debug port hole**, and the model's own summary said it was there. a helper it factored out (`stadium(w, h)`) took its rounding radius from the second argument. the port passed its short side first, so the shape collapsed to nothing, and openscad silently subtracts nothing. the renders it checked happened not to show that wall straight on. the human spotted it from the preview
- the P4-Pico's screw size was the model's assumption (M2, the usual size for pico-format boards). it was never in any drawing it read. the human found out on the first fitting that M2 doesn't go through the holes. the sd-slot pocket added afterwards rests on the same kind of guess, read off a product photo
- one request was ambiguous ("the flex cable of the display pointing up from the pico"). the model picked a reading, said which one in the case readme, and kept going instead of asking. that's faster, and it's also how a wrong assumption ends up printed

### 6.26 the other side, for honesty

things in this session that open source arguably benefits from:

- it found real bugs in the human's code that had gone unnoticed: the inverted usb rx check (all incoming data dropped), the alignment panic, the wrong endpoint addresses, the esp-idf version mismatch, an empty partition table, an invalid `espflash.toml`, a missing app descriptor
- the whole thing renders and was checked visually: claude looked at its own output pngs rather than assuming the layout was right
- it wrote tests where there were none, including a hermetic dbus integration test, and verified numbers against the real system instead of trusting itself
- it flagged its own unverified claims (cider artwork, gpui timing) instead of stating them as fact
- every one of those still needs a human to check it, which is the whole point of 6.8

---

## 7. where to pick up

see `PROGRESS.md`. what's open now:

1. flash the new firmware (`firmware/flash.sh`) for the bigger thread stacks and the reset reason. restart `slate`, and the next time the splash shows up, check the log for `last reset:`, `usb: sending one frame took`, `main loop: one pass took` and the `sent to the device` count
2. watch lyrics while a song plays and say whether they're still choppy. if they are, the next suspect is the device's frame rate during motion, which the firmware logs on its serial port
3. test-fit the case again: M1.6 screws for the P4-Pico, its speaker plug removed, and whether the lowered board gives the display ribbon enough room. if not, a 3–5 cm ribbon instead of the 12 cm one
4. finish the nix package build (`flake.nix` has an uncommitted `zstd` fix that was never finished building)
