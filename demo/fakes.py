import json
import os
import socket
import struct
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("SLATE_DEMO_PORT", "10799"))
RUNTIME = os.environ["XDG_RUNTIME_DIR"]
ASSETS = os.environ["SLATE_DEMO_ASSETS"]
START = time.monotonic()
SONG_AT = 41.0

TRACK = {
    "name": "F**k My Computer",
    "artistName": "Ninajirachi",
    "albumName": "I Love My Computer",
    "durationInMillis": 190578,
    "artwork": {"width": 1200, "height": 1200, "url": f"http://127.0.0.1:{PORT}/art/{{w}}x{{h}}bb.jpg"},
    "playParams": {"id": "1824602992", "kind": "song"},
    "hasLyrics": False,
    "hasTimeSyncedLyrics": False,
    "inFavorites": True,
    "inLibrary": True,
    "shuffleMode": 0,
    "repeatMode": 0,
}
QUEUE = [
    {"id": "1824602992", "attributes": {"name": "F**k My Computer", "artistName": "Ninajirachi"}},
    {"id": "1824602994", "attributes": {"name": "CSIRAC", "artistName": "Ninajirachi"}},
    {"id": "1824602997", "attributes": {"name": "Delete", "artistName": "Ninajirachi"}},
    {"id": "1824603216", "attributes": {"name": "All I Am", "artistName": "Ninajirachi"}},
]

ME = {"id": "10", "username": "skye", "global_name": "skye", "avatar": "skye"}
FRIENDS = [
    ({"id": "11", "username": "lunarfox"}, {}),
    ({"id": "12", "username": "byte_sized"}, {"self_mute": True}),
    ({"id": "13", "username": "n0va"}, {}),
]
NOTES = [
    (8.0, "lunarfox", "is that the touchscreen thing? it looks so clean"),
    (27.5, "byte_sized", "send me the case files when you're done"),
    (35.0, "n0va", "vc in 5?"),
]


def elapsed():
    return time.monotonic() - START


class Http(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, body, ctype="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        p = self.path.split("?")[0]
        if p.startswith("/art/"):
            return self.reply(200, open(os.path.join(ASSETS, "art.jpg"), "rb").read(), "image/jpeg")
        if p.startswith("/avatars/10/"):
            return self.reply(200, open(os.path.join(ASSETS, "skye.png"), "rb").read(), "image/png")
        if p == "/api/v1/playback/active":
            return self.reply(200, {"status": "ok"})
        if p == "/api/v1/playback/now-playing":
            pos = (SONG_AT + elapsed()) % (TRACK["durationInMillis"] / 1000)
            info = dict(TRACK, currentPlaybackTime=pos, remainingTime=TRACK["durationInMillis"] / 1000 - pos)
            return self.reply(200, {"status": "ok", "info": info})
        if p == "/api/v1/playback/is-playing":
            return self.reply(200, {"status": "ok", "is_playing": True})
        if p == "/api/v1/playback/volume":
            return self.reply(200, {"status": "ok", "volume": 0.7})
        if p == "/api/v1/playback/queue":
            return self.reply(200, QUEUE)
        self.reply(404, {"error": "not found"})

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        self.rfile.read(n)
        if self.path.startswith("/api/v1/amapi/"):
            return self.reply(404, {"error": "no lyrics in the demo"})
        self.reply(200, {"status": "ok"})


def send(conn, op, payload):
    body = json.dumps(payload).encode()
    conn.sendall(struct.pack("<II", op, len(body)) + body)


def recv(conn):
    head = b""
    while len(head) < 8:
        chunk = conn.recv(8 - len(head))
        if not chunk:
            return None
        head += chunk
    op, n = struct.unpack("<II", head)
    body = b""
    while len(body) < n:
        chunk = conn.recv(n - len(body))
        if not chunk:
            return None
        body += chunk
    return op, json.loads(body)


def channel():
    states = [{"user": ME, "voice_state": {}}]
    states += [{"user": u, "voice_state": v} for u, v in FRIENDS]
    return {"id": "500", "name": "the computer room", "voice_states": states}


def events(conn, lock):
    notes = list(NOTES)
    order = ["11", "10", "13", "11", "10"]
    speaking = None
    for k in range(10**9):
        time.sleep(1.4)
        now = order[k % len(order)]
        try:
            with lock:
                if speaking:
                    send(conn, 1, {"cmd": "DISPATCH", "evt": "SPEAKING_STOP", "data": {"user_id": speaking}})
                send(conn, 1, {"cmd": "DISPATCH", "evt": "SPEAKING_START", "data": {"user_id": now}})
                while notes and notes[0][0] <= elapsed():
                    _, who, text = notes.pop(0)
                    send(conn, 1, {"cmd": "DISPATCH", "evt": "NOTIFICATION_CREATE",
                                   "data": {"channel_id": "600", "title": who, "body": text}})
        except OSError:
            return
        speaking = now


def discord_client(conn):
    lock = threading.Lock()
    hs = recv(conn)
    if not hs:
        return
    send(conn, 1, {"cmd": "DISPATCH", "evt": "READY", "data": {"v": 1, "user": ME}})
    started = False
    while True:
        msg = recv(conn)
        if not msg:
            return
        _, m = msg
        cmd, nonce, args = m.get("cmd"), m.get("nonce"), m.get("args") or {}
        if cmd == "AUTHENTICATE":
            data = {"user": ME, "scopes": ["rpc", "rpc.voice.read", "rpc.voice.write", "rpc.notifications.read"]}
        elif cmd == "GET_SELECTED_VOICE_CHANNEL":
            data = channel()
        elif cmd in ("GET_VOICE_SETTINGS", "SET_VOICE_SETTINGS"):
            data = {"mute": False, "deaf": False}
        elif cmd == "GET_CHANNEL":
            data = channel()
        elif cmd == "SET_USER_VOICE_SETTINGS":
            data = {"user_id": args.get("user_id"), "volume": args.get("volume", 100), "mute": args.get("mute", False)}
        elif cmd in ("SUBSCRIBE", "UNSUBSCRIBE"):
            data = {"evt": m.get("evt")}
        else:
            data = {}
        with lock:
            send(conn, 1, {"cmd": cmd, "nonce": nonce, "data": data})
        if cmd == "SUBSCRIBE" and not started:
            started = True
            threading.Thread(target=events, args=(conn, lock), daemon=True).start()


def discord_server():
    path = os.path.join(RUNTIME, "discord-ipc-0")
    if os.path.exists(path):
        os.unlink(path)
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.bind(path)
    s.listen()
    while True:
        conn, _ = s.accept()
        threading.Thread(target=discord_client, args=(conn,), daemon=True).start()


threading.Thread(target=discord_server, daemon=True).start()
print("fakes up", flush=True)
ThreadingHTTPServer(("127.0.0.1", PORT), Http).serve_forever()
