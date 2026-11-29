# slate plugins

plugins are wasm components built against `plugin-api/wit/slate.wit`. the host runs each tile's plugin on its own thread with a fuel limit per call, so a slow or stuck plugin can't freeze the deck.

## the api

a plugin exports:

- `init(config)`: gets the tile's `config = { ... }` table from the deck config, flattened to string pairs. return `err` to show an error on the tile
- `render(size) -> list<node>`: describes the tile. wit has no recursive types, so nodes are a flat list with parent indices; a node's parent has to come before it. kinds: `column`, `row`, `text`, `bar(0..1)`, `spacer`. colours are theme names (`text`, `muted`, `accent`, `warn`), not rgb, so plugins follow the theme
- `on-event(event) -> bool`: `tap`, `long-press`, `drag`, `drag-end`, in tile-local pixels. return true to re-render
- `tick(now-ms) -> bool`: called every second. return true to re-render

and can import:

- `log(msg)`: goes to the host's stderr, prefixed with the plugin name
- `now-ms()`: wall-clock unix millis
- `http-get(url)`: only if the tile has `allow = ["http"]`, otherwise it returns an error. http(s) only, 10s timeout, 1 MiB body cap

## building

```sh
cd plugins
cargo build --release --target wasm32-wasip2
```

the `.wasm` files land in `plugins/target/wasm32-wasip2/release/`. point the deck at them:

```toml
plugins_dir = "/path/to/plugins/target/wasm32-wasip2/release"

[[pages]]
name = "home"
tiles = [
  { kind = "plugin", path = "counter.wasm", at = [0, 0], config = { label = "coffees" } },
  { kind = "plugin", path = "weather.wasm", at = [1, 0], size = [2, 1], allow = ["http"],
    config = { name = "oslo", latitude = 59.91, longitude = 10.75, refresh_minutes = 15 } },
]
```

## examples

- `counter/`: no permissions. tap counts up, long-press resets. the host's tests build and drive this one
- `weather/`: current weather from open-meteo (no api key), refreshes every `refresh_minutes` (min 5) or on tap
