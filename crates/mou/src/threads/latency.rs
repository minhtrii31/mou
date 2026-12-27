//! How long mou keeps an event waiting.

use mou_core::types::Ns;

const BUCKETS: usize = 4000;

/// Counts events per microsecond. Adding one is a few instructions and needs no memory.
pub struct Latency {
    counts: Box<[u32; BUCKETS]>,
    count: u64,
    max: Ns,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub count: u64,
    /// In µs.
    pub p50: f64,
    pub p99: f64,
    pub max: f64,
    /// How often macOS switched a tap off because mou was too slow.
    pub interruptions: u32,
}

impl Default for Latency {
    fn default() -> Self {
        Self { counts: Box::new([0; BUCKETS]), count: 0, max: 0 }
    }
}

impl Latency {
    pub fn add(&mut self, t: Ns) {
        self.counts[((t / 1000) as usize).min(BUCKETS - 1)] += 1;
        self.count += 1;
        self.max = self.max.max(t);
    }

    pub fn summary(&self) -> Summary {
        let quantile = |q: f64| {
            let wanted = (self.count as f64 * q).ceil() as u64;
            let mut seen = 0;
            for (i, c) in self.counts.iter().enumerate() {
                seen += u64::from(*c);
                if seen >= wanted && seen > 0 {
                    // The upper end of the bucket, to never look better than it is.
                    return (i + 1) as f64;
                }
            }
            0.0
        };
        let max = self.max as f64 / 1000.0;
        Summary { count: self.count, p50: quantile(0.5), p99: quantile(0.99), max, interruptions: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_are_upper_bounds() {
        let mut l = Latency::default();
        assert_eq!(l.summary(), Summary::default());
        for us in 1..=100 {
            l.add(us * 1000 + 500);
        }
        l.add(50_000_000);
        let s = l.summary();
        assert_eq!((s.count, s.p50, s.p99, s.max), (101, 52.0, 101.0, 50_000.0));
    }
}
