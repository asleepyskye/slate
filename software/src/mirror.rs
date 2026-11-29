use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const PAGE: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>slate</title>
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>
html,body{margin:0;height:100%;background:#000;overflow:hidden}
img{width:100vw;height:100vh;object-fit:contain;display:block;cursor:pointer}
</style></head>
<body><img src="/stream.mjpg" alt="slate" onclick="document.documentElement.requestFullscreen()"></body></html>
"#;

#[derive(Default)]
struct Latest {
    seq: u64,
    jpeg: Option<Arc<Vec<u8>>>,
}

#[derive(Clone)]
pub struct Mirror {
    latest: Arc<(Mutex<Latest>, Condvar)>,
    viewers: Arc<AtomicUsize>,
    pub addr: SocketAddr,
}

impl Mirror {
    pub fn start(addr: &str) -> anyhow::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let m = Mirror {
            latest: Arc::default(),
            viewers: Arc::default(),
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

    fn next_frame(&self, after: u64) -> Option<(u64, Arc<Vec<u8>>)> {
        let (lock, cv) = &*self.latest;
        let l = lock.lock().unwrap();
        let (l, _) = cv
            .wait_timeout_while(l, Duration::from_secs(2), |l| l.seq <= after)
            .unwrap();
        l.jpeg.clone().map(|j| (l.seq, j))
    }

    fn serve(&self, conn: TcpStream) -> std::io::Result<()> {
        conn.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut reader = BufReader::new(conn.try_clone()?);
        let mut request = String::new();
        reader.read_line(&mut request)?;
        let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
        let mut out = conn;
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
                let frame = self.next_frame(0);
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
        loop {
            let Some((s, jpeg)) = self.next_frame(seq) else {
                continue;
            };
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

    #[test]
    fn serves_page_frame_and_stream() {
        let m = Mirror::start("127.0.0.1:0").unwrap();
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
}
