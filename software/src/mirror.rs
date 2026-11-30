use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const PAGE: &str = r##"<!doctype html>
<html><head><meta charset="utf-8"><title>slate</title>
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>
html,body{margin:0;height:100%;overflow:hidden;background:#1c1e23}
body{display:grid;place-items:center;cursor:pointer}
.device{position:relative;width:min(92vw,calc(92vh*1870/1052));aspect-ratio:1870/1052;filter:drop-shadow(0 24px 48px rgba(0,0,0,.45))}
.device img{position:absolute;left:7.2193%;top:7.2243%;width:85.5615%;height:85.5513%;display:block;background:#000}
.device svg{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}
.touches{position:absolute;left:7.2193%;top:7.2243%;width:85.5615%;height:85.5513%;pointer-events:none}
#dot{position:absolute;width:7%;aspect-ratio:1;border-radius:50%;transform:translate(-50%,-50%) scale(1.5);opacity:0;
background:rgba(255,255,255,.3);border:3px solid rgba(255,255,255,.9);box-shadow:0 0 18px rgba(0,0,0,.45);
transition:opacity .35s,transform .35s}
#dot.down{opacity:1;transform:translate(-50%,-50%) scale(1);transition:opacity .05s,transform .1s}
</style></head>
<body onclick="document.documentElement.requestFullscreen()">
<div class="device"><img src="/stream.mjpg" alt="slate"><div class="touches"><div id="dot"></div></div>
<svg viewBox="0 0 1870 1052"><defs><mask id="hole"><rect width="1870" height="1052" fill="#fff"/><rect x="135" y="76" width="1600" height="900" rx="4" fill="#000"/></mask></defs>
<g mask="url(#hole)"><rect width="1870" height="1052" rx="58" fill="#0b0b0e"/><rect x="2" y="2" width="1866" height="1048" rx="56" fill="none" stroke="#3b3d45" stroke-width="4"/><rect x="133" y="74" width="1604" height="904" rx="6" fill="none" stroke="#000" stroke-width="4"/></g></svg>
</div>
<script>
const dot = document.getElementById("dot");
new EventSource("/touches").onmessage = e => {
  if (e.data === "up") return dot.classList.remove("down");
  const [x, y] = e.data.split(" ").map(Number);
  dot.style.left = x * 100 + "%";
  dot.style.top = y * 100 + "%";
  dot.classList.add("down");
};
</script>
</body></html>
"##;

#[derive(Default)]
struct Touch {
    seq: u64,
    at: Option<(f32, f32)>,
}

const TOUCH_KEEPALIVE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Latest {
    seq: u64,
    jpeg: Option<Arc<Vec<u8>>>,
}

const REPEAT_AFTER: Duration = Duration::from_millis(100);
const IDLE_RESEND: Duration = Duration::from_secs(2);

const EDITOR: &str = include_str!("editor.html");
const MAX_BODY: usize = 1 << 20;

#[derive(Clone)]
pub struct Mirror {
    latest: Arc<(Mutex<Latest>, Condvar)>,
    touch: Arc<(Mutex<Touch>, Condvar)>,
    viewers: Arc<AtomicUsize>,
    editor: Option<Arc<crate::editor::Editor>>,
    pub addr: SocketAddr,
}

struct Request {
    method: String,
    path: String,
    host: Option<String>,
    origin: Option<String>,
    json: bool,
    body: Vec<u8>,
}

fn read_request(reader: &mut BufReader<TcpStream>) -> std::io::Result<Request> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_owned();
    let path = parts.next().unwrap_or("/").to_owned();
    let (mut host, mut origin, mut json, mut len) = (None, None, false, 0usize);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim().to_owned();
            match k.trim().to_ascii_lowercase().as_str() {
                "host" => host = Some(v),
                "origin" => origin = Some(v),
                "content-type" => json = v.starts_with("application/json"),
                "content-length" => len = v.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = vec![0u8; len.min(MAX_BODY)];
    std::io::Read::read_exact(reader, &mut body)?;
    Ok(Request {
        method,
        path,
        host,
        origin,
        json,
        body,
    })
}

fn respond(out: &mut TcpStream, code: &str, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {code}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body)
}

fn local_name(v: &str, port: u16) -> bool {
    let v = v.trim_start_matches("http://");
    [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")]
        .iter()
        .any(|ok| v == ok)
}

impl Mirror {
    pub fn start(addr: &str, editor: Option<crate::editor::Editor>) -> anyhow::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let m = Mirror {
            latest: Arc::default(),
            touch: Arc::default(),
            viewers: Arc::default(),
            editor: editor.map(Arc::new),
            addr: listener.local_addr()?,
        };
        let server = m.clone();
        std::thread::Builder::new()
            .name("mirror".into())
            .spawn(move || {
                for conn in listener.incoming().flatten() {
                    let m = server.clone();
                    let _ = std::thread::Builder::new()
                        .name("mirror-client".into())
                        .spawn(move || {
                            let _ = m.serve(conn);
                        });
                }
            })?;
        Ok(m)
    }

    pub fn watching(&self) -> bool {
        self.viewers.load(Ordering::Relaxed) > 0
    }

    pub fn publish(&self, jpeg: Vec<u8>) {
        let (lock, cv) = &*self.latest;
        let mut l = lock.lock().unwrap();
        l.seq += 1;
        l.jpeg = Some(Arc::new(jpeg));
        cv.notify_all();
    }

    pub fn touch(&self, at: Option<(f32, f32)>) {
        let (lock, cv) = &*self.touch;
        let mut t = lock.lock().unwrap();
        if t.at != at {
            t.seq += 1;
            t.at = at;
            cv.notify_all();
        }
    }

    fn touch_stream(&self, out: &mut TcpStream) -> std::io::Result<()> {
        write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )?;
        out.flush()?;
        let (lock, cv) = &*self.touch;
        let mut seen = lock.lock().unwrap().seq;
        loop {
            let (s, at) = {
                let t = lock.lock().unwrap();
                let (t, _) = cv.wait_timeout_while(t, TOUCH_KEEPALIVE, |t| t.seq == seen).unwrap();
                (t.seq, t.at)
            };
            if s == seen {
                out.write_all(b": keepalive\n\n")?;
            } else {
                seen = s;
                match at {
                    Some((x, y)) => write!(out, "data: {x:.4} {y:.4}\n\n")?,
                    None => out.write_all(b"data: up\n\n")?,
                }
            }
            out.flush()?;
        }
    }

    fn next_frame(&self, after: u64, wait: Duration) -> Option<(u64, Arc<Vec<u8>>)> {
        let (lock, cv) = &*self.latest;
        let l = lock.lock().unwrap();
        let (l, _) = cv
            .wait_timeout_while(l, wait, |l| l.seq <= after)
            .unwrap();
        l.jpeg.clone().map(|j| (l.seq, j))
    }

    fn api(&self, req: &Request) -> (&'static str, String) {
        let Some(ed) = &self.editor else {
            return ("404 Not Found", r#"{"error":"editor disabled"}"#.into());
        };
        let port = self.addr.port();
        let host_ok = req.host.as_deref().is_some_and(|h| local_name(h, port));
        let origin_ok = req.origin.as_deref().is_none_or(|o| local_name(o, port));
        if !host_ok || !origin_ok {
            return ("403 Forbidden", r#"{"error":"only http://127.0.0.1 / localhost may use the editor api"}"#.into());
        }
        let writes = req.method == "POST";
        if writes && !req.json {
            return ("415 Unsupported Media Type", r#"{"error":"send application/json"}"#.into());
        }
        let body: serde_json::Value = if writes {
            match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(e) => return ("400 Bad Request", serde_json::json!({ "error": e.to_string() }).to_string()),
            }
        } else {
            serde_json::Value::Null
        };
        let state = |r: anyhow::Result<()>| match r.and_then(|_| ed.state()) {
            Ok(s) => ("200 OK", serde_json::to_string(&s).unwrap_or_default()),
            Err(e) => ("400 Bad Request", serde_json::json!({ "error": format!("{e:#}") }).to_string()),
        };
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/api/config") => state(Ok(())),
            ("GET", "/api/catalog") => ("200 OK", crate::editor::catalog().to_string()),
            ("POST", "/api/ops") => {
                let ops: Result<Vec<crate::editor::Op>, _> =
                    serde_json::from_value(body.get("ops").cloned().unwrap_or_default());
                match ops {
                    Ok(ops) => state(ed.apply_ops(&ops)),
                    Err(e) => ("400 Bad Request", serde_json::json!({ "error": e.to_string() }).to_string()),
                }
            }
            ("POST", "/api/raw") => {
                let text = body.get("text").and_then(|t| t.as_str()).unwrap_or_default();
                state(ed.save_text(text))
            }
            ("POST", "/api/validate") => {
                let text = body.get("text").and_then(|t| t.as_str()).unwrap_or_default();
                match crate::editor::Editor::validate_text(text) {
                    Ok(()) => ("200 OK", r#"{"ok":true}"#.into()),
                    Err(e) => ("200 OK", serde_json::json!({ "ok": false, "error": format!("{e:#}") }).to_string()),
                }
            }
            _ => ("404 Not Found", r#"{"error":"not found"}"#.into()),
        }
    }

    fn serve(&self, conn: TcpStream) -> std::io::Result<()> {
        conn.set_write_timeout(Some(Duration::from_secs(5)))?;
        conn.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut reader = BufReader::new(conn.try_clone()?);
        let req = read_request(&mut reader)?;
        let path = req.path.clone();
        let mut out = conn;
        if path.starts_with("/api/") {
            let (code, body) = self.api(&req);
            return respond(&mut out, code, "application/json", body.as_bytes());
        }
        if path == "/config" {
            return match &self.editor {
                Some(_) => respond(&mut out, "200 OK", "text/html; charset=utf-8", EDITOR.as_bytes()),
                None => respond(&mut out, "404 Not Found", "text/plain", b"editor disabled"),
            };
        }
        match path.as_str() {
            "/" => {
                write!(
                    out,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                )?;
            }
            "/frame.jpg" => {
                self.viewers.fetch_add(1, Ordering::Relaxed);
                let frame = self.next_frame(0, IDLE_RESEND);
                self.viewers.fetch_sub(1, Ordering::Relaxed);
                match frame {
                    Some((_, jpeg)) => {
                        write!(
                            out,
                            "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                            jpeg.len()
                        )?;
                        out.write_all(&jpeg)?;
                    }
                    None => write!(out, "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")?,
                }
            }
            "/touches" => self.touch_stream(&mut out)?,
            "/stream.mjpg" => {
                self.viewers.fetch_add(1, Ordering::Relaxed);
                let result = self.stream(&mut out);
                self.viewers.fetch_sub(1, Ordering::Relaxed);
                result?;
            }
            _ => write!(out, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?,
        }
        out.flush()
    }

    fn stream(&self, out: &mut TcpStream) -> std::io::Result<()> {
        write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        )?;
        let mut seq = 0;
        let mut fresh = false;
        loop {
            let wait = if fresh { REPEAT_AFTER } else { IDLE_RESEND };
            let Some((s, jpeg)) = self.next_frame(seq, wait) else {
                continue;
            };
            fresh = s != seq;
            seq = s;
            write!(
                out,
                "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                jpeg.len()
            )?;
            out.write_all(&jpeg)?;
            out.write_all(b"\r\n")?;
            out.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(addr: SocketAddr, path: &str, max: usize) -> Vec<u8> {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut buf = vec![0u8; max];
        let mut n = 0;
        while n < max {
            match s.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        buf.truncate(n);
        buf
    }

    fn request(addr: SocketAddr, raw: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn editor_api_guards_writes() {
        let dir = std::env::temp_dir().join(format!("slate-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let m = Mirror::start("127.0.0.1:0", Some(crate::editor::Editor::new(path.clone()))).unwrap();
        let port = m.addr.port();
        let body = r##"{"ops":[{"op":"set","path":["theme","accent"],"value":"#abcdef"}]}"##;
        let post = |host: &str, origin: Option<&str>, ctype: &str| {
            let origin = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
            request(
                m.addr,
                &format!(
                    "POST /api/ops HTTP/1.1\r\nHost: {host}\r\n{origin}Content-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            )
        };
        assert!(post("evil.example", None, "application/json").starts_with("HTTP/1.1 403"));
        assert!(post(&format!("127.0.0.1:{port}"), Some("http://evil.example"), "application/json").starts_with("HTTP/1.1 403"));
        assert!(post(&format!("127.0.0.1:{port}"), None, "text/plain").starts_with("HTTP/1.1 415"));
        assert!(!path.exists(), "rejected requests don't write");
        let ok = post(&format!("127.0.0.1:{port}"), Some(&format!("http://127.0.0.1:{port}")), "application/json");
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(std::fs::read_to_string(&path).unwrap().contains("#abcdef"));
        let page = request(m.addr, &format!("GET /config HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("<html"));
        let cat = request(m.addr, &format!("GET /api/catalog HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"));
        assert!(cat.contains("\"kinds\""));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn serves_page_frame_and_stream() {
        let m = Mirror::start("127.0.0.1:0", None).unwrap();
        assert!(!m.watching());

        let page = String::from_utf8(get(m.addr, "/", 4096)).unwrap();
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("/stream.mjpg"));
        assert!(get(m.addr, "/nope", 512).starts_with(b"HTTP/1.1 404"));

        let fake = vec![0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9];
        m.publish(fake.clone());
        let frame = get(m.addr, "/frame.jpg", 4096);
        assert!(frame.starts_with(b"HTTP/1.1 200"));
        assert!(frame.ends_with(&fake));

        let addr = m.addr;
        let reader = std::thread::spawn(move || get(addr, "/stream.mjpg", 600));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !m.watching() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(m.watching());
        for i in 0..20u8 {
            m.publish(vec![0xFF, 0xD8, i, 0xFF, 0xD9]);
            std::thread::sleep(Duration::from_millis(20));
        }
        let body = String::from_utf8_lossy(&reader.join().unwrap()).into_owned();
        assert!(body.contains("multipart/x-mixed-replace; boundary=frame"));
        assert!(body.matches("--frame").count() >= 2);
    }

    #[test]
    fn touches_stream_as_server_sent_events() {
        let m = Mirror::start("127.0.0.1:0", None).unwrap();
        let addr = m.addr;
        let reader = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(s, "GET /touches HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut body = Vec::new();
            let mut buf = [0u8; 256];
            while !String::from_utf8_lossy(&body).contains("data: up") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => body.extend_from_slice(&buf[..k]),
                }
            }
            body
        });
        std::thread::sleep(Duration::from_millis(200));
        m.touch(Some((0.25, 0.5)));
        std::thread::sleep(Duration::from_millis(50));
        m.touch(Some((0.25, 0.5)));
        m.touch(None);
        let body = String::from_utf8(reader.join().unwrap()).unwrap();
        assert!(body.starts_with("HTTP/1.1 200") && body.contains("text/event-stream"), "{body}");
        assert!(body.contains("data: 0.2500 0.5000\n\n"), "{body}");
        assert!(body.contains("data: up\n\n"), "{body}");
        assert_eq!(body.matches("data: 0.2500").count(), 1, "unchanged positions aren't resent");
    }

    #[test]
    fn stream_repeats_the_newest_frame_once_things_go_quiet() {
        let m = Mirror::start("127.0.0.1:0", None).unwrap();
        m.publish(vec![0xFF, 0xD8, 0xAA, 0xFF, 0xD9]);
        let addr = m.addr;
        let reader = std::thread::spawn(move || get(addr, "/stream.mjpg", 400));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !m.watching() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        let last = [0xFF, 0xD8, 0xBB, 0xFF, 0xD9];
        m.publish(last.to_vec());
        std::thread::sleep(Duration::from_millis(400));
        let body = reader.join().unwrap();
        let n = body.windows(last.len()).filter(|w| *w == last).count();
        assert!(n >= 2, "browsers only show a part once the next one starts, so the last frame has to go out twice (got {n})");
    }
}
