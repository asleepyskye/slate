# progress

running log so work can be picked back up. newest at the bottom of each section. see `PLAN.md` for the why.

## how to resume

1. `git log --oneline`: every step is its own commit
2. check the **next up** list below
3. dev shell: `nix develop --impure` (or direnv). host crates build from the repo root, firmware from `firmware/`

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
- [ ] phase 1 firmware fixes (can't be hardware-tested from here, compile-check only)

## next up

phase 1 firmware fixes (compile-check only).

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
