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

    /// Reuse a complete permutation. On a miss, sort only matching rows.
    /// A partial result must never be reused as the order of the full queue.
    pub(super) fn filter_into(
        &mut self,
        jobs: &[JobRecord],
        column: Column,
        desc: bool,
        visible: &mut Vec<usize>,
        mut include: impl FnMut(&JobRecord) -> bool,
    ) {
        visible.clear();
        let keep = |&i: &usize| include(&jobs[i]);
        let sort = Some((column, desc));
        if self.sort == sort {
            visible.extend(self.rows.iter().copied().filter(keep));
            return;
        }
        visible.extend((0..jobs.len()).filter(keep));
        Self::sort_matches(visible, jobs, column, desc);
        if visible.len() == jobs.len() {
            self.rows.clone_from(visible);
            self.sort = sort;
        }
    }

    fn sort_matches(visible: &mut [usize], jobs: &[JobRecord], column: Column, desc: bool) {
        let compare = |a: &usize, b: &usize| compare_jobs(&jobs[*a], &jobs[*b], column, desc);
        if visible.is_sorted_by(|a, b| !compare(a, b).is_gt()) {
            return;
        }
        if column == Column::Id
            && visible.len() >= 64
            && let Some(mut keys) = visible
                .iter()
                .map(|&i| {
                    let key = jobs[i].packed_id()?;
                    Some((if desc { !key } else { key }, i))
                })
                .collect::<Option<Vec<_>>>()
        {
            keys.sort_unstable();
            for (index, (_, row)) in visible.iter_mut().zip(keys) {
                *index = row;
            }
        } else {
            visible.sort_unstable_by(compare);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use purr_top::{
        client::{MockPurrClient, PurrClient},
        model::JobFilter,
    };

    #[tokio::test]
    async fn a_cold_filter_never_sorts_or_caches_nonmatches() -> anyhow::Result<()> {
        let jobs = MockPurrClient::default()
            .list_jobs(JobFilter::default())
            .await?;
        let mut order = RowOrder::default();
        let mut rows = Vec::new();
        order.filter_into(&jobs, Column::Elapsed, true, &mut rows, |_| false);
        assert!(rows.is_empty() && order.rows.is_empty());
        let match_id = &jobs[7].id;
        order.filter_into(&jobs, Column::Elapsed, true, &mut rows, |job| {
            &job.id == match_id
        });
        assert_eq!(rows, [7]);
        assert!(order.rows.is_empty());
        order.filter_into(&jobs, Column::Elapsed, true, &mut rows, |_| true);
        let all = rows.clone();
        assert_eq!(all.len(), jobs.len());
        order.filter_into(&jobs, Column::Elapsed, true, &mut rows, |job| {
            &job.id == match_id
        });
        assert_eq!(rows, [7]);
        assert_eq!(order.rows, all);
        Ok(())
    }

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
                    let mut actual = Vec::new();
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
                        order.filter_into(&after, column, desc, &mut actual, |_| true);
                        assert_eq!(actual, oracle, "{column:?} reversed={desc}");
                        before = after;
                    }
                }
            }
        }
        Ok(())
    }
}
