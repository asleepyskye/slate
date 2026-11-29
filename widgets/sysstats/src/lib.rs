pub mod disk;
pub mod gpu;
pub mod rate;

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sysinfo::{Components, Networks, ProcessesToUpdate, System};
use tokio::sync::watch;

pub use gpu::Gpu;
use gpu::AmdGpu;
pub use rate::Ring;
use rate::Counters;

const TOP: usize = 5;

#[derive(Clone, Debug)]
pub struct Config {
    pub interval: Duration,
    pub history: usize,
    pub net_ignore: Vec<String>,
    pub disk_ignore: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(1),
            history: 120,
            net_ignore: ["lo", "veth", "docker", "br-", "virbr", "vnet"]
                .map(String::from)
                .to_vec(),
            disk_ignore: ["loop", "ram", "zram", "sr", "fd", "dm-", "md"]
                .map(String::from)
                .to_vec(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cpu {
    pub total: f32,
    pub cores: Vec<f32>,
    pub freq_mhz: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mem {
    pub used: u64,
    pub total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Temp {
    pub label: String,
    pub celsius: f32,
    pub critical: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetRate {
    pub iface: String,
    pub rx: f64,
    pub tx: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiskRate {
    pub device: String,
    pub read: f64,
    pub write: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub mem: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub at: Instant,
    pub cpu: Cpu,
    pub mem: Mem,
    pub load: [f64; 3],
    pub gpus: Vec<Gpu>,
    pub temps: Vec<Temp>,
    pub net: Vec<NetRate>,
    pub disks: Vec<DiskRate>,
    pub top: Vec<Proc>,
}

impl Snapshot {
    pub fn net_total(&self) -> (f64, f64) {
        self.net
            .iter()
            .fold((0.0, 0.0), |(rx, tx), n| (rx + n.rx, tx + n.tx))
    }
    pub fn disk_total(&self) -> (f64, f64) {
        self.disks
            .iter()
            .fold((0.0, 0.0), |(r, w), d| (r + d.read, w + d.write))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub cpu: Ring,
    pub mem: Ring,
    pub gpu: Ring,
    pub net_rx: Ring,
    pub net_tx: Ring,
    pub disk_read: Ring,
    pub disk_write: Ring,
}

impl History {
    fn new(cap: usize) -> Self {
        Self {
            cpu: Ring::new(cap),
            mem: Ring::new(cap),
            gpu: Ring::new(cap),
            net_rx: Ring::new(cap),
            net_tx: Ring::new(cap),
            disk_read: Ring::new(cap),
            disk_write: Ring::new(cap),
        }
    }

    fn push(&mut self, s: &Snapshot) {
        self.cpu.push(s.cpu.total);
        self.mem.push(if s.mem.total == 0 {
            0.0
        } else {
            (s.mem.used as f64 / s.mem.total as f64 * 100.0) as f32
        });
        self.gpu
            .push(s.gpus.first().and_then(|g| g.busy).unwrap_or(0.0));
        let (rx, tx) = s.net_total();
        self.net_rx.push(rx as f32);
        self.net_tx.push(tx as f32);
        let (r, w) = s.disk_total();
        self.disk_read.push(r as f32);
        self.disk_write.push(w as f32);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub latest: Snapshot,
    pub history: History,
}

pub fn process_name(raw: &str) -> String {
    raw.strip_prefix('.')
        .and_then(|name| name.rsplit_once('-'))
        .filter(|(base, suffix)| !base.is_empty() && !suffix.is_empty() && "wrapped".starts_with(suffix))
        .map(|(base, _)| base.to_owned())
        .unwrap_or_else(|| raw.to_owned())
}

pub fn ignored(name: &str, prefixes: &[String]) -> bool {
    prefixes.iter().any(|p| name.starts_with(p.as_str()))
}

struct Sampler {
    cfg: Config,
    sys: System,
    nets: Networks,
    comps: Components,
    gpus: Vec<AmdGpu>,
    disks: HashSet<String>,
    net_ctr: Counters,
    disk_ctr: Counters,
    history: History,
}

impl Sampler {
    fn new(cfg: Config) -> anyhow::Result<Self> {
        let mut sys = System::new()?;
        sys.refresh_cpu_usage();
        Ok(Self {
            history: History::new(cfg.history),
            disks: disk::whole_disks(Path::new("/sys/block"))
                .into_iter()
                .filter(|d| !ignored(d, &cfg.disk_ignore))
                .collect(),
            gpus: AmdGpu::find(Path::new("/sys/class/drm")),
            nets: Networks::new_with_refreshed_list()?,
            comps: Components::new_with_refreshed_list()?,
            sys,
            cfg,
            net_ctr: Counters::default(),
            disk_ctr: Counters::default(),
        })
    }

    fn sample(&mut self, top: bool) -> Stats {
        let at = Instant::now();
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.nets.refresh(true);
        self.comps.refresh(false);

        let cores: Vec<f32> = self.sys.cpus().iter().map(|c| c.usage()).collect();
        let freq_mhz = match self.sys.cpus().len() as u64 {
            0 => 0,
            n => self.sys.cpus().iter().map(|c| c.frequency()).sum::<u64>() / n,
        };
        let load = System::load_average()
            .map(|l| [l.one, l.five, l.fifteen])
            .unwrap_or_default();

        let mut temps: Vec<Temp> = self
            .comps
            .iter()
            .filter_map(|c| {
                Some(Temp {
                    label: c.label().to_owned(),
                    celsius: c.temperature().filter(|t| t.is_finite())?,
                    critical: c.critical().filter(|t| t.is_finite()),
                })
            })
            .collect();
        temps.sort_by(|a, b| a.label.cmp(&b.label));

        let net = self
            .net_ctr
            .update(
                self.nets
                    .iter()
                    .filter(|(name, _)| !ignored(&name.to_string_lossy(), &self.cfg.net_ignore))
                    .map(|(name, d)| (name.to_string_lossy().into_owned(), d.total_received(), d.total_transmitted())),
                at,
            )
            .into_iter()
            .map(|(iface, rx, tx)| NetRate { iface, rx, tx })
            .collect();

        let disks = std::fs::read_to_string("/proc/diskstats")
            .map(|t| disk::parse_diskstats(&t))
            .unwrap_or_default()
            .into_iter()
            .filter(|d| self.disks.contains(&d.name))
            .map(|d| (d.name, d.read_bytes, d.written_bytes));
        let disks = self
            .disk_ctr
            .update(disks, at)
            .into_iter()
            .map(|(device, read, write)| DiskRate {
                device,
                read,
                write,
            })
            .collect();

        let top = if top {
            self.sys.refresh_processes(ProcessesToUpdate::All, true);
            let mut procs: Vec<Proc> = self
                .sys
                .processes()
                .values()
                .map(|p| Proc {
                    pid: p.pid().as_u32(),
                    name: process_name(&p.name().to_string_lossy()),
                    cpu: p.cpu_usage(),
                    mem: p.memory(),
                })
                .collect();
            procs.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
            procs.truncate(TOP);
            procs
        } else {
            Vec::new()
        };

        let latest = Snapshot {
            at,
            cpu: Cpu {
                total: self.sys.global_cpu_usage(),
                cores,
                freq_mhz,
            },
            mem: Mem {
                used: self.sys.used_memory(),
                total: self.sys.total_memory(),
                swap_used: self.sys.used_swap(),
                swap_total: self.sys.total_swap(),
            },
            load,
            gpus: self.gpus.iter().map(AmdGpu::read).collect(),
            temps,
            net,
            disks,
            top,
        };
        self.history.push(&latest);
        Stats {
            latest,
            history: self.history.clone(),
        }
    }
}

struct Control {
    interval_ms: AtomicU64,
    top: AtomicBool,
}

#[derive(Clone)]
pub struct SysStats {
    rx: watch::Receiver<Arc<Stats>>,
    ctl: Arc<Control>,
}

impl SysStats {
    pub fn spawn(cfg: Config) -> anyhow::Result<Self> {
        let ctl = Arc::new(Control {
            interval_ms: AtomicU64::new(cfg.interval.as_millis() as u64),
            top: AtomicBool::new(false),
        });
        let mut sampler = Sampler::new(cfg)?;
        let (tx, rx) = watch::channel(Arc::new(sampler.sample(false)));
        let thread_ctl = ctl.clone();
        std::thread::Builder::new()
            .name("sysstats".into())
            .spawn(move || {
                loop {
                    let ms = thread_ctl.interval_ms.load(Ordering::Relaxed);
                    let min = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.as_millis() as u64;
                    std::thread::sleep(Duration::from_millis(ms.max(min)));
                    let stats = sampler.sample(thread_ctl.top.load(Ordering::Relaxed));
                    if tx.send(Arc::new(stats)).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self { rx, ctl })
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Stats>> {
        self.rx.clone()
    }

    pub fn latest(&self) -> Arc<Stats> {
        self.rx.borrow().clone()
    }

    pub fn set_interval(&self, d: Duration) {
        self.ctl
            .interval_ms
            .store(d.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn set_top_processes(&self, on: bool) {
        self.ctl.top.store(on, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filters() {
        let c = Config::default();
        for n in ["lo", "veth12ab", "docker0", "br-1234", "virbr0"] {
            assert!(ignored(n, &c.net_ignore), "{n}");
        }
        for n in ["wlan0", "enp5s0", "tailscale0", "wg0"] {
            assert!(!ignored(n, &c.net_ignore), "{n}");
        }
        for n in ["loop0", "zram0", "dm-0", "sr0", "ram1"] {
            assert!(ignored(n, &c.disk_ignore), "{n}");
        }
        for n in ["nvme0n1", "sda", "mmcblk0"] {
            assert!(!ignored(n, &c.disk_ignore), "{n}");
        }
    }

    #[test]
    fn unwraps_nix_wrapper_names() {
        assert_eq!(process_name(".claude-wrapped"), "claude");
        assert_eq!(process_name(".tailscaled-wra"), "tailscaled");
        assert_eq!(process_name(".noctalia-wrapp"), "noctalia");
        assert_eq!(process_name("firefox"), "firefox");
        assert_eq!(process_name("my-wrapper"), "my-wrapper");
        assert_eq!(process_name(".hidden"), ".hidden");
    }

    #[test]
    fn history_tracks_percentages_and_totals() {
        let mut h = History::new(4);
        let snap = Snapshot {
            at: Instant::now(),
            cpu: Cpu {
                total: 25.0,
                ..Cpu::default()
            },
            mem: Mem {
                used: 1,
                total: 4,
                ..Mem::default()
            },
            load: [0.0; 3],
            gpus: Vec::new(),
            temps: Vec::new(),
            net: vec![
                NetRate {
                    iface: "a".into(),
                    rx: 100.0,
                    tx: 1.0,
                },
                NetRate {
                    iface: "b".into(),
                    rx: 50.0,
                    tx: 2.0,
                },
            ],
            disks: Vec::new(),
            top: Vec::new(),
        };
        h.push(&snap);
        assert_eq!(h.cpu.last(), Some(25.0));
        assert_eq!(h.mem.last(), Some(25.0));
        assert_eq!(h.gpu.last(), Some(0.0));
        assert_eq!(h.net_rx.last(), Some(150.0));
        assert_eq!(h.net_tx.last(), Some(3.0));
    }

    #[test]
    fn samples_this_machine() {
        let mut s = Sampler::new(Config::default()).unwrap();
        s.sample(false);
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(50));
        let stats = s.sample(true);
        let l = &stats.latest;
        assert!(!l.cpu.cores.is_empty());
        assert!((0.0..=100.0).contains(&l.cpu.total));
        assert!(l.mem.total > 0 && l.mem.used <= l.mem.total);
        assert!(!l.top.is_empty());
        assert_eq!(stats.history.cpu.len(), 2);
    }
}
