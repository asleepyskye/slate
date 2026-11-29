use std::collections::{HashMap, VecDeque};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default)]
pub struct Counter {
    last: Option<(u64, Instant)>,
}

impl Counter {
    pub fn update(&mut self, value: u64, at: Instant) -> Option<f64> {
        let rate = match self.last {
            Some((prev, t)) if value >= prev => {
                let dt = at.saturating_duration_since(t).as_secs_f64();
                (dt > 0.0).then(|| (value - prev) as f64 / dt)
            }
            _ => None,
        };
        self.last = Some((value, at));
        rate
    }
}

#[derive(Debug, Default)]
pub struct Counters {
    map: HashMap<String, [Counter; 2]>,
}

impl Counters {
    pub fn update(
        &mut self,
        samples: impl IntoIterator<Item = (String, u64, u64)>,
        at: Instant,
    ) -> Vec<(String, f64, f64)> {
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        for (name, a, b) in samples {
            let mut c = self.map.remove(&name).unwrap_or_default();
            if let (Some(ra), Some(rb)) = (c[0].update(a, at), c[1].update(b, at)) {
                out.push((name.clone(), ra, rb));
            }
            seen.insert(name, c);
        }
        self.map = seen;
        out.sort_by(|x, y| x.0.cmp(&y.0));
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    cap: usize,
    data: VecDeque<f32>,
}

impl Ring {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            data: VecDeque::with_capacity(cap.max(1)),
        }
    }
    pub fn push(&mut self, v: f32) {
        if self.data.len() == self.cap {
            self.data.pop_front();
        }
        self.data.push_back(v);
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = f32> + '_ {
        self.data.iter().copied()
    }
    pub fn last(&self) -> Option<f32> {
        self.data.back().copied()
    }
    pub fn max(&self) -> f32 {
        self.data.iter().copied().fold(0.0, f32::max)
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn capacity(&self) -> usize {
        self.cap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn counter_rates_use_real_elapsed_time() {
        let t0 = Instant::now();
        let mut c = Counter::default();
        assert_eq!(c.update(1000, t0), None);
        assert_eq!(c.update(3000, t0 + Duration::from_millis(500)), Some(4000.0));
        assert_eq!(c.update(3000, t0 + Duration::from_millis(1500)), Some(0.0));
    }

    #[test]
    fn counter_skips_resets_and_zero_intervals() {
        let t0 = Instant::now();
        let mut c = Counter::default();
        c.update(5000, t0);
        assert_eq!(c.update(100, t0 + Duration::from_secs(1)), None);
        assert_eq!(c.update(1100, t0 + Duration::from_secs(2)), Some(1000.0));
        assert_eq!(c.update(2000, t0 + Duration::from_secs(2)), None);
    }

    #[test]
    fn counters_track_keys_and_forget_missing_ones() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(1);
        let t2 = t0 + Duration::from_secs(2);
        let mut c = Counters::default();
        assert!(c.update([("eth0".into(), 0, 0), ("wlan0".into(), 10, 10)], t0).is_empty());
        let r = c.update([("wlan0".into(), 110, 30), ("eth0".into(), 50, 0)], t1);
        assert_eq!(r, [("eth0".into(), 50.0, 0.0), ("wlan0".into(), 100.0, 20.0)]);
        c.update([("wlan0".into(), 200, 40)], t2);
        assert!(c.update([("eth0".into(), 60, 0)], t2 + Duration::from_secs(1)).is_empty());
    }

    #[test]
    fn ring_drops_oldest() {
        let mut r = Ring::new(3);
        for v in [1.0, 5.0, 2.0, 3.0] {
            r.push(v);
        }
        assert_eq!(r.iter().collect::<Vec<_>>(), [5.0, 2.0, 3.0]);
        assert_eq!(r.last(), Some(3.0));
        assert_eq!(r.max(), 5.0);
        assert_eq!(r.len(), 3);
    }
}
