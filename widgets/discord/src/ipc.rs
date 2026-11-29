use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const HANDSHAKE: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
pub const PONG: u32 = 4;

const MAX_FRAME: usize = 1 << 20;

pub fn encode(op: u32, payload: &Value) -> Vec<u8> {
    let body = payload.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub async fn read_frame<R: AsyncReadExt + Unpin>(r: &mut R) -> anyhow::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).await?;
    let op = u32::from_le_bytes(head[..4].try_into().unwrap());
    let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
    anyhow::ensure!(len <= MAX_FRAME, "discord frame of {len} bytes is too big");
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok((op, serde_json::from_slice(&body)?))
}

pub async fn write_frame<W: AsyncWriteExt + Unpin>(w: &mut W, op: u32, payload: &Value) -> anyhow::Result<()> {
    w.write_all(&encode(op, payload)).await?;
    w.flush().await?;
    Ok(())
}

pub fn socket_candidates(runtime: Option<&Path>) -> Vec<PathBuf> {
    let base = runtime
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from))
        .or_else(|| std::env::var_os("TMPDIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dirs = [
        base.clone(),
        base.join("app/com.discordapp.Discord"),
        base.join("snap.discord"),
    ];
    dirs.iter()
        .flat_map(|d| (0..10).map(move |i| d.join(format!("discord-ipc-{i}"))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn frames_round_trip() {
        let v = json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } });
        let bytes = encode(FRAME, &v);
        assert_eq!(&bytes[..4], &1u32.to_le_bytes());
        let mut r = &bytes[..];
        let (op, back) = read_frame(&mut r).await.unwrap();
        assert_eq!((op, back), (FRAME, v));
    }

    #[tokio::test]
    async fn rejects_huge_frames() {
        let mut bytes = FRAME.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(64u32 << 20).to_le_bytes());
        let mut r = &bytes[..];
        assert!(read_frame(&mut r).await.is_err());
    }

    #[test]
    fn socket_paths_cover_flatpak_and_snap() {
        let c = socket_candidates(Some(Path::new("/run/user/1000")));
        assert_eq!(c[0], PathBuf::from("/run/user/1000/discord-ipc-0"));
        assert!(c.contains(&PathBuf::from("/run/user/1000/app/com.discordapp.Discord/discord-ipc-0")));
        assert!(c.contains(&PathBuf::from("/run/user/1000/snap.discord/discord-ipc-9")));
        assert_eq!(c.len(), 30);
    }
}
