use std::collections::HashSet;
use std::path::Path;

const SECTOR: u64 = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskCounters {
    pub name: String,
    pub read_bytes: u64,
    pub written_bytes: u64,
}

pub fn parse_diskstats(text: &str) -> Vec<DiskCounters> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            Some(DiskCounters {
                name: f[2].to_owned(),
                read_bytes: f[5].parse::<u64>().ok()? * SECTOR,
                written_bytes: f[9].parse::<u64>().ok()? * SECTOR,
            })
        })
        .collect()
}

pub fn whole_disks(sys_block: &Path) -> HashSet<String> {
    std::fs::read_dir(sys_block)
        .map(|rd| {
            rd.filter_map(|e| e.ok()?.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISKSTATS: &str = "\
 259       0 nvme0n1 812345 1234 98765432 123456 456789 2345 24681357 234567 0 345678 456789 0 0 0 0 12345 6789
 259       1 nvme0n1p1 1234 0 56789 1234 2 0 16 3 0 1500 1237 0 0 0 0 0 0
 259       2 nvme0n1p2 811000 1234 98700000 122000 456787 2345 24681341 234564 0 344000 455000 0 0 0 0 0 0
   7       0 loop0 100 0 2000 10 0 0 0 0 0 50 10 0 0 0 0 0 0
 254       0 dm-0 810000 0 98600000 125000 459000 0 24681000 240000 0 350000 365000 0 0 0 0 0 0
garbage line
";

    #[test]
    fn parses_sectors_to_bytes() {
        let d = parse_diskstats(DISKSTATS);
        assert_eq!(d.len(), 5);
        assert_eq!(
            d[0],
            DiskCounters {
                name: "nvme0n1".into(),
                read_bytes: 98765432 * 512,
                written_bytes: 24681357 * 512,
            }
        );
        assert_eq!(d[3].name, "loop0");
    }

    #[test]
    fn lists_whole_disks() {
        let dir = std::env::temp_dir().join(format!("sysstats-block-{}", std::process::id()));
        for d in ["nvme0n1", "loop0", "dm-0"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let disks = whole_disks(&dir);
        assert!(disks.contains("nvme0n1") && disks.contains("dm-0"));
        assert!(!disks.contains("nvme0n1p1"));
        std::fs::remove_dir_all(dir).unwrap();
        assert!(whole_disks(Path::new("/does/not/exist")).is_empty());
    }
}
