use std::collections::HashMap;
use std::time::Duration;

use laravel::db;
use tokio::time::Instant;

use super::Shift;
use crate::models::RunStatus::Running;
use crate::runner::record;

/// How long a run may be silent before it counts as lost. Its process gives a sign of life every 15 seconds.
const LOST_AFTER: Duration = Duration::from_secs(45);

/// Longer than this without a look, and the signs of life in between went unnoticed.
const LONG_GAP: Duration = Duration::from_secs(30);

/// Finds runs whose process went away.
///
/// It compares the number of signs of life with the one that it saw before, and measures the time in between itself. The
/// clocks of two servers can differ by minutes, so a time that another one wrote says nothing.
#[derive(Default)]
pub(super) struct Watch {
    seen: HashMap<i64, Seen>,
    looked: Option<Instant>,
}

struct Seen {
    beats: i64,
    since: Instant,
    /// Whether there was a sign of life since the first look.
    alive: bool,
}

impl Watch {
    /// Looks at the runs of all other processes, and records which of them are lost. Without `takes_new`, it only looks at
    /// those that it knows, because it could go on like this for ever.
    pub(super) async fn look(&mut self, shift: &Shift, takes_new: bool) -> laravel::Result<()> {
        let (owner, running) = (&shift.worker.owner, Running);
        let runs = db::query!("SELECT id, beats FROM fobwatch_runs WHERE status = {running} AND owner <> {owner}")
            .select_as::<(i64, i64)>()
            .await;
        let runs = match runs {
            Ok(runs) => runs,
            Err(error) => {
                // The others may not have reached the database either.
                *self = Self::default();
                return Err(error);
            }
        };

        for (run_id, beats) in self.silent(&runs, takes_new, Instant::now()) {
            if let Some(run) = record::lose(run_id, beats).await? {
                shift.aftermath.of(run);
            }
        }

        Ok(())
    }

    /// Whether there are runs of which it doesn't know yet if they are alive.
    pub(super) fn is_unsure(&self) -> bool {
        self.seen.values().any(|run| !run.alive)
    }

    /// Notes the signs of life, and returns the runs that have been silent for too long.
    fn silent(&mut self, runs: &[(i64, i64)], takes_new: bool, now: Instant) -> Vec<(i64, i64)> {
        if self.looked.is_some_and(|looked| now - looked > LONG_GAP) {
            self.seen.clear();
        }
        self.looked = Some(now);
        self.seen.retain(|id, _| runs.iter().any(|(run_id, _)| run_id == id));

        let mut silent = Vec::new();
        for &(id, beats) in runs {
            if !takes_new && !self.seen.contains_key(&id) {
                continue;
            }
            let seen = self.seen.entry(id).or_insert(Seen {
                beats,
                since: now,
                alive: false,
            });
            if seen.beats != beats {
                *seen = Seen {
                    beats,
                    since: now,
                    alive: true,
                };
            } else if now - seen.since >= LOST_AFTER {
                silent.push((id, beats));
            }
        }

        // It knows now. If a run is there again at the next look, the wait starts over.
        self.seen.retain(|id, _| silent.iter().all(|(run_id, _)| run_id != id));

        silent
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::Instant;

    use super::Watch;

    /// Looks at runs at certain seconds, and returns what was silent each time.
    fn looks(looks: &[(u64, &[(i64, i64)])]) -> (Vec<Vec<i64>>, Watch) {
        let start = Instant::now();
        let mut watch = Watch::default();
        let silent = looks
            .iter()
            .map(|(second, runs)| {
                let silent = watch.silent(runs, true, start + Duration::from_secs(*second));
                silent.into_iter().map(|(id, _)| id).collect()
            })
            .collect();

        (silent, watch)
    }

    #[test]
    fn a_run_is_lost_after_three_missed_signs() {
        let (silent, watch) = looks(&[(0, &[(1, 5)]), (15, &[(1, 5)]), (30, &[(1, 5)]), (45, &[(1, 5)])]);
        assert_eq!(silent, [vec![], vec![], vec![], vec![1]]);
        assert!(!watch.is_unsure());

        let (_, watch) = looks(&[(0, &[(1, 5)]), (15, &[(1, 5)])]);
        assert!(watch.is_unsure());
    }

    #[test]
    fn a_sign_of_life_starts_the_wait_again() {
        let (silent, watch) = looks(&[
            (0, &[(1, 5), (2, 1)]),
            (15, &[(1, 5), (2, 2)]),
            (30, &[(1, 6), (2, 3)]),
            (45, &[(1, 6), (2, 4)]),
            (60, &[(1, 6), (2, 5)]),
            (75, &[(1, 6), (2, 6)]),
        ]);
        assert_eq!(silent.last(), Some(&vec![1]));
        assert!(silent[..5].iter().all(Vec::is_empty));
        assert!(!watch.is_unsure());
    }

    #[test]
    fn a_gap_in_its_own_looks_proves_nothing() {
        let (silent, _) = looks(&[(0, &[(1, 5)]), (15, &[(1, 5)]), (90, &[(1, 5)]), (105, &[(1, 5)])]);
        assert!(silent.iter().all(Vec::is_empty));
    }

    #[test]
    fn at_the_end_it_only_waits_for_what_it_knows() {
        let start = Instant::now();
        let mut watch = Watch::default();
        assert!(watch.silent(&[(1, 5)], true, start).is_empty());
        for second in [15, 30] {
            let silent = watch.silent(&[(1, 5), (2, 1)], false, start + Duration::from_secs(second));
            assert!(silent.is_empty() && watch.is_unsure());
        }
        let silent = watch.silent(&[(1, 5), (2, 1)], false, start + Duration::from_secs(45));
        assert_eq!(silent, [(1, 5)]);
        assert!(!watch.is_unsure());
    }

    #[test]
    fn a_run_that_ended_is_forgotten() {
        let (_, watch) = looks(&[(0, &[(1, 5)]), (15, &[])]);
        assert!(!watch.is_unsure());
    }
}
