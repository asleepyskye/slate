# ⚠️ WARNING! ⚠️
96% of this is vibecoded slop.

this started off as a side project that was continued for a class, but due to chronic illness i was unable to finish it in time.

the original hardware design, USB protocol and concept were all me.

it was finished using claude code, all generated commits have the "co-authored" trailer, and there's a log of the entire process in DESIGN.md.

depending on if i have time and energy, i will rewrite this soon, as it's a passion project that i don't want LLM generated code anywhere near.

my final presentation for the class is a talk on about how LLMs are negatively affecting open source software, and i will likely link at least the slides here at some point.

my decision to finish it using claude code was in part to prove a point for this presentation.


in case this somehow finds the wrong audience, a disclaimer that this is the only LLM-generated code that can be found anywhere online associated with my persona.

all other projects/PRs i work on are purely human written by me.


anyway.
begin vibecoded slop:

# esp-slate

a touchscreen streamdeck-ish thing. the host renders the whole ui on the gpu, jpegs it and sends it over usb to an esp32-p4 with a 720x1280 panel. the p4 hardware-decodes it straight into the framebuffer and sends touches back.

```
host (gpui, headless) ──jpeg over usb bulk──▶ esp32-p4 ──▶ mipi-dsi panel
        ▲                                         │
        └──────────── touch over usb bulk ◀── gt911
```

## layout

| dir | what |
|---|---|
| `software/` | the host app (`slate`): gpui deck, tiles, gestures, usb link, wasm plugin host |
| `widgets/media` | mpris + cider rpc data layer |
| `widgets/sysstats` | cpu / mem / gpu / temps / net / disk sampler |
| `widgets/audio` | pipewire mixer (`pw-dump` + `wpctl`) |
| `widgets/discord` | discord voice + notifications over the desktop client's local rpc |
| `lib/` | usb protocol shared by host and firmware |
| `firmware/` | esp32-p4 firmware (esp-idf 5.5.2 via esp-idf-sys) |
| `plugin-api/wit/` | the wasm plugin interface |
| `plugins/` | example plugins (separate cargo workspace, wasm only) |
| `nix/` | home-manager + nixos modules |
| `case/` | 3d-printable enclosure, see `case/README.md` |
| `demo/` | records a demo video of the app against stand-in services (`demo/record.sh`) |

`PLAN.md` is the plan, `PROGRESS.md` is where things stand, `DESIGN.md` is why things are the way they are.

## dev shells

two shells, on purpose: the host needs a newer rust (zed's gpui) and the firmware needs an older one (newer nightlies break std for the esp target).

```sh
nix develop --impure            # host: root workspace + plugins
nix develop --impure .#firmware # firmware: run inside firmware/
```

## running the host

```sh
cargo run --release -p software           # waits for the device, reconnects on its own
cargo run -p software -- --no-usb --png out.png --frames 60 [--page 1] [--tap 1142,592]
```

the second form renders to a png instead of the device. `--tap x,y` (repeatable) injects taps, which is handy for checking layouts and gestures without hardware.

config lives at `~/.config/slate/config.toml` (or `--config FILE`) and hot-reloads. with no file, `software/default-config.toml` is used, which is also the reference for the format: grid size, theme, rotation, cider settings, and pages of tiles (`clock`, `command`, `page`, `media`, `stat`, `stats`, `mic`, `volume`, `mixer`, `plugin`).

pages use `layout = "hero"` (the default config): one hero widget (music, or the clock when nothing plays; system graphs; the mixer), up to 5 text-first glance rows on the right, and a dock of pill buttons (`icon = "terminal" | "folder" | "grid" | "globe" | "power"`), all over the blurred album art. tapping the hero's play/skip/progress controls acts directly; tapping anywhere else on a widget opens it fullscreen. `layout = "grid"` with `tiles = [...]` still works.

tiles on the grid are previews. tapping one opens it fullscreen (media, mixer, system, clock, plugins), and the round back button or a pull-down from the top edge closes it. command, page and mic tiles act directly on tap. swiping left/right anywhere on the grid changes page. in fullscreen media: swipe to skip, drag the progress bar to seek, long-press to switch player. in the fullscreen mixer: drag a slider, tap its label to mute, tap the output pill to switch device.

looks: `font`/`mono_font = "system"` resolve through fontconfig (`sans-serif` / `monospace`). `[theme] accent` sets the accent (default `#ff7eb3`), any tile can override it with `accent = "#rrggbb"`, and `media_accent = "art"` takes the media views' accent from the album art. `[mixer] hide = ["app"]` hides apps from the mixer; streams also only show up after they've existed for 1.5s, so ui sounds don't flash in and out.

**mirror for presenting:** `slate --mirror` (or `[mirror] listen = "127.0.0.1:7373"`) serves the screen at http://127.0.0.1:7373, centred in a frame drawn like the waveshare screen's front, with a dot wherever a finger is on the real screen, on a page you can fullscreen (click it) or add to obs as a browser source. it's localhost-only by default, frames are only encoded while someone watches, and it works without the device (`--no-usb --mirror`).

**config editor:** `slate --editor` (or any time the mirror is on) serves a web editor at http://127.0.0.1:7373/config with the live preview next to it: pages (hero / glances / dock or grid tiles), look (accent, background, fonts, rotation), integrations (cider, mixer, plugins) and a raw toml tab. edits are validated with the same parser the app uses before anything is written, comments in your file are kept, the previous version is saved as `config.toml.bak`, and the app hot-reloads. the cider token is never sent back to the browser. write requests are only accepted from the editor's own origin on localhost.

**discord:** shows your voice channel (who's in it, who's talking, who's muted) and gives you mute/deafen buttons. it needs the official discord client and your own app:

1. make an app at https://discord.com/developers/applications, and under oauth2 add `http://localhost` as a redirect
2. put the secret somewhere private (`~/.config/slate/discord-secret`, `chmod 600`)
3. in the config:
   ```toml
   [discord]
   client_id = "123456789012345678"
   client_secret_file = "~/.config/slate/discord-secret"
   ```
4. add `{ kind = "discord" }` as a hero, glance, dock item or grid tile. the first time, discord pops up asking you to allow slate

the dock version toggles mute on tap; the others open the fullscreen view. if the token exchange complains about the redirect, set `redirect_uri = "http://localhost"` in `[discord]` too.

in the fullscreen view:
- tap someone to get a volume slider (0–200%, same as discord's user volume) and "mute for me"
- **leave** hangs up; when you're not in a call it lists the channel you were last in plus your quick-join channels (`channels = ["voice channel id", …]`, copy ids with discord's developer mode)
- your ping shows top right while connected

`notifications = true` shows discord's message notifications as a toast on the deck for 6 seconds (tap to dismiss). it's off by default because the toast also shows up on the mirror, so think about that before presenting. turning it on makes discord ask for approval once more, since it's an extra permission.

slate skips sockets that don't speak voice rpc (equibop/vesktop's arrpc sits on `discord-ipc-0` and only does rich presence), so having both running is fine.

**background:** `[background]` takes `color = "#rrggbb"`, `gradient = { from = "#…", to = "#…", angle = 160 }` or `image = "~/Pictures/wall.jpg"` (with `blur = true` and `dim = 0.3`). `art = true` layers the blurred album art on top on hero pages while music plays.

cider extras (lyrics, likes, library, up next) need cider's rpc token: settings → connectivity → manage external application access, then `[cider] token_file = "/path/to/token"`. without it cider answers slate with 403 and slate only sees it as a plain media player (slate prints a warning saying so). warnings go to stderr; `RUST_LOG=debug slate` shows more.

## firmware

```sh
nix develop --impure .#firmware
cd firmware
./flash.sh --monitor          # release build, flash, then serial monitor
DRY_RUN=1 ./flash.sh          # build the images without touching the device
```

`flash.sh` uses esptool instead of `espflash flash`, because espflash 4.6 panics on this elf ("appdesc segment not found"). after editing `firmware/shim/*`, run `cargo clean -p esp-idf-sys`, since its build script doesn't notice shim changes.

## plugins

see `plugins/README.md`. short version: build with `cargo build --release --target wasm32-wasip2` in `plugins/`, then add a `kind = "plugin"` tile pointing at the `.wasm`. http only works with `allow = ["http"]`.

## nix

```nix
# flake inputs: slate.url = "path:/path/to/esp-slate";

# nixos: lets your user open the device without root
imports = [ slate.nixosModules.default ];
hardware.slate.enable = true;

# home-manager: runs slate as a user service
imports = [ slate.homeManagerModules.default ];
services.slate.enable = true;
services.slate.settings = { /* same shape as config.toml */ };
```

`nix build .#default` builds the host app, wrapped with vulkan and the pipewire tools on its path.

## license

[AGPL-3.0-or-later](LICENSE). you can use, change and share slate, including commercially, but if you distribute a changed version or run one for others over a network, you have to publish its source under the same license. this covers the case files in `case/` too.
