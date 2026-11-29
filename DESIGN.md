# slate: design + decision log

what got built in the 2026-11-29 session, why it's built that way, what's verified and what isn't, and what this session says about llm-written code in open source. everything in here comes from this repo and this session; there are no outside examples.

`PLAN.md` = what's planned. `PROGRESS.md` = where work stopped. this file = why.

---

## 1. the project

slate is a touchscreen streamdeck-ish device:

- **firmware/**: esp32-p4 + 720x1280 mipi-dsi panel (hx8394) + gt911 touch. receives jpeg frames over usb bulk, hw-decodes them into the framebuffer, sends touch back
- **lib/**: the usb protocol shared by host and firmware
- **software/**: the host app (still the iced counter demo)
- **widgets/**: added this session. ui-free data layers for the first three widgets: `media`, `sysstats`, `audio`

before this session, all of the code (firmware, lib, software, flake) was written by the human owner. everything under `widgets/`, the protocol fixes, the tests, and the three markdown docs were written by claude (opus 5.5) in claude code.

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

---

## 3. decisions

each one: what, why, what else was on the table, what it costs.

### 3.1 ui library: gpui (planned, not built yet)

- **what:** gpui, rendered headless on wgpu, read back to rgba, jpeg'd and sent over usb. slint is the fallback
- **why:** the human asked for gpui. gpui's linux backend moved to wgpu, and a headless wgpu renderer landed upstream (zed pr #64718, merged 2026-09-25), which is the missing piece for offscreen rendering
- **unknown:** that renderer is gated behind `test-support` / `bench-support`. whether its test contexts run on wall-clock time (timers, animations) is unverified, and the plan makes it the first thing to check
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

## 4. what's verified and what isn't

| thing | how it was checked | status |
|---|---|---|
| protocol encode/parse | 7 round-trip tests, including odd buffer offsets | ✅ |
| host software builds | `cargo build -p software` | ✅ |
| mpris tracking + control | integration test: private `dbus-daemon` + fake `mpris-server` player, then discover / play / seek / pause / disappear | ✅ |
| cider rpc parsing | fixture json shaped from cider's docs | ⚠️ fixture is hand-written, see 6.3 |
| cider against a real cider | not done, cider wasn't running | ❌ |
| cider artwork `{w}x{h}` template | from memory, not docs | ❌ unverified |
| sysstats numbers | live run vs `free`, `nproc`, `/proc/loadavg`, amdgpu sysfs | ✅ |
| audio parsing | real `pw-dump` capture from the dev machine | ✅ |
| audio live | read-only `watch` run, output matched `wpctl status` exactly | ✅ |
| audio writes (`wpctl`) | fake `wpctl` script that logs its args | ✅ logic only, never changed real volume |
| firmware | not built, not run | ❌ |
| gpui headless + real-time | not started | ❌ |

tests: 41 test functions across `lib/` and `widgets/`.

---

## 5. usage stats

taken from claude code's own session transcript (`~/.claude/projects/.../<session>.jsonl`), summed per api response. snapshot at 10:49 local. writing this doc came after that, so the real totals are a bit higher.

### tokens + time

| | main session (opus 5.5) | subagent 1: read zed prs (haiku 5.5) | subagent 2: read cider docs (haiku 5.5) |
|---|---|---|---|
| api calls | 90 | 2 | 5 |
| tool calls | 117 | 4 | 5 |
| fresh input tokens | 194 | 4 | 12 |
| cache-write input tokens | 259,460 | 34,568 | 19,081 |
| cache-read input tokens | 15,041,828 | 3,781 | 57,216 |
| output tokens | 150,228 | 3,276 | 6,516 |
| wall time | 35m 24s | 18s | 28s |

- **total input** (all kinds, all three agents): ~15.4 million tokens, ~98% of it cache reads. each tool call re-sends the conversation so far, and the cache is what makes that affordable
- **total output:** ~160k tokens
- web searches: 9 (all in the main session)
- dollar cost: not computed. it depends on the plan/pricing, and making up a number would be worse than leaving it out

### code

diff from the last human commit (`43f7d70`) to `e6afa42`:

| | lines added | lines removed |
|---|---|---|
| rust | 3,696 | 21 |
| json fixtures | 9,872 | 0 |
| markdown | 385 | 0 (before this doc) |
| toml | 41 | 1 |
| nix | 1 | 0 |
| Cargo.lock | 1,060 | 22 |

- **dependency graph:** 473 → 566 crates in `Cargo.lock` (+93), mostly from `zbus`, `reqwest` + rustls + `aws-lc-rs`, `image`, `sysinfo`
- **commits:** 9 backfilled (human code) + 7 written in the session (before this doc)
- **rough rate:** ~3,700 lines of rust plus tests in ~35 minutes of wall clock, all while the human was doing something else

---

## 6. case study: what this session shows about llm-written code in open source

the presentation angle is how llms are hurting open source. these are the things that actually happened in this repo that bear on that. some are claude's own mistakes, written down plainly. a few points at the end go the other way, because leaving them out would make the case study less honest, not stronger.

### 6.1 the model's knowledge was out of date for the libraries it used

- `zbus` was at 6.5 and `sysinfo` at 0.40, both newer than what claude knew well. the first drafts were written against older apis (`Value` instead of `Variant`, builder methods returning `Result`, `cpu_usage()` instead of `usage()`) and failed to compile
- the fix was reading the crates' source in `~/.cargo/registry`, i.e. maintainers' unpaid work, used as reference material with nothing going back to them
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

- ~3,700 lines of rust in ~35 minutes, across 3 new crates, while the human was busy with other things
- 41 tests, but every one of them was written by the same model that wrote the code. they check that the code does what claude meant, not what a maintainer would want
- nobody has reviewed any of it yet. if this were a pr to someone else's project, a volunteer maintainer would be the one paying for that review
- there's no `LICENSE` file in the repo. nothing in the workflow asked about licensing before generating thousands of lines

### 6.9 it touched the real machine

- to capture realistic pipewire output, claude played 2 seconds of silence at volume 0 through the user's actual audio graph. harmless, but it was a side effect on a real system to make a test fixture, and the user didn't ask for it specifically
- it read the user's live dbus session and audio state

### 6.10 the other side, for honesty

things in this session that open source arguably benefits from:

- it found real bugs in the human's code that had gone unnoticed: the inverted usb rx check (all incoming data dropped), the alignment panic, the wrong endpoint addresses, the esp-idf version mismatch
- it wrote tests where there were none, including a hermetic dbus integration test, and verified numbers against the real system instead of trusting itself
- it flagged its own unverified claims (cider artwork, gpui timing) instead of stating them as fact
- every one of those still needs a human to check it, which is the whole point of 6.8

---

## 7. where to pick up

see `PROGRESS.md`. next: phase 1 firmware fixes (compile-check only, since there's no hardware access), then the gpui spike.
