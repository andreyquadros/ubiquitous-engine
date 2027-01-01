//! When an encoder that is closing a file will never end.

use std::time::Duration;

/// How often it is looked at.
pub const TICK: Duration = Duration::from_millis(50);
/// For the encoder that comes with Windows: it uses the processor, and a large picture takes it a while.
const SLOW: Duration = Duration::from_secs(90);
/// With every picture encoded only the index is left. That of a long video may take long, and shows no progress.
const INDEX: Duration = Duration::from_secs(600);

/// Pictures that are still to be encoded, and those that were.
pub type Progress = Option<(u64, u64)>;

pub struct Watch {
    patience: Duration,
    seen: Progress,
    still: Duration,
}
impl Watch {
    pub fn new(patience: Duration, software: bool) -> Self {
        Self {
            patience: if software { patience.max(SLOW) } else { patience },
            seen: None,
            still: Duration::ZERO,
        }
    }
    /// Called at every `TICK`. Time is counted in them and not by the clock: a computer that slept for an hour did
    /// not wait for an hour.
    pub fn is_stuck(&mut self, now: Progress) -> bool {
        if now != self.seen {
            (self.seen, self.still) = (now, Duration::ZERO);
        }
        self.still += TICK;
        let owes = now.is_some_and(|n| n.0 > 0);
        self.still > if owes { self.patience } else { INDEX }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds until it gives up, when it sees these one after the other and then the last one for ever.
    fn gives_up(mut w: Watch, seen: &[Progress]) -> u64 {
        let last = seen.last().copied().flatten();
        let all = seen.iter().copied().chain(std::iter::repeat(last));
        let ticks = all.take(1_000_000).position(|now| w.is_stuck(now)).unwrap();
        ticks as u64 * TICK.as_millis() as u64 / 1000
    }

    #[test]
    fn an_encoder_that_stops_is_not_waited_for_without_end() {
        let ten = Duration::from_secs(10);
        assert_eq!(gives_up(Watch::new(ten, false), &[Some((5, 85))]), 10);
        // The one that comes with Windows too, which is slower.
        assert_eq!(gives_up(Watch::new(ten, true), &[Some((5, 85))]), 90);
        assert_eq!(gives_up(Watch::new(ten * 60, true), &[Some((5, 85))]), 600);
        // Writing the index, or without any numbers to look at.
        assert_eq!(gives_up(Watch::new(ten, false), &[Some((0, 90))]), 600);
        assert_eq!(gives_up(Watch::new(ten, true), &[None]), 600);
    }

    #[test]
    fn one_that_goes_on_has_all_the_time_it_needs() {
        // One picture in nine seconds, for three minutes, and then the index.
        let ticks = 9000 / TICK.as_millis() as usize;
        let slow: Vec<Progress> = (0..20)
            .flat_map(|n| vec![Some((20 - n, 70 + n)); ticks])
            .chain([Some((0, 90))])
            .collect();
        assert_eq!(gives_up(Watch::new(Duration::from_secs(10), false), &slow), 780);
    }
}
