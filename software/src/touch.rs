use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct P {
    pub x: f32,
    pub y: f32,
}

impl P {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: P) -> f32 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Down(P),
    Tap(P),
    LongPress(P),
    DragStart { start: P, pos: P },
    Drag { start: P, pos: P },
    DragEnd { start: P, pos: P },
    Swipe { start: P, dir: Dir },
}

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub slop: f32,
    pub long_press: Duration,
    pub swipe_min: f32,
    pub swipe_max_time: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            slop: 12.0,
            long_press: Duration::from_millis(500),
            swipe_min: 120.0,
            swipe_max_time: Duration::from_millis(450),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum State {
    Idle,
    Pressed { start: P, at: Instant, long_fired: bool },
    Dragging { start: P, at: Instant, last: P },
}

#[derive(Debug)]
pub struct Recognizer {
    tune: Tuning,
    state: State,
}

impl Recognizer {
    pub fn new(tune: Tuning) -> Self {
        Self {
            tune,
            state: State::Idle,
        }
    }

    pub fn touch(&mut self, p: Option<P>, now: Instant) -> Vec<Gesture> {
        let mut out = Vec::new();
        self.state = match (self.state, p) {
            (State::Idle, Some(p)) => {
                out.push(Gesture::Down(p));
                State::Pressed {
                    start: p,
                    at: now,
                    long_fired: false,
                }
            }
            (State::Idle, None) => State::Idle,
            (
                s @ State::Pressed {
                    start, at, long_fired,
                },
                Some(p),
            ) => {
                if p.dist(start) > self.tune.slop && !long_fired {
                    out.push(Gesture::DragStart { start, pos: p });
                    State::Dragging {
                        start,
                        at,
                        last: p,
                    }
                } else {
                    s
                }
            }
            (
                State::Pressed {
                    start, long_fired, ..
                },
                None,
            ) => {
                if !long_fired {
                    out.push(Gesture::Tap(start));
                }
                State::Idle
            }
            (State::Dragging { start, at, .. }, Some(p)) => {
                out.push(Gesture::Drag { start, pos: p });
                State::Dragging { start, at, last: p }
            }
            (State::Dragging { start, at, last }, None) => {
                out.push(Gesture::DragEnd { start, pos: last });
                if let Some(dir) = self.swipe(start, last, now.saturating_duration_since(at)) {
                    out.push(Gesture::Swipe { start, dir });
                }
                State::Idle
            }
        };
        out
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Gesture> {
        if let State::Pressed {
            start,
            at,
            long_fired: false,
        } = self.state
            && now.saturating_duration_since(at) >= self.tune.long_press
        {
            self.state = State::Pressed {
                start,
                at,
                long_fired: true,
            };
            return vec![Gesture::LongPress(start)];
        }
        Vec::new()
    }

    fn swipe(&self, start: P, end: P, took: Duration) -> Option<Dir> {
        if took > self.tune.swipe_max_time {
            return None;
        }
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        if dx.abs() >= dy.abs() * 2.0 && dx.abs() >= self.tune.swipe_min {
            Some(if dx < 0.0 { Dir::Left } else { Dir::Right })
        } else if dy.abs() >= dx.abs() * 2.0 && dy.abs() >= self.tune.swipe_min {
            Some(if dy < 0.0 { Dir::Up } else { Dir::Down })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn tap() {
        let t0 = Instant::now();
        let mut r = Recognizer::new(Tuning::default());
        assert_eq!(r.touch(Some(P::new(10.0, 10.0)), t0), [Gesture::Down(P::new(10.0, 10.0))]);
        assert!(r.touch(Some(P::new(14.0, 12.0)), at(t0, 50)).is_empty());
        assert!(r.tick(at(t0, 100)).is_empty());
        assert_eq!(r.touch(None, at(t0, 120)), [Gesture::Tap(P::new(10.0, 10.0))]);
    }

    #[test]
    fn long_press_fires_once_and_suppresses_tap() {
        let t0 = Instant::now();
        let mut r = Recognizer::new(Tuning::default());
        r.touch(Some(P::new(5.0, 5.0)), t0);
        assert!(r.tick(at(t0, 400)).is_empty());
        assert_eq!(r.tick(at(t0, 520)), [Gesture::LongPress(P::new(5.0, 5.0))]);
        assert!(r.tick(at(t0, 900)).is_empty());
        assert!(r.touch(Some(P::new(80.0, 5.0)), at(t0, 950)).is_empty());
        assert!(r.touch(None, at(t0, 1000)).is_empty());
    }

    #[test]
    fn slow_drag_is_not_a_swipe() {
        let t0 = Instant::now();
        let mut r = Recognizer::new(Tuning::default());
        let s = P::new(100.0, 100.0);
        r.touch(Some(s), t0);
        assert_eq!(
            r.touch(Some(P::new(130.0, 100.0)), at(t0, 50)),
            [Gesture::DragStart { start: s, pos: P::new(130.0, 100.0) }]
        );
        assert_eq!(
            r.touch(Some(P::new(400.0, 110.0)), at(t0, 600)),
            [Gesture::Drag { start: s, pos: P::new(400.0, 110.0) }]
        );
        assert_eq!(
            r.touch(None, at(t0, 700)),
            [Gesture::DragEnd { start: s, pos: P::new(400.0, 110.0) }]
        );
    }

    #[test]
    fn quick_flicks_are_swipes() {
        let t0 = Instant::now();
        for (end, dir) in [
            (P::new(-100.0, 210.0), Dir::Left),
            (P::new(500.0, 190.0), Dir::Right),
            (P::new(210.0, -50.0), Dir::Up),
            (P::new(190.0, 500.0), Dir::Down),
        ] {
            let mut r = Recognizer::new(Tuning::default());
            let s = P::new(200.0, 200.0);
            r.touch(Some(s), t0);
            r.touch(Some(end), at(t0, 80));
            let g = r.touch(None, at(t0, 150));
            assert_eq!(g.last(), Some(&Gesture::Swipe { start: s, dir }), "{dir:?}");
        }
    }

    #[test]
    fn diagonal_flick_is_not_a_swipe() {
        let t0 = Instant::now();
        let mut r = Recognizer::new(Tuning::default());
        r.touch(Some(P::new(0.0, 0.0)), t0);
        r.touch(Some(P::new(200.0, 180.0)), at(t0, 50));
        let g = r.touch(None, at(t0, 100));
        assert!(!g.iter().any(|g| matches!(g, Gesture::Swipe { .. })));
    }
}
