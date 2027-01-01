use std::time::Duration;

use anyhow::Result;
use futures_util::StreamExt;
use purr_top::client::{MockPurrClient, PurrClient};
use purr_top::model::{GpuRole, JobFilter, JobSpec, JobState};
use tokio::time::advance;

#[tokio::test(start_paused = true)]
async fn list_clone_rerun_cancel_and_restore() -> Result<()> {
    let client = MockPurrClient::default();
    let initial = client.list_jobs(JobFilter::default()).await?;
    assert!(initial.len() >= 20);
    let original = initial
        .iter()
        .find(|r| r.state == JobState::Completed)
        .unwrap();
    let detail = client.get_job(&original.id).await?;
    let mut clone = detail.spec.clone();
    clone.name.push_str("-copy");
    let copy = client.submit_job(clone.clone()).await?;
    assert_eq!(copy.state, JobState::Pending);
    assert_eq!(copy.name, clone.name);
    assert_ne!(copy.id, original.id);
    let rerun = client.rerun_job(&original.id).await?;
    assert_ne!(rerun.id, copy.id);
    assert_ne!(rerun.id, original.id);
    assert_eq!(client.get_job(&rerun.id).await?.spec, detail.spec);
    let jobs = client.list_jobs(JobFilter::default()).await?;
    assert_eq!(jobs.len(), initial.len() + 2);
    assert!(client.cancel_job(&original.id).await.is_err());
    assert!(client.undo_last_cancel().await?.is_none());
    client.cancel_job(&copy.id).await?;
    assert_eq!(
        client.get_job(&copy.id).await?.record.state,
        JobState::Cancelled
    );
    assert!(client.cancel_job(&copy.id).await.is_err());
    let restored = client.undo_last_cancel().await?.unwrap();
    assert_eq!(restored.id, copy.id);
    assert_eq!(restored.priority, copy.priority);
    assert_eq!(restored.submitted_at, copy.submitted_at);
    assert_eq!(restored.state, JobState::Pending);
    assert!(client.undo_last_cancel().await?.is_none());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn stream_and_details_follow_placement_and_restart() -> Result<()> {
    let client = MockPurrClient::default();
    let mut events = client.stream_events().await?;
    let spec = JobSpec {
        name: "tiny-batch".into(),
        command: "printf 'hello'".into(),
        time_limit_secs: 12,
        ..JobSpec::default()
    };
    let job = client.submit_job(spec).await?;
    let submitted = events.next().await.unwrap()?;
    assert_eq!(submitted.job_id, job.id);
    assert_eq!(submitted.kind, "submitted");
    advance(Duration::from_secs(3)).await;
    let started = events.next().await.unwrap()?;
    assert_eq!(started.job_id, job.id);
    assert_eq!(started.kind, "started");
    let before = client.get_job(&job.id).await?;
    assert_eq!(before.record.state, JobState::Running);
    assert!(!before.record.nodes.is_empty());
    advance(Duration::from_secs(4)).await;
    let after = client.get_job(&job.id).await?;
    assert_eq!(after.record.elapsed_secs, 4);
    assert!(after.log_tail.len() > before.log_tail.len());
    client.cancel_job(&job.id).await?;
    let restored = client.undo_last_cancel().await?.unwrap();
    assert_eq!(restored.id, job.id);
    assert_eq!(restored.state, JobState::Pending);
    assert_eq!(restored.elapsed_secs, 0);
    assert!(restored.started_at.is_none() && restored.nodes.is_empty());
    advance(Duration::from_secs(3)).await;
    assert_eq!(
        client.get_job(&job.id).await?.record.state,
        JobState::Running
    );
    advance(Duration::from_secs(12)).await;
    assert_eq!(
        client.get_job(&job.id).await?.record.state,
        JobState::Completed
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn lending_reclamation_and_preemption_update_slot_and_timeline_together() -> Result<()> {
    let client = MockPurrClient::default();
    let jobs = client.list_jobs(JobFilter::default()).await?;
    let waiting = jobs.iter().find(|j| j.state == JobState::Pending).unwrap();
    let why = client.get_job(&waiting.id).await?;
    assert!(why.why_summary.unwrap().contains("Estimated start"));
    assert!(!why.why_suggestions.is_empty());
    let cards = client.list_gpus().await?;
    for card in &cards {
        assert!((0.0..=100.0).contains(&(card.owner_util_pct + card.guest_util_pct)));
        if let Some(guest) = &card.guest_job {
            let owner = card.owner_job.as_ref().unwrap();
            let owner = client.get_job(owner).await?.record;
            assert_eq!(owner.gpu_role, Some(GpuRole::OwnerLending));
            let guest = client.get_job(guest).await?.record;
            assert_eq!(guest.gpu_role, Some(GpuRole::SpareGuest));
            assert!(guest.nodes.contains(&card.node));
        }
    }
    for (seconds, state) in [(45, JobState::Reclaimed), (45, JobState::Preempted)] {
        advance(Duration::from_secs(seconds)).await;
        let current = client.list_jobs(JobFilter::default()).await?;
        let displaced = current
            .iter()
            .find(|j| {
                j.state == state
                    && jobs
                        .iter()
                        .any(|old| old.id == j.id && old.state == JobState::Running)
            })
            .unwrap();
        assert!(displaced.reclaim_reason.is_some());
        let detail = client.get_job(&displaced.id).await?;
        assert_eq!(
            detail.events.last().unwrap().message,
            displaced.reclaim_reason.as_deref().unwrap()
        );
        let cards = client.list_gpus().await?;
        assert!(
            cards
                .iter()
                .all(|c| c.guest_job.as_ref() != Some(&displaced.id))
        );
    }
    Ok(())
}

#[tokio::test]
async fn invalid_mutations_leave_queue_unchanged() -> Result<()> {
    let client = MockPurrClient::default();
    let count = client.list_jobs(JobFilter::default()).await?.len();
    assert!(
        client
            .submit_job(JobSpec {
                name: "invalid-cpu".into(),
                command: "true".into(),
                cpus: 0,
                ..JobSpec::default()
            })
            .await
            .is_err()
    );
    assert!(client.rerun_job("unknown").await.is_err());
    assert!(client.cancel_job("unknown").await.is_err());
    assert_eq!(count, client.list_jobs(JobFilter::default()).await?.len());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn ending_a_loan_requeues_the_guest_and_clears_the_card() -> Result<()> {
    let client = MockPurrClient::default();
    let cards = client.list_gpus().await?;
    let i = cards.iter().position(|c| c.guest_job.is_some()).unwrap();
    let guest = cards[i].guest_job.as_deref().unwrap();
    let owner = cards[i].owner_job.as_deref().unwrap();
    client.cancel_job(owner).await?;
    let cards = client.list_gpus().await?;
    assert!(cards[i].owner_job.is_none() && cards[i].guest_job.is_none());
    assert_eq!(client.get_job(guest).await?.record.state, JobState::Pending);
    assert_eq!(client.undo_last_cancel().await?.unwrap().id, owner);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn oversized_jobs_are_not_promised_a_start_time() -> Result<()> {
    let client = MockPurrClient::default();
    let spec = JobSpec {
        name: "wide-batch".into(),
        command: "make".into(),
        cpus: 96,
        nodes: 1,
        ..JobSpec::default()
    };
    let job = client.submit_job(spec).await?;
    advance(Duration::from_secs(4)).await;
    let detail = client.get_job(&job.id).await?;
    assert_eq!(detail.record.state, JobState::Pending);
    assert!(detail.why_summary.unwrap().contains("unknown"));
    Ok(())
}
