use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub card: String,
    pub busy: Option<f32>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub temp: Option<f32>,
    pub watts: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct AmdGpu {
    card: String,
    device: PathBuf,
    hwmon: Option<PathBuf>,
}

fn read_num(p: &Path) -> Option<f64> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn is_card(name: &str) -> bool {
    name.strip_prefix("card")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl AmdGpu {
    pub fn find(drm: &Path) -> Vec<AmdGpu> {
        let Ok(rd) = std::fs::read_dir(drm) else {
            return Vec::new();
        };
        let mut out: Vec<AmdGpu> = rd
            .filter_map(|e| {
                let name = e.ok()?.file_name().into_string().ok()?;
                if !is_card(&name) {
                    return None;
                }
                let device = drm.join(&name).join("device");
                if !device.join("gpu_busy_percent").exists() {
                    return None;
                }
                let hwmon = std::fs::read_dir(device.join("hwmon"))
                    .ok()
                    .and_then(|mut rd| rd.find_map(|e| Some(e.ok()?.path())));
                Some(AmdGpu {
                    card: name,
                    device,
                    hwmon,
                })
            })
            .collect();
        out.sort_by(|a, b| a.card.cmp(&b.card));
        out
    }

    pub fn read(&self) -> Gpu {
        let dev = |f: &str| read_num(&self.device.join(f));
        let hw = |f: &str| self.hwmon.as_ref().and_then(|h| read_num(&h.join(f)));
        Gpu {
            card: self.card.clone(),
            busy: dev("gpu_busy_percent").map(|v| v as f32),
            vram_used: dev("mem_info_vram_used").map(|v| v as u64),
            vram_total: dev("mem_info_vram_total").map(|v| v as u64),
            temp: hw("temp1_input").map(|v| (v / 1000.0) as f32),
            watts: hw("power1_average")
                .or_else(|| hw("power1_input"))
                .map(|v| (v / 1_000_000.0) as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn reads_amdgpu_sysfs() {
        let drm = std::env::temp_dir().join(format!("sysstats-drm-{}", std::process::id()));
        let dev = drm.join("card1/device");
        write(&dev.join("gpu_busy_percent"), "37\n");
        write(&dev.join("mem_info_vram_used"), "1073741824\n");
        write(&dev.join("mem_info_vram_total"), "4294967296\n");
        write(&dev.join("hwmon/hwmon5/temp1_input"), "52000\n");
        write(&dev.join("hwmon/hwmon5/power1_input"), "15250000\n");
        write(&drm.join("card0/device/vendor"), "0x8086\n");
        std::fs::create_dir_all(drm.join("card1-eDP-1")).unwrap();
        std::fs::create_dir_all(drm.join("renderD128")).unwrap();

        let gpus = AmdGpu::find(&drm);
        assert_eq!(gpus.len(), 1);
        let g = gpus[0].read();
        assert_eq!(
            g,
            Gpu {
                card: "card1".into(),
                busy: Some(37.0),
                vram_used: Some(1 << 30),
                vram_total: Some(4 << 30),
                temp: Some(52.0),
                watts: Some(15.25),
            }
        );
        std::fs::remove_dir_all(drm).unwrap();
    }

    #[test]
    fn card_names() {
        assert!(is_card("card0") && is_card("card12"));
        assert!(!is_card("card") && !is_card("card1-eDP-1") && !is_card("renderD128"));
    }
}
