//! Frame-time statistics for `--frames <n>` (slice spec section 3.7) and the count of what
//! a frame draws.

/// Summary of frame times, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStats {
    pub average: f64,
    pub median: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

/// Computes average, median, p95 and p99 (nearest-rank) of `frame_ms`.
/// Returns `None` for an empty slice.
pub fn frame_stats(frame_ms: &[f64]) -> Option<FrameStats> {
    if frame_ms.is_empty() {
        return None;
    }
    let mut sorted = frame_ms.to_vec();
    sorted.sort_by(f64::total_cmp);
    let average = sorted.iter().sum::<f64>() / sorted.len() as f64;
    let len = sorted.len();
    let median = if len % 2 == 1 {
        sorted[len / 2]
    } else {
        (sorted[len / 2 - 1] + sorted[len / 2]) / 2.0
    };
    Some(FrameStats {
        average,
        median,
        p95: nearest_rank(&sorted, 95.0),
        p99: nearest_rank(&sorted, 99.0),
        max: sorted[len - 1],
    })
}

/// Frames at the start of a `--frames` run that the second line of statistics leaves out.
pub const WARM_UP_FRAMES: usize = 30;

/// The frame times after the warm-up; `None` if there are none.
pub fn after_warm_up(frame_ms: &[f64]) -> Option<&[f64]> {
    frame_ms
        .get(WARM_UP_FRAMES..)
        .filter(|rest| !rest.is_empty())
}

/// Nearest-rank percentile of an ascending, non-empty slice.
fn nearest_rank(sorted: &[f64], percent: f64) -> f64 {
    let rank = ((percent / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Draw calls and triangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCount {
    pub draws: u64,
    pub triangles: u64,
}

impl DrawCount {
    /// Counts one draw call of `triangles` triangles for each of `instances` instances.
    pub fn draw(&mut self, triangles: u32, instances: u32) {
        self.draws += 1;
        self.triangles += u64::from(triangles) * u64::from(instances);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_none() {
        assert_eq!(frame_stats(&[]), None);
    }

    #[test]
    fn one_to_hundred() {
        let values: Vec<f64> = (1..=100).map(f64::from).collect();
        let stats = frame_stats(&values).expect("non-empty");
        assert_eq!(stats.average, 50.5);
        assert_eq!(stats.median, 50.5);
        assert_eq!(stats.p95, 95.0);
        assert_eq!(stats.p99, 99.0);
        assert_eq!(stats.max, 100.0);
    }

    #[test]
    fn warm_up_is_left_out() {
        let values: Vec<f64> = (0..32).map(f64::from).collect();
        assert_eq!(after_warm_up(&values), Some(&[30.0, 31.0][..]));
        assert_eq!(after_warm_up(&values[..30]), None);
        assert_eq!(after_warm_up(&values[..3]), None);
    }

    #[test]
    fn single_value() {
        let stats = frame_stats(&[4.0]).expect("non-empty");
        assert_eq!(
            (stats.average, stats.median, stats.p95, stats.p99),
            (4.0, 4.0, 4.0, 4.0)
        );
    }
}
