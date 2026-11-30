#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
demo=$PWD
repo=$(dirname "$demo")
out=${1:-$demo/out}
assets=$demo/assets
mkdir -p "$out" "$assets"

[ -f "$assets/art.jpg" ] || curl -sSfL -o "$assets/art.jpg" \
  "https://is1-ssl.mzstatic.com/image/thumb/Music211/v4/51/41/9c/51419c3f-dce3-5072-eb94-fc453f6fdb87/199350974793.jpg/1200x1200bb.jpg"
[ -f "$assets/skye.png" ] || curl -sSfL -o "$assets/skye.png" "https://cdn.foxpost.ing/auth/skye.png"

tmp=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/run" "$tmp/state/slate"
chmod 700 "$tmp/run"
printf '{"access_token":"demo","refresh_token":null,"expires_at":4102444800}' > "$tmp/state/slate/discord-token.json"

export XDG_RUNTIME_DIR=$tmp/run XDG_STATE_HOME=$tmp/state
export SLATE_DEMO_ASSETS=$assets SLATE_DEMO_DUMP=$demo/pw-dump.json
export PATH=$demo/bin:$PATH

python3 "$demo/fakes.py" &
sleep 1

config=$demo/config.toml
if [ "${REAL_CIDER:-0}" = 1 ]; then
  sed 's|^url = "http://127.0.0.1:10799"|url = "http://localhost:10767"|; s|^token = "demo"|token_file = "~/.config/slate/cider-secret"|' \
    "$demo/config.toml" > "$tmp/config.toml"
  config=$tmp/config.toml
fi

rm -rf "$out/frames"
dbus-run-session -- "$repo/target/release/slate" --config "$config" --script "${TOUR:-$demo/tour.txt}" --record "$out/frames"

python3 - "$out/frames" > "$out/frames/concat.txt" <<'EOF'
import sys, os
d = sys.argv[1]
rows = [l.split() for l in open(os.path.join(d, "times.txt"))]
for (name, t), (_, nxt) in zip(rows, rows[1:] + [[None, str(float(rows[-1][1]) + 1)]]):
    print(f"file '{name}'")
    print(f"duration {float(nxt) - float(t):.4f}")
print(f"file '{rows[-1][0]}'")
EOF
ffmpeg -y -loglevel error -f concat -safe 0 -i "$out/frames/concat.txt" \
  -vf "scale=1920:1080:flags=lanczos,fps=60,format=yuv420p" -c:v libx264 -crf 16 -preset slow \
  "$out/demo.mp4"
echo "wrote $out/demo.mp4"
