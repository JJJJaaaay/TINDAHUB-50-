use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};

pub struct RateLimiter {
    windows: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Default for RateLimiter {
    fn default() -> Self { Self::new() }
}

impl RateLimiter {
    pub fn new() -> Self { RateLimiter { windows: Mutex::new(HashMap::new()) } }

    /// Fixed one-minute window. Returns false when the caller is over the limit.
    pub fn allow(&self, key: &str, limit: u32) -> bool {
        let mut map = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if map.len() > 50_000 {
            map.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
        }
        let entry = map.entry(key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(60) {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= limit
    }
}
