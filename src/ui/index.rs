//! A permutation of the snapshot, independent of the current filter.
use purr_top::model::{Column, JobRecord, compare_jobs};

#[derive(Default)]
pub(super) struct RowOrder {
    rows: Vec<usize>,
    sort: Option<(Column, bool)>,
}

impl RowOrder {
    /// A permutation remains valid if every position retains both its primary
    /// sort key and the complete ID tiebreaker. No hash or clock assumption.
    pub(super) fn invalidate_changed(&mut self, before: &[JobRecord], after: &[JobRecord]) {
        if let Some((column, _)) = self.sort
            && (before.len() != after.len()
                || before.iter().zip(after).any(|(old, new)| {
                    old.id != new.id
                        || (column != Column::Id && !compare_jobs(old, new, column, false).is_eq())
                }))
        {
            self.sort = None;
        }
    }

    pub(super) fn indices(&mut self, jobs: &[JobRecord], column: Column, desc: bool) -> &[usize] {
        if self.sort != Some((column, desc)) {
            self.sort = Some((column, desc));
            self.rows.clear();
            self.rows.extend(0..jobs.len());
            let compare = |a: &usize, b: &usize| compare_jobs(&jobs[*a], &jobs[*b], column, desc);
            if column == Column::Id && jobs.len() >= 64 {
                if !self.rows.is_sorted_by(|a, b| !compare(a, b).is_gt()) {
                    if let Some(mut keys) = jobs
                        .iter()
                        .enumerate()
                        .map(|(i, j)| {
                            let key = numeric_id(&j.id)?;
                            Some((if desc { !key } else { key }, i))
                        })
                        .collect::<Option<Vec<_>>>()
                    {
                        keys.sort_unstable();
                        for (index, (_, row)) in self.rows.iter_mut().zip(keys) {
                            *index = row;
                        }
                    } else {
                        self.rows.sort_unstable_by(compare);
                    }
                }
            } else {
                self.rows.sort_unstable_by(compare);
            }
        }
        &self.rows
    }
}

// Numeric scheduler IDs are ordered by job, then by optional array task.
// Reserve zero in the low word for a job without an array task. Keep the
// general spelling-sensitive comparator for any noncanonical component.
fn numeric_id(id: &str) -> Option<u64> {
    fn part(text: &str) -> Option<u32> {
        if text.starts_with('+') || (text.len() > 1 && text.starts_with('0')) {
            return None;
        }
        text.parse().ok()
    }
    let (job, task) = if let Some((job, task)) = id.split_once('_') {
        (part(job)?, part(task)?.checked_add(1)?)
    } else {
        (part(id)?, 0)
    };
    Some((u64::from(job) << 32) | u64::from(task))
}

#[cfg(test)]
mod tests {
    use super::*;
    use purr_top::{
        client::{MockPurrClient, PurrClient},
        model::JobFilter,
    };

    #[tokio::test]
    async fn reused_and_rebuilt_orders_match_full_sort() -> anyhow::Result<()> {
        let seed = MockPurrClient::default()
            .list_jobs(JobFilter::default())
            .await?;
        let mut jobs: Vec<_> = seed.into_iter().cycle().take(256).collect();
        for (i, j) in jobs.iter_mut().enumerate() {
            let key = (i * 73) % 256;
            j.id = if key % 4 == 0 {
                (key / 4).to_string()
            } else {
                format!("{}_{}", key / 4, key % 4)
            };
        }
        for exceptional in [false, true] {
            if exceptional {
                for (row, id) in jobs.iter_mut().zip([
                    "001",
                    "2_00",
                    "a",
                    "1_2_3",
                    "4294967296",
                    "+12",
                    "4_4294967295",
                ]) {
                    row.id = id.to_owned();
                }
            }
            for column in Column::ALL {
                for desc in [true, false] {
                    let mut order = RowOrder::default();
                    let mut before = jobs.clone();
                    for change in 0..5 {
                        let mut after = before.clone();
                        match change {
                            0 => (),
                            1 => after[0].elapsed_secs = u64::MAX,
                            2 => after.swap(0, 9),
                            3 => {
                                after.remove(3);
                            }
                            _ => after[0].priority = u32::MAX,
                        }
                        order.invalidate_changed(&before, &after);
                        let mut oracle: Vec<_> = (0..after.len()).collect();
                        oracle.sort_by(|&a, &b| compare_jobs(&after[a], &after[b], column, desc));
                        assert_eq!(
                            order.indices(&after, column, desc),
                            oracle,
                            "{column:?} reversed={desc}"
                        );
                        before = after;
                    }
                }
            }
        }
        Ok(())
    }
}
