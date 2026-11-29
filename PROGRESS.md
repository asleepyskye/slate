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
- [ ] phase 0: protocol fixes + round-trip tests
- [ ] phase 0: software builds (application.rs removed, usb endpoint addresses)
- [ ] 5a media: crate scaffold, mpris source, cider source, merge, watch example, tests
- [ ] 5b sysstats: crate scaffold, sampler, rates, gpu, watch example, tests
- [ ] 5c audio: crate scaffold, pw-dump parser, monitor loop, wpctl commands, watch example, tests
- [ ] phase 1 firmware fixes (can't be hardware-tested from here, compile-check only)

## next up

phase 0 protocol fixes.

## log

- 2026-11-29: moved the empty jj-created `firmware/.git` (one empty commit, no files) out of the tree so the root repo can track `firmware/`. the root `.jj` points its git backend at `./.git`, which is now this fresh repo, so `jj` here will be confused: `rm -rf .jj && jj git init --colocate` if you want jj back
- 2026-11-29: `.gitignore` gained `.direnv/` and `build.log`
- 2026-11-29: dev shell wouldn't build: hash mismatch on esp-idf source. cause + fix in PLAN.md phase 0
