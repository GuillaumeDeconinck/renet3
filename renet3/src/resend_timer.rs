use std::time::Duration;

/// Estimates how long the ack of a packet can take, from the round trips of earlier packets.
///
/// Uses the smoothed round trip and its variation, as in RFC 6298.
#[derive(Debug, Default)]
pub(crate) struct ResendTimer {
    estimate: Option<Estimate>,
    /// Time between the last two updates.
    tick: Duration,
}

#[derive(Debug)]
struct Estimate {
    round_trip: Duration,
    variation: Duration,
}

impl ResendTimer {
    /// Covers small delays that are not in the measured variation.
    const MIN_MARGIN: Duration = Duration::from_millis(10);
    const MAX_DELAY: Duration = Duration::from_secs(1);

    pub fn update(&mut self, tick: Duration) {
        self.tick = tick;
    }

    /// Adds a measured round trip. Should be used once per received packet, since packets that are acked together are not
    /// independent measurements.
    pub fn add_round_trip(&mut self, round_trip: Duration) {
        match &mut self.estimate {
            None => {
                self.estimate = Some(Estimate {
                    round_trip,
                    variation: round_trip / 2,
                });
            }
            Some(estimate) => {
                estimate.variation = (estimate.variation * 3 + estimate.round_trip.abs_diff(round_trip)) / 4;
                estimate.round_trip = (estimate.round_trip * 7 + round_trip) / 8;
            }
        }
    }

    /// Returns the delay before a packet is considered lost, or `None` if there are no measurements yet.
    pub fn delay(&self) -> Option<Duration> {
        let estimate = self.estimate.as_ref()?;
        // Packets are only received once per tick, so acks can take up to a tick longer than the last ones.
        let margin = (estimate.variation * 4).max(self.tick).max(Self::MIN_MARGIN);
        Some((estimate.round_trip + margin).min(Self::MAX_DELAY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn has_no_delay_without_measurements() {
        assert_eq!(ResendTimer::default().delay(), None);
    }

    #[test]
    fn delay_follows_round_trip_and_its_variation() {
        let mut timer = ResendTimer::default();
        timer.add_round_trip(ms(100));
        assert_eq!(timer.delay(), Some(ms(300)));

        for _ in 0..100 {
            timer.add_round_trip(ms(100));
        }
        assert_eq!(timer.delay(), Some(ms(110)));

        for i in 0..100 {
            timer.add_round_trip(ms(if i % 2 == 0 { 60 } else { 140 }));
        }
        assert!(timer.delay().unwrap() > ms(200));
    }

    #[test]
    fn delay_has_limits() {
        let mut timer = ResendTimer::default();
        timer.add_round_trip(Duration::ZERO);
        assert_eq!(timer.delay(), Some(ms(10)));

        timer.update(ms(50));
        assert_eq!(timer.delay(), Some(ms(50)));

        timer.add_round_trip(Duration::from_secs(100));
        assert_eq!(timer.delay(), Some(Duration::from_secs(1)));
    }
}
