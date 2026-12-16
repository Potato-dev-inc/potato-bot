//! A tiny sliding-window rate limiter, keyed by a string. Time is passed in, so tests need no clock.

use std::collections::{HashMap, VecDeque};

use parking_lot::Mutex;

#[derive(Default)]
pub struct Limiter {
    hits: Mutex<HashMap<String, VecDeque<u64>>>,
}

impl Limiter {
    /// Counts one hit for `key` and says whether it is allowed: at most `limit` hits in the last `window_ms`.
    /// A refused hit is not counted, so a flood does not keep the window shut for longer than the window.
    pub fn allow(&self, key: &str, limit: usize, window_ms: u64, now_ms: u64) -> bool {
        self.hit(key, limit, window_ms, now_ms).is_ok()
    }

    /// Like `allow`, but a refusal says how many ms until a slot frees (for `Retry-After`).
    pub fn hit(&self, key: &str, limit: usize, window_ms: u64, now_ms: u64) -> Result<(), u64> {
        self.with_queue(key, window_ms, now_ms, |queue| match wait(queue, limit, window_ms, now_ms) {
            Some(ms) => Err(ms),
            None => {
                queue.push_back(now_ms);
                Ok(())
            }
        })
    }

    /// Takes back one hit counted at `at` (a hit that turned out not to count, like a right token).
    pub fn undo(&self, key: &str, at: u64) {
        if let Some(queue) = self.hits.lock().get_mut(key) {
            if let Some(i) = queue.iter().rposition(|t| *t == at) {
                queue.remove(i);
            }
        }
    }

    fn with_queue<T>(&self, key: &str, window_ms: u64, now_ms: u64, f: impl FnOnce(&mut VecDeque<u64>) -> T) -> T {
        let mut hits = self.hits.lock();
        if hits.len() > 4096 {
            hits.retain(|_, q| q.back().is_some_and(|t| now_ms.saturating_sub(*t) < window_ms));
        }
        let queue = hits.entry(key.to_string()).or_default();
        while queue.front().is_some_and(|t| now_ms.saturating_sub(*t) >= window_ms) {
            queue.pop_front();
        }
        f(queue)
    }
}

fn wait(queue: &VecDeque<u64>, limit: usize, window_ms: u64, now_ms: u64) -> Option<u64> {
    (queue.len() >= limit).then(|| queue.front().map_or(window_ms, |t| (t + window_ms).saturating_sub(now_ms)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_the_limit_then_refuses_until_the_window_moves() {
        let l = Limiter::default();
        for i in 0..3 {
            assert!(l.allow("k", 3, 1000, i), "hit {i}");
        }
        assert!(!l.allow("k", 3, 1000, 500));
        assert!(!l.allow("k", 3, 1000, 999));
        assert!(l.allow("k", 3, 1000, 1001), "the first hit left the window");
        assert!(l.allow("other", 3, 1000, 5), "keys are separate");
    }

    #[test]
    fn hit_says_how_long_to_wait_and_undo_takes_a_hit_back() {
        let l = Limiter::default();
        assert_eq!(l.hit("k", 2, 1000, 100), Ok(()));
        assert_eq!(l.hit("k", 2, 1000, 200), Ok(()));
        assert_eq!(l.hit("k", 2, 1000, 300), Err(800));
        l.undo("k", 200);
        assert_eq!(l.hit("k", 2, 1000, 300), Ok(()), "the undone hit freed its slot");
        assert_eq!(l.hit("k", 2, 1000, 300), Err(800));
    }
}
