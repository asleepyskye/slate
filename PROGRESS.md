# progress

running log so work can be picked back up. newest at the bottom of each section. see `PLAN.md` for the why.

## how to resume

1. `git log --oneline`: every step is its own commit
2. check the **next up** list below
3. dev shells: `nix develop --impure` for the host (root workspace), `nix develop --impure .#firmware` for `firmware/`. they use different nightlies on purpose
4. preview without the device: `cargo run -p software -- --no-usb --png out.png --frames 60 [--page N] [--tap X,Y]`

## status

- [x] git repo initialised, existing work backfilled into commits by area (dated from file mtimes)
- [x] plan: system stats (5b) + audio mixer (5c) sections
- [x] flake: real esp-idf v6.1 hash
- [x] phase 0: protocol fixes + round-trip tests (`cargo test -p lib`, 7 pass)
- [x] phase 0: software builds (application.rs removed, usb endpoint addresses 0x01/0x81)
- [x] 5a media: data layer done (`widgets/media`): mpris + cider + merge + art + `watch` example. 16 unit tests + 1 private-bus integration test pass
- [ ] 5a media: **not verified against a live cider yet** (cider wasn't running). to check: open cider, `CIDER_TOKEN=... cargo run -p media --example watch`, then try p/n/l/a
- [x] 5b sysstats: done (`widgets/sysstats`): cpu/mem/load/temps/net/disk/amdgpu/top procs + history rings + `watch` example. 12 tests pass, numbers checked against `free`/`nproc`/`/proc/loadavg`/sysfs on sylveon
- [ ] 5b sysstats: nvidia via nvml (feature-gated), skipped since sylveon is amd
- [x] 5c audio: done (`widgets/audio`): `pw-dump --monitor` reader (auto-restarts), graph → mixer model, `wpctl` runner (serialised), 50ms volume coalescing, optimistic overrides that expire, `watch` example. 4 graph tests on a real capture + 2 runtime tests with fake binaries. live read-only run matches `wpctl status`
- [x] DESIGN.md: decisions, verification table, usage stats, case study (this project only, no outside examples, per request)
- [x] phase 1 firmware fixes: compile-checked on esp-idf 5.5.2, **not hardware-tested**
- [x] phase 2 host transport: usb link with reconnect + latest-frame slot, touch reader, `lib::stream::Parser`, rotate + baseline jpeg encode
- [x] phase 3 gpui spike: headless wgpu works on sylveon (radv), ~2.8ms render + ~6.5ms encode per frame in release
- [x] phase 4 deck: toml config with validation + hot reload, grid layout, pages, gestures (tap / long-press / drag / swipe), tiles: clock, command, page, media, stat, stats, mic, volume, mixer
- [x] phase 6 wasm plugins (wasmtime component model, counter + weather examples)
- [x] phase 7 packaging: home-manager + nixos modules evaluated; `nix build .#default` was mid-rebuild at the end of the session (last failure: aws-lc-sys wanted a system aws-lc, now in buildInputs)
- [x] **flashed to the real board** (esp32-p4 rev 1.3, 32 MB flash): boots, panel + splash up, tinyusb installed, gt911 touch initialises
- [ ] host ↔ device over usb: the p4's usb port wasn't connected to the host during the session, only the ch343 uart
- [ ] check touch orientation against rotation 270

## next up

phase 6 wasm plugins, then phase 7 packaging.

## log

- 2026-11-29: moved the empty jj-created `firmware/.git` (one empty commit, no files) out of the tree so the root repo can track `firmware/`. the root `.jj` points its git backend at `./.git`, which is now this fresh repo, so `jj` here will be confused: `rm -rf .jj && jj git init --colocate` if you want jj back
- 2026-11-29: `.gitignore` gained `.direnv/` and `build.log`
- 2026-11-29: dev shell wouldn't build: hash mismatch on esp-idf source. cause + fix in PLAN.md phase 0
- 2026-11-29: phase 0 done. `Header::parse` now validates kind + body length (`MAX_BODY_LEN` = 1280*720*3, same as the firmware decoder buffer). `Sendable::parse` returns `Option<Self>` (unaligned read). `Metadata::parse(kind, bytes)` added for the firmware receiver. lib consts renamed `VENDOR_ITF_SLATE_RX/TX` → `EP_SLATE_OUT/IN` since they're endpoint addresses
- 2026-11-29: media notes:
  - zbus is 6.x now: `Value` → `Variant`, proxy/match-rule builders don't return `Result` until `.build()`, proxy trait has to be `pub` to use the generated proxy outside the module
  - `playerctld` re-exports whichever player was used last, so it's ignored by default (`Config::ignore_players`)
  - cider with mpris off still works: it shows up as `PlayerId::CiderRpc` driven entirely by the rpc
  - rating/add-to-library go to cider's rpc even when cider is the mpris player; everything else uses mpris
  - integration test (`tests/mpris_bus.rs`) spins up its own `dbus-daemon` and a fake `mpris-server` player, so it never touches your real session
- 2026-11-29: sysstats notes:
  - sysinfo 0.40: constructors return `Result`, `Cpu::usage()` (not `cpu_usage`), network names are `OsString`. `refresh_cpu_all()` is needed for frequency
  - sampling runs on its own std thread and stops by itself once every `watch::Receiver` is dropped
  - process names: nix wrappers show up as `.foo-wrapped` (cut to 15 chars, e.g. `.tailscaled-wra`), unwrapped back to `foo`
  - plan changed `gpu: Option<Gpu>` → `gpus: Vec<Gpu>`
- 2026-11-29: audio notes:
  - node volume lives in `info.params.Props[i].channelVolumes` (the first Props entry that has it); display volume = cube root of the linear average, checked against `wpctl get-volume` (0.013026 → 0.24)
  - `pw-dump --monitor` re-prints the whole object on every change; removals are `{"id": N, "info": null}`; the `default` metadata is merged by key (null value = unset)
  - fixtures come from a real capture on sylveon while `pw-play` played 2s of silence at volume 0 (the only thing that touched the real audio graph); the mute + default-switch batches are hand-edited copies of real objects
  - stream → sink routing isn't tracked yet (would need links or `target.object`)
- 2026-11-29: esp-idf: v6.1 needs a newer idf-component-manager than esp-dev ships (and 3.x needs esp-pylib, not in nixpkgs); pinned v5.5.2 instead, firmware builds clean on it
- 2026-11-29: toolchains: zed's gpui needs rust 1.100 apis, but nightly 1.102's std breaks for the espidf target; host and firmware now have separate toolchain files and dev shells
- 2026-11-29: host nixpkgs bumped because binaries built against glibc 2.42 can't load sylveon's mesa vulkan drivers (need 2.44). firmware keeps the september nixpkgs via `nixpkgs-esp`
- 2026-11-29: gpui headless = `HeadlessAppContext` (test-support feature) + `WgpuHeadlessRenderer`, driven by `advance_clock` + `run_until_parked` each frame, then `window.draw(cx).clear(cx)` + `render_to_image()`. forgetting `.clear(cx)` leaks the element arena every frame
- 2026-11-29: esp-idf-sys doesn't rebuild when `firmware/shim/*` changes: run `cargo clean -p esp-idf-sys` after editing the shim
- 2026-11-29: hardware: the touch thread had never worked on esp-idf 5.5.2 (no i2c clock source, gpio 7/8 already owned by the panel component's i2c bus, wrong gt911 panel-io config); fixed and confirmed on the board. rotation 90 put the splash upside down, so the default is now 270
- 2026-11-29: serial log without a monitor: reset via rts and read the port with pyserial (see the session scratchpad's serial_log.py; easy to recreate)
- 2026-11-29: ui redesign after feedback ("too small", "looks vibecoded", "swiping the mixer breaks it"): 4x2 grid, tiles are read-only previews, tap opens fullscreen views. neutral palette, pink accent, system fonts via fontconfig, svg icons, path-drawn fading charts. media fullscreen gets a blurred art backdrop and an art-derived accent (hue histogram, not the brightest pixel). mixer drags lock their target stream at drag start; streams younger than 1.5s are hidden; `[mixer] hide` list
- 2026-11-29: confirmed with cider open: mpris path works (track, art, position); cider's rpc returns 403 without a token, so the extras correctly stay hidden
- 2026-11-29: host ↔ device confirmed over usb: frames sent, 1443 touch reports received and turned into gestures; orientation confirmed by the human
- 2026-11-29: banding fixed (565 dither on the host + rgb888 firmware, auto-detected over usb; human flashed 888 and confirmed the blur looks fine)
- 2026-11-29: lyrics via cider's amapi proxy (token kept out of the repo), two-column lyrics layout with animated lines
- 2026-11-29: transitions (page slide, open/close reveal), dynamic frame rate, visibility-aware redraws: idle 4.8% -> 2.0% cpu
- 2026-11-29: firmware: refresh-done synced flips, stale-frame dropping, 60 Hz rgb888 timing (1000 Mbit/s lanes, 60 MHz pixel clock). flashed, boots clean; panel output not yet confirmed by the human
- 2026-11-29: lyrics: position jitter smoothing (suspected freeze cause, unconfirmed since cider was paused), constant-size lines, anchored current line
- 2026-11-29: home layout implemented (hero + glances + dock over the art backdrop), default config switched to it; grid layout still supported
- 2026-11-29: mirror over http (`--mirror`, localhost:7373, mjpeg), `[background]` colour/gradient/image
- 2026-11-29: lyrics button reliability (retries, transient cider failures), web config editor (localhost, toml_edit ops, validation, .bak, token redaction, csrf/host checks)
- 2026-11-29: discord widget (official client local rpc: voice channel, members, speaking, mute/deafen; hero/glance/tile/dock/fullscreen; editor section). tested against fakes only, not real discord yet
- 2026-11-29: lyrics for cider library tracks (use reportingId/catalogId, not the library id). discord round 2: skip arrpc sockets, per-person volume + mute for me, leave/rejoin + quick-join channels, ping, opt-in notification toasts, events queued during requests
- 2026-11-29: lyrics need a cider token in the user's config (403 otherwise, now logged); logging wired up for every crate; bigger notification toasts with the sender's avatar
- 2026-11-29: case v1–v3 (back shell, stand, fit plate; hidden usb-c pocket; 14 mm deep). mirror one-frame-behind fix, usb keepalive from the usb thread, reset reason reported by the firmware (not flashed yet)
- 2026-11-30: case: thin spots fixed, corner screws only, M1.6 for the P4-Pico, board lowered 1.1 mm for the display ribbon (speaker plug removed). first test fit found the screw size and ribbon problems; the changes aren't re-fitted yet
- 2026-11-30: backup demo video (`demo/`), framed mirror with touch dots
- 2026-11-30: frames for the device encoded as video-range ycbcr, because the p4's jpeg decoder is limited-range bt.601 (dark greys were crushed). not yet checked on the panel
