use sysstats::{Config, SysStats};

fn bytes(b: f64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut v = b;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1}{}", UNITS[i])
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let top = std::env::args().any(|a| a == "--top");
    let stats = SysStats::spawn(Config::default())?;
    stats.set_top_processes(top);
    let mut rx = stats.subscribe();
    loop {
        rx.changed().await?;
        let s = rx.borrow_and_update().clone();
        let l = &s.latest;
        let mut line = format!(
            "cpu {:5.1}% ({} cores, {} MHz)  mem {}/{}  swap {}/{}  load {:.2} {:.2} {:.2}",
            l.cpu.total,
            l.cpu.cores.len(),
            l.cpu.freq_mhz,
            bytes(l.mem.used as f64),
            bytes(l.mem.total as f64),
            bytes(l.mem.swap_used as f64),
            bytes(l.mem.swap_total as f64),
            l.load[0],
            l.load[1],
            l.load[2],
        );
        for g in &l.gpus {
            line += &format!(
                "  {} {:?}% vram {}/{} {:?}°C {:?}W",
                g.card,
                g.busy,
                bytes(g.vram_used.unwrap_or(0) as f64),
                bytes(g.vram_total.unwrap_or(0) as f64),
                g.temp,
                g.watts,
            );
        }
        println!("{line}");
        let net: Vec<_> = l
            .net
            .iter()
            .map(|n| format!("{} ↓{}/s ↑{}/s", n.iface, bytes(n.rx), bytes(n.tx)))
            .collect();
        let disks: Vec<_> = l
            .disks
            .iter()
            .map(|d| format!("{} r{}/s w{}/s", d.device, bytes(d.read), bytes(d.write)))
            .collect();
        let temps: Vec<_> = l
            .temps
            .iter()
            .map(|t| format!("{} {:.0}°C", t.label, t.celsius))
            .collect();
        println!("  net: {}", net.join(", "));
        println!("  disk: {}", disks.join(", "));
        println!("  temps: {}", temps.join(", "));
        for p in &l.top {
            println!("  {:>7} {:5.1}% {:>8} {}", p.pid, p.cpu, bytes(p.mem as f64), p.name);
        }
        println!("  history: {} samples, cpu peak {:.1}%", s.history.cpu.len(), s.history.cpu.max());
    }
}
