//! Opt-in read check. It never creates, cancels or replays work on the cluster.
use purr_top::{
    client::{CliPurrClient, PurrClient},
    model::JobFilter,
};

#[tokio::test]
#[ignore = "owner=BeeGass requires a configured purr controller"]
async fn read_cluster() -> anyhow::Result<()> {
    let client = CliPurrClient::new(std::env::var_os("PURR_BIN").unwrap_or_else(|| "purr".into()));
    let jobs = client.list_jobs(JobFilter::default()).await?;
    let cards = client.list_gpus().await?;
    let cpus = client.total_cpus().await?;
    println!(
        "Parsed {} jobs, {} cards and {:?} CPUs",
        jobs.len(),
        cards.len(),
        cpus
    );
    // Restrict the detailed read (which also follows logs) to our own test allocation.
    if let Ok(id) = std::env::var("SLURM_JOB_ID") {
        assert!(jobs.iter().any(|job| job.id == id));
        let detail = client.get_job(&id).await?;
        assert_eq!(detail.record.id, id);
        assert!(
            detail
                .why_summary
                .is_some_and(|s| !s.is_empty() && !s.contains("Explanation unavailable"))
        );
        println!("Verified status and explanation for the current allocation");
    }
    Ok(())
}
