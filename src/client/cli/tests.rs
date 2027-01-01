use serde_json::json;

use super::*;

#[test]
fn controller_units_array_ids_and_pending_start() -> Result<()> {
    let raw = json!({
        "job_id": 255, "array_job_id": {"number": 240, "set": true},
        "array_task_id": {"set": true, "number": 3}, "name": "fit",
        "job_state": ["PENDING", "REQUEUE_HOLD"], "user_name": "lee",
        "priority": {"number": 90}, "partition": "main",
        "cpus": {"set": true, "number": 8}, "time_limit": {"number": 45},
        "memory_per_node": {"set": false, "number": 0}, "memory_per_cpu": {"number": 512},
        "submit_time": {"number": 100}, "start_time": {"number": 250},
        "tres_req_str": "cpu=8,mem=4G,gres/gpu=2,gres/gpu:a100=2",
        "current_working_directory": "/src", "command": "python job.py"
    });
    let job = parse_record(&raw)?;
    assert_eq!(job.id, "240_3");
    assert_eq!(job.priority, 90);
    assert_eq!(job.started_at, None);
    assert_eq!(job.elapsed_secs, 0);
    assert_eq!(job.time_limit_secs, 2_700);
    assert_eq!(job.memory_gb, 4);
    assert_eq!(job.gpus, 2);
    assert_eq!(job.gpu_type.as_deref(), Some("a100"));
    let draft = spec_from_record(&raw, &job);
    assert_eq!(draft.priority, 0);
    assert_eq!(draft.working_dir, "/src");
    assert_eq!(draft.command, "python job.py");
    Ok(())
}

#[test]
fn accounting_rows_and_compact_json_lines() -> Result<()> {
    let raw = json!({
        "job_id": 78, "user": "lee", "name": "metrics",
        "time": {"elapsed": 20, "submission": 100, "start": 105, "limit": {"number": 1}},
        "required": {"CPUs": 2, "memory_per_node": {"number": 1536}},
        "state": {"current": ["PREEMPTED"], "reason": "GpuIdle"},
        "tres": {"requested": [{"type": "gres", "name": "gpu", "count": 1}]},
        "nodes": "gpu[01,03],cpu04",
        "submit_line": "purr run -c2 --mem 1536M --time 1m -- /usr/bin/env cargo -V",
        "working_directory": "/work/project"
    });
    let record = parse_record(&raw)?;
    assert_eq!(record.state, JobState::Reclaimed);
    assert_eq!(record.reclaim_reason.as_deref(), Some("GpuIdle"));
    assert_eq!(record.nodes, ["gpu[01,03]", "cpu04"]);
    assert_eq!((record.cpus, record.memory_gb, record.gpus), (2, 2, 1));
    assert_eq!((record.elapsed_secs, record.time_limit_secs), (20, 60));
    let draft = spec_from_record(&raw, &record);
    assert_eq!(draft.command, "/usr/bin/env cargo -V");
    assert_eq!(draft.working_dir, "/work/project");
    let lines = format!("{raw}\n{}", json!({"job":5,"state":"RUNNING","limit_s":30}));
    let parsed = records::rows(&lines, "jobs")?;
    assert_eq!(parse_record(&parsed[1])?.time_limit_secs, 30);
    assert!(records::rows("nonsense", "jobs").is_err());
    assert!(parse_record(&json!({"job_id":5})).is_err());
    Ok(())
}

#[test]
fn draft_parsing_preserves_executable_arguments_and_name_boundaries() -> Result<()> {
    let mut raw = json!({
        "job_id":42, "name":"build -- tests", "job_state":["COMPLETED"],
        "submit_line":"purr batch --name=build -- tests -c4 --mem 8G -t 30m -- run --flag"
    });
    let record = parse_record(&raw)?;
    assert_eq!(spec_from_record(&raw, &record).command, "run --flag");
    raw["submit_line"] = json!("purr run --gpu -c 4 -m8G -t30m cargo test -- --exact hi");
    assert_eq!(
        spec_from_record(&raw, &record).command,
        "cargo test -- --exact hi"
    );
    raw["argv"] = json!(["worker", "a b", ""]);
    let draft = spec_from_record(&raw, &record);
    assert_eq!(shell_words::split(&draft.command)?, ["worker", "a b", ""]);
    Ok(())
}

#[test]
fn accounting_timeouts_only_count_the_latest_idle_reclamation() -> Result<()> {
    let mut jobs = [
        parse_record(&json!({"job_id": 9, "job_state": ["TIMEOUT"]}))?,
        parse_record(&json!({"job_id": 8, "job_state": ["TIMEOUT"]}))?,
    ];
    records::classify_timeouts(
        &mut jobs,
        r#"
        {"event":"finished","job_id":8,"job_state":"TIMEOUT","reason":"InactiveLimit"}
        {"event":"finished","job_id":9,"job_state":"TIMEOUT","reason":"InactiveLimit"}
        {"event":"finished","job_id":8,"job_state":"TIMEOUT","reason":"TimeLimit"}
    "#,
    );
    assert_eq!(jobs[0].state, JobState::Reclaimed);
    assert_eq!(jobs[1].state, JobState::Failed);
    Ok(())
}

#[test]
fn shard_drafts_retain_units_without_counting_them_as_cards() -> Result<()> {
    let raw = json!({
        "job_id":3, "name":"test", "partition":"main", "command":"trainer",
        "cpus":2, "mem_mib":1024, "limit_s":60, "job_state":["RUNNING"],
        "tres_req_str":"cpu=2,mem=1G,gres/shard=12",
    });
    let record = parse_record(&raw)?;
    assert_eq!(record.gpus, 0);
    let draft = spec_from_record(&raw, &record);
    assert_eq!(draft.gpus, 12);
    assert_eq!(draft.gpu_type.as_deref(), Some("shard"));
    let preview = batch_preview(&draft)?;
    assert!(preview.contains("--shards=12"));
    assert!(!preview.contains("--gpus"));
    Ok(())
}

#[test]
fn guest_compute_is_part_of_total() -> Result<()> {
    let gpu = records::gpu(&json!({
        "node":"n1", "index":0, "model":"A100", "compute_percent":98, "guest_percent":94,
        "jobs":[{"job_id":"1","guest":false,"idle_seconds":600},{"job_id":"2","guest":true}]
    }))?;
    assert_eq!((gpu.owner_util_pct, gpu.guest_util_pct), (4.0, 94.0));
    assert_eq!(gpu.owner_job.as_deref(), Some("1"));
    assert_eq!(gpu.guest_job.as_deref(), Some("2"));
    assert!(gpu.measured && gpu.idle_measured);
    assert_eq!(gpu.idle_secs, 600);
    assert!(gpu.lend_enabled);
    Ok(())
}

#[test]
fn missing_card_samples_are_distinct_from_zero_utilization() -> Result<()> {
    let mut raw = json!({
        "node":"n1", "index":1, "measured":false, "responding":true,
        "jobs":[{"job_id":"2","guest":false}]
    });
    let missing = records::gpu(&raw)?;
    assert!(!missing.measured && !missing.idle_measured);
    assert_eq!(missing.owner_job.as_deref(), Some("2"));
    raw["measured"] = json!(true);
    raw["compute_percent"] = json!(0);
    let idle = records::gpu(&raw)?;
    assert!(idle.measured);
    assert!(!idle.idle_measured);
    raw["responding"] = json!(false);
    raw["compute_percent"] = json!(90);
    assert!(!records::gpu(&raw)?.measured);
    Ok(())
}

#[test]
fn why_keeps_dependencies_separate_from_resource_suggestions() {
    let (summary, suggestions) = records::explanation(
        "It waits for any one of these:\n    - job 32\n    - job 41\n\
         Any one of these would let it start now:\n    - a time limit of at most 01:20:00\n",
    );
    assert!(summary.is_some_and(|s| s.contains("job 32") && s.contains("job 41")));
    assert_eq!(suggestions, ["a time limit of at most 01:20:00"]);
}

#[test]
fn event_lines_include_fractional_time_and_cursor_gaps() -> Result<()> {
    let event = parse_event(
        r#"{"position":6,"time":1799697872.993,"event":"started","job_id":1,"partition":"main","nodes":"n1","cpus":24}"#,
    )?;
    assert_eq!(event.job_id, "1");
    assert_eq!(event.timestamp, 1_799_697_872);
    assert!(event.message.contains("n1"));
    let gap = parse_event(r#"{"event":"gap","from":1,"to":55}"#)?;
    assert_eq!(gap.kind, "gap");
    assert!(parse_event(r#"{"job_id":3}"#).is_err());
    assert!(parse_event("invalid").is_err());
    for seconds in [i64::MIN, i64::MAX] {
        let raw = json!({"event":"started", "time": seconds});
        assert_eq!(records::event(&raw)?.timestamp, seconds);
    }
    assert!(parse_event(r#"{"event":"started","time":9223372036854775808}"#).is_err());
    assert!(parse_event(r#"{"event":"started","time":1e70}"#).is_err());
    Ok(())
}

#[test]
fn controller_timestamps_cannot_wrap_or_inflate_elapsed_time() -> Result<()> {
    let record = parse_record(&json!({
        "job_id": 42,
        "job_state": ["RUNNING"],
        "start_time": u64::MAX,
        "submit_time": u64::MAX
    }))?;
    assert_eq!(record.submitted_at, 0);
    assert_eq!(record.started_at, None);
    assert_eq!(record.elapsed_secs, 0);
    let record = parse_record(&json!({
        "job_id": 42,
        "job_state": ["COMPLETED"],
        "start_time": 189,
        "end_time": 185
    }))?;
    assert_eq!(record.elapsed_secs, 0);
    Ok(())
}

#[tokio::test]
async fn event_line_buffer_is_bounded_before_newline() -> Result<()> {
    let mut input = &b"\n{event}\nfinal"[..];
    let mut line = Vec::new();
    for expected in [&b"\n"[..], &b"{event}\n"[..], &b"final"[..]] {
        assert!(read_event_line(&mut input, &mut line).await?);
        assert_eq!(line, expected);
    }
    assert!(!read_event_line(&mut input, &mut line).await?);
    let oversized = vec![b'x'; MAX_EVENT_LINE_BYTES + 100];
    let mut input = oversized.as_slice();
    assert!(read_event_line(&mut input, &mut line).await.is_err());
    assert_eq!(input.len(), 99);
    Ok(())
}

#[test]
fn changing_the_job_directory_keeps_the_selected_scheduler() -> Result<()> {
    use std::path::Path;
    let native = CliPurrClient::new("./tools/purr");
    let cmd = native.command("job-dir")?;
    assert_eq!(
        Path::new(cmd.as_std().get_program()),
        std::path::absolute("./tools/purr")?
    );
    assert_eq!(cmd.as_std().get_current_dir(), Some(Path::new("job-dir")));
    let wsl = CliPurrClient::wsl("/usr/bin/purr");
    let cmd = wsl.command("/home/user/work")?;
    assert_eq!(
        cmd.as_std().get_args().collect::<Vec<_>>(),
        ["--cd", "/home/user/work", "--exec", "/usr/bin/purr"]
    );
    assert!(
        CliPurrClient::wsl("./purr")
            .command("/home/user/work")
            .is_err()
    );
    Ok(())
}

#[test]
fn batch_separates_options_environment_and_literal_argv() -> Result<()> {
    let mut spec = JobSpec {
        name: "two words".into(),
        command: r#"python "a b.py" '$(echo hi)' --name=job"#.into(),
        env: [("MESSAGE".into(), "a b; $x".into())].into(),
        gpus: 2,
        gpu_type: Some("h100".into()),
        ..JobSpec::default()
    };
    let args = batch_args(&spec, false)?;
    assert!(args.contains(&"--name=two words".to_owned()));
    assert!(args.contains(&"--gpus=h100:2".to_owned()));
    assert!(args.contains(&"--time=3600s".to_owned()));
    assert!(
        args.ends_with(
            &[
                "--",
                "/usr/bin/env",
                "--",
                "MESSAGE=a b; $x",
                "python",
                "a b.py",
                "$(echo hi)",
                "--name=job"
            ]
            .map(str::to_owned)
        )
    );
    let preview = batch_preview(&spec)?;
    assert!(preview.contains("MESSAGE="));
    assert!(!preview.contains("a b; $x"));
    let preview_args = shell_words::split(&preview)?;
    assert!(preview_args.contains(&"--name=two words".to_owned()));
    assert!(preview_args.contains(&"a b.py".to_owned()));
    spec.time_limit_secs = 0xffff_fffd * 60;
    assert!(batch_preview(&spec).is_ok());
    spec.time_limit_secs += 1;
    assert!(batch_preview(&spec).is_err());
    spec.time_limit_secs = 3600;
    spec.gpu_type = Some("h100:3,a100".into());
    assert!(batch_preview(&spec).is_err());
    spec.gpu_type = None;
    spec.nodes = 2;
    assert!(batch_preview(&spec).is_err());
    for invalid in ["--help", "44,45", "1_[0-3]", "/tmp/file", "0", "", "_"] {
        assert!(check_id(invalid).is_err());
    }
    assert_eq!(submission_id("15;lab")?, "15");
    assert_eq!(submission_id("Submitted batch job 16\n")?, "16");
    assert_eq!(submission_id(r#"{"job":17}"#)?, "17");
    assert!(submission_id("failed at 18").is_err());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn cli_inspector_and_clone_read_only_the_needed_data() -> Result<()> {
    use std::{fs, os::unix::fs::PermissionsExt};

    let directory = tempfile::tempdir()?;
    let binary = directory.path().join("fake purr");
    fs::write(
        &binary,
        r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$0.commands"
case "$*" in
  'status 11') echo '{"jobs":[{"job_id":11,"job_state":["RUNNING"],"submit_time":100,"command":"controller words"}]}' ;;
  'status 12') echo '{"jobs":[{"job_id":12,"job_state":["TIMEOUT"],"submit_time":200,"command":"new job"}]}' ;;
  'why 11'|'why 12') printf 'Explanation.\n  - reduce time\n' ;;
  'logs -f 11') printf 'first\nsecond\n' ;;
  'events -j 11') echo '{"position":5,"time":100,"event":"started","job_id":11}' ;;
  'events -j 12') echo '{"position":8,"time":240,"event":"finished","job_id":12,"job_state":"TIMEOUT","reason":"InactiveLimit"}' ;;
  *) exit 3 ;;
esac
"#,
    )?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let take_calls = || -> Result<Vec<String>> {
        let log = binary.with_extension("commands");
        let text = fs::read_to_string(&log)?;
        fs::write(log, "")?;
        let mut calls: Vec<_> = text.lines().map(str::to_owned).collect();
        calls.sort_unstable();
        Ok(calls)
    };
    let cli = CliPurrClient::new(&binary);
    cli.invocations.lock().await.extend([
        Invocation {
            id: "11".into(),
            submitted_at: 100,
            command: "process 'two words'".into(),
            env: [("MODE".into(), "two words".into())].into(),
        },
        Invocation {
            id: "12".into(),
            submitted_at: 199,
            command: "stale invocation".into(),
            env: [("OLD".into(), "old value".into())].into(),
        },
    ]);

    let draft = cli.get_spec("11").await?;
    assert_eq!(draft.command, "process 'two words'");
    assert_eq!(draft.env["MODE"], "two words");
    assert_eq!(take_calls()?, ["status 11"]);

    for (scope, expected_calls) in [
        (DetailScope::Overview, ["status 11", "why 11"]),
        (DetailScope::Timeline, ["events -j 11", "status 11"]),
        (DetailScope::Logs, ["logs -f 11", "status 11"]),
    ] {
        let detail = cli.get_section("11", scope).await?;
        assert_eq!(detail.spec, draft);
        assert_eq!(detail.why_summary.is_some(), scope == DetailScope::Overview);
        assert_eq!(
            detail.why_suggestions.len(),
            usize::from(scope == DetailScope::Overview)
        );
        assert_eq!(
            detail.events.len(),
            usize::from(scope == DetailScope::Timeline)
        );
        assert_eq!(
            detail.log_tail.len(),
            2 * usize::from(scope == DetailScope::Logs)
        );
        assert_eq!(take_calls()?, expected_calls);
    }

    let idle_timeout = cli.get_section("12", DetailScope::Overview).await?;
    assert_eq!(idle_timeout.record.state, JobState::Reclaimed);
    assert!(idle_timeout.events.is_empty());
    assert_eq!(idle_timeout.spec.command, "new job");
    assert!(idle_timeout.spec.env.is_empty());
    assert_eq!(take_calls()?, ["events -j 12", "status 12", "why 12"]);

    let full = CliPurrClient::new(&binary).get_job("11").await?;
    assert_eq!(full.why_suggestions, ["reduce time"]);
    assert_eq!(full.events.len(), 1);
    assert_eq!(full.log_tail, ["first", "second"]);
    assert_eq!(
        take_calls()?,
        ["events -j 11", "logs -f 11", "status 11", "why 11"]
    );
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn cli_processes_read_jobs_logs_and_only_undo_the_confirmed_id() -> Result<()> {
    use futures_util::StreamExt;
    use std::{fs, os::unix::fs::PermissionsExt};
    let directory = tempfile::tempdir()?;
    let binary = directory.path().join("fake purr");
    fs::write(
        &binary,
        r#"#!/bin/sh
set -eu
case "$*" in
  'queue --json'|'status 11') echo '{"jobs":[{"job_id":11,"job_state":["RUNNING"],"submit_time":100}]}' ;;
  'history --json -n 100') touch "$0.history"; echo '{"jobs":[{"job_id":11,"state":"FAILED"},{"job_id":1,"state":"COMPLETED"}]}' ;;
  'scontrol --json show nodes') echo '{"nodes":[{"effective_cpus":14},{"cpus":8}]}' ;;
  'gpus --json') echo '{"gpus":[]}' ;;
  'why 11') printf 'Running on n2.\n  - reduce time\n' ;;
  'logs -f 11') printf 'first\nsecond\n' ;;
  'events -j 11'|'events --follow') echo '{"position":5,"time":100,"event":"started","job_id":11}' ;;
  'events --follow --since=5') echo '{"position":6,"time":110,"event":"gpu_reclaimed","job_id":11}' ;;
  'cancel 11') exit 0 ;;
  'undo --json 11') echo '{"jobs":[{"job_id":11,"how":"restarted"}]}' ;;
  'rerun 1') echo 'Submitted batch job 11' ;;
  batch*) echo 11 ;;
  *) echo "Unexpected argument list" >&2; exit 3 ;;
esac
"#,
    )?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let history = binary.with_extension("history");
    let cli = CliPurrClient::new(binary);
    let live = crate::monitor::Reader::live().read(&cli).await?;
    assert_eq!(live.jobs.len(), 1);
    assert!(!history.exists());
    let jobs = cli.list_jobs(JobFilter::default()).await?;
    assert!(history.exists());
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].state, JobState::Running);
    assert_eq!(cli.total_cpus().await?, Some(22));
    assert!(cli.list_gpus().await?.is_empty());
    let detail = cli.get_job("11").await?;
    assert_eq!(detail.why_suggestions, ["reduce time"]);
    assert_eq!(detail.events.len(), 1);
    assert_eq!(detail.log_tail, ["first", "second"]);
    let spec = JobSpec {
        name: "compile".into(),
        command: "process 'two words'".into(),
        env: [("MODE".into(), "two words".into())].into(),
        ..JobSpec::default()
    };
    assert_eq!(cli.submit_job(spec.clone()).await?.id, "11");
    let draft = cli.get_job("11").await?.spec;
    assert_eq!(draft.command, spec.command);
    assert_eq!(draft.env, spec.env);
    assert_eq!(cli.rerun_job("1").await?.id, "11");
    assert!(cli.undo_last_cancel().await?.is_none());
    cli.cancel_job("11").await?;
    let restored = cli.undo_last_cancel().await?.context("Expected undo")?;
    assert_eq!(restored.id, "11");
    assert!(cli.undo_last_cancel().await?.is_none());
    for kind in ["started", "gpu_reclaimed"] {
        let event = cli
            .stream_events()
            .await?
            .next()
            .await
            .context("Missing event")??;
        assert_eq!(event.kind, kind);
    }
    Ok(())
}
