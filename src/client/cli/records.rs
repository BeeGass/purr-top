//! Purr exposes the same job through the controller (squeue) and accounting
//! (sacct) schemas. Keep their units and field names out of the renderer.

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

use crate::model::{GpuRole, GpuSlot, JobEvent, JobRecord, JobSpec, JobState};

fn number(v: &Value) -> Option<u64> {
    if v["set"] == false || v["infinite"] == true {
        return None;
    }
    let n = v.get("number").unwrap_or(v);
    n.as_u64()
        .or_else(|| n.as_str()?.parse().ok())
        .or_else(|| n.as_f64().filter(|v| *v >= 0.0).map(|v| v as u64))
}

fn count(v: &Value) -> Option<u32> {
    u32::try_from(number(v)?).ok()
}

fn string(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|n| n.to_string()))
}

pub(super) fn job_id(v: &Value) -> Option<String> {
    let array = number(&v["array_job_id"]).or_else(|| number(&v["array"]["job_id"]));
    let task = number(&v["array_task_id"]).or_else(|| number(&v["array"]["task_id"]));
    if let (Some(base), Some(index)) = (array.filter(|&n| n > 0), task) {
        return Some(format!("{base}_{index}"));
    }
    ["job_id", "job", "id"].iter().find_map(|&k| string(&v[k]))
}

pub(super) fn rows(input: &str, key: &str) -> Result<Vec<Value>> {
    // StreamDeserializer accepts a pretty-printed document or JSON lines.
    let mut rows = Vec::new();
    let mut recognized = false;
    for item in serde_json::Deserializer::from_str(input).into_iter::<Value>() {
        let mut item = item.context("Malformed purr JSON")?;
        if item["schema"] == "purr.command/1" {
            if item["event"] != "value" {
                continue;
            }
            item = item["data"].take();
        }
        if item.get(key).is_some() {
            item = item[key].take();
        }
        match item {
            Value::Array(items) => rows.extend(items),
            Value::Object(_) if key == "jobs" && job_id(&item).is_some() => rows.push(item),
            Value::Object(_) if key == "gpus" && item.get("index").is_some() => rows.push(item),
            Value::Object(_)
            | Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_) => {
                bail!("Unexpected purr JSON, expected {key}")
            }
        }
        recognized = true;
    }
    ensure!(recognized, "Missing purr {key} data");
    Ok(rows)
}

pub(super) fn state_name(v: &Value) -> Option<&str> {
    [&v["job_state"], &v["state"]["current"], &v["state"]]
        .into_iter()
        .find_map(|s| s.as_str().or_else(|| s[0].as_str()))
}

fn state(v: &Value) -> Result<JobState> {
    let value = state_name(v).context("No state in purr job")?;
    Ok(match value.to_ascii_uppercase().as_str() {
        "PENDING" | "PD" | "REQUEUED" | "REQUEUE_HOLD" | "SPECIAL_EXIT" => JobState::Pending,
        "RUNNING" | "R" | "COMPLETING" | "SUSPENDED" | "CONFIGURING" => JobState::Running,
        "COMPLETED" | "CD" => JobState::Completed,
        "CANCELLED" | "CANCELED" | "CA" => JobState::Cancelled,
        "RECLAIMED" | "GPU_RECLAIMED" => JobState::Reclaimed,
        "PREEMPTED" | "PR" => JobState::Preempted,
        "FAILED" | "F" | "TIMEOUT" | "OUT_OF_MEMORY" | "NODE_FAIL" | "BOOT_FAIL" | "DEADLINE"
        | "REVOKED" => JobState::Failed,
        _ => bail!("Unknown purr state {value}"),
    })
}

fn node_names(v: &Value) -> Vec<String> {
    let allocation = &v["job_resources"]["nodes"]["allocation"];
    if let Some(nodes) = allocation.as_array().filter(|a| !a.is_empty()) {
        return nodes.iter().filter_map(|n| string(&n["name"])).collect();
    }
    if let Some(nodes) = v["nodes"].as_array() {
        return nodes.iter().filter_map(string).collect();
    }
    let mut bracket = false;
    v["nodes"]
        .as_str()
        .unwrap_or_default()
        .split(|c| match c {
            '[' => {
                bracket = true;
                false
            }
            ']' => {
                bracket = false;
                false
            }
            _ => c == ',' && !bracket,
        })
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "None assigned")
        .map(str::to_owned)
        .collect()
}

fn gpu_request(v: &Value) -> (u32, Option<String>) {
    let mut total = count(&v["gpus"]);
    let mut model = string(&v["gpu_type"]);
    let mut shards = None;
    let mut accept = |name: &str, n: Option<u32>| match name {
        "gpu" => total = total.or(n),
        "shard" => shards = n.filter(|&n| n > 0),
        _ => {
            if let Some(s) = name.strip_prefix("gpu:") {
                model.get_or_insert_with(|| s.to_owned());
                total = total.or(n);
            }
        }
    };
    if let Some(tres) = v["tres_req_str"].as_str() {
        for token in tres.split(',') {
            if let Some((name, n)) = token.strip_prefix("gres/").and_then(|s| s.split_once('=')) {
                accept(name, n.parse().ok());
            }
        }
    }
    if let Some(tres) = v["tres"]["requested"].as_array() {
        for t in tres.iter().filter(|t| t["type"] == "gres") {
            accept(t["name"].as_str().unwrap_or_default(), count(&t["count"]));
        }
    }
    if let Some(units) = shards
        && total.unwrap_or_default() == 0
    {
        // A shard allocation is not a request for a whole card.
        model = Some(format!("shard:{units}"));
    }
    (total.unwrap_or_default(), model)
}

pub(crate) fn parse_record(v: &Value) -> Result<JobRecord> {
    let mut state = state(v)?;
    let reason = string(&v["reclaim_reason"])
        .or_else(|| string(&v["state_reason"]))
        .or_else(|| string(&v["state"]["reason"]))
        .filter(|s| s != "None")
        .or_else(|| {
            string(&v["preemption"]["for_job"]).map(|id| format!("Made room for job {id}."))
        });
    let reclaimed = number(&v["gpu_reclaimed_attempt"])
        .is_some_and(|attempt| number(&v["restart_cnt"]).is_none_or(|current| current == attempt))
        || reason
            .as_deref()
            .is_some_and(|s| matches!(s, "GpuIdle" | "GpuReclaimed" | "InactiveLimit"));
    // An earlier attempt can have been reclaimed while the job is running again.
    if matches!(
        state,
        JobState::Cancelled | JobState::Failed | JobState::Preempted
    ) && reclaimed
    {
        state = JobState::Reclaimed;
    }
    let time = &v["time"];
    let submitted_at = [
        &v["submit_time"],
        &v["submitted_at"],
        &time["submission"],
        &v["submit"],
    ]
    .into_iter()
    .find_map(|field| i64::try_from(number(field)?).ok())
    .unwrap_or_default();
    let start = [&v["start_time"], &v["started_at"], &time["start"]]
        .into_iter()
        .find_map(|field| i64::try_from(number(field)?).ok());
    // The controller also puts a predicted start in start_time for pending jobs.
    let started_at = start.filter(|&t| t > 0 && state != JobState::Pending);
    let elapsed_secs = [&v["elapsed_secs"], &time["elapsed"], &v["elapsed_s"]]
        .into_iter()
        .find_map(number)
        .unwrap_or_else(|| {
            let finish = if state == JobState::Running {
                chrono::Utc::now().timestamp()
            } else {
                number(&v["end_time"])
                    .and_then(|n| i64::try_from(n).ok())
                    .unwrap_or_default()
            };
            started_at.map_or(0, |t| u64::try_from(finish.saturating_sub(t)).unwrap_or(0))
        });
    let minutes = number(&v["time_limit"]).or_else(|| number(&time["limit"]));
    let time_limit_secs = number(&v["time_limit_secs"])
        .or_else(|| number(&v["limit_s"]))
        .unwrap_or_else(|| minutes.unwrap_or_default().saturating_mul(60));
    let required = &v["required"];
    let cpus = count(&v["cpus"])
        .or_else(|| count(&required["CPUs"]))
        .unwrap_or_default();
    let memory_mib = number(&v["memory_per_node"])
        .or_else(|| number(&required["memory_per_node"]))
        .or_else(|| number(&v["mem_mib"]))
        .or_else(|| {
            let per_cpu =
                number(&v["memory_per_cpu"]).or_else(|| number(&required["memory_per_cpu"]))?;
            Some(per_cpu.saturating_mul(u64::from(cpus)))
        })
        .unwrap_or_default();
    let (gpus, gpu_type) = gpu_request(v);
    let gpu_role = serde_json::from_value(v["gpu_role"].clone())
        .ok()
        .or_else(|| {
            if v.get("guest_frozen").is_some() || v["guest"] == true {
                Some(GpuRole::SpareGuest)
            } else {
                (gpus > 0).then_some(GpuRole::Dedicated)
            }
        });
    Ok(JobRecord {
        id: job_id(v).context("Missing purr job ID")?,
        name: string(&v["name"]).unwrap_or_default(),
        user: string(&v["user_name"])
            .or_else(|| string(&v["user"]))
            .unwrap_or_default(),
        partition: string(&v["partition"]).unwrap_or_default(),
        state,
        priority: count(&v["priority"]).unwrap_or_default(),
        nodes: node_names(v),
        cpus,
        gpus,
        gpu_type,
        gpu_role,
        memory_gb: count(&v["memory_gb"])
            .unwrap_or_else(|| u32::try_from(memory_mib.div_ceil(1024)).unwrap_or(u32::MAX)),
        elapsed_secs,
        time_limit_secs,
        reclaim_reason: matches!(state, JobState::Reclaimed | JobState::Preempted)
            .then_some(reason)
            .flatten(),
        submitted_at,
        started_at,
    })
}

// The sacct projection hides the reason of an allocated job. Recover an
// idle-GPU timeout from its *last* finish event, never from an older attempt.
pub(super) fn classify_timeouts(jobs: &mut [JobRecord], events: &str) {
    let mut latest = std::collections::HashMap::new();
    for line in events.lines() {
        if let Ok(v) = serde_json::from_str::<Value>(line)
            && v["event"] == "finished"
            && let Some(id) = job_id(&v)
        {
            latest.insert(
                id,
                v["job_state"] == "TIMEOUT" && v["reason"] == "InactiveLimit",
            );
        }
    }
    for job in jobs {
        if job.state == JobState::Failed && latest.get(&job.id) == Some(&true) {
            job.state = JobState::Reclaimed;
            job.reclaim_reason = Some("The GPU exceeded the partition’s idle limit.".to_owned());
        }
    }
}

// Purr joins the original words with spaces. The option terminator is
// optional, so a later " -- " can belong to the executable itself.
fn submitted_command<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut tail = line
        .strip_prefix("purr batch ")
        .or_else(|| line.strip_prefix("purr run "))?;
    while !tail.is_empty() {
        tail = tail.trim_start();
        let (arg, rest) = tail.split_once(char::is_whitespace).unwrap_or((tail, ""));
        if arg == "--" {
            return Some(rest.trim_start());
        }
        if !arg.starts_with('-') {
            return Some(tail);
        }
        // The job name itself may include spaces, including a literal "--".
        if let Some(end) = ["--name=", "--name ", "-J ", "-J"]
            .into_iter()
            .find_map(|prefix| {
                tail.strip_prefix(prefix)?
                    .strip_prefix(name)
                    .filter(|s| s.starts_with(char::is_whitespace))
            })
        {
            tail = end;
            continue;
        }
        let flag = matches!(
            arg,
            "--gpu" | "--indexed-logs" | "--save-and-yield" | "--spot"
        );
        let attached = arg.contains('=') || (!arg.starts_with("--") && arg.len() > 2);
        tail = if flag || attached {
            rest
        } else {
            rest.trim_start().split_once(char::is_whitespace)?.1
        };
    }
    None
}

pub(crate) fn spec_from_record(v: &Value, record: &JobRecord) -> JobSpec {
    let shards = record
        .gpu_type
        .as_deref()
        .and_then(|s| s.strip_prefix("shard:"))
        .and_then(|n| n.parse::<u32>().ok());
    let argv = v["argv"].as_array().or_else(|| v["command"].as_array());
    let command = argv
        .filter(|a| !a.is_empty())
        .and_then(|args| args.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .map(shell_words::join)
        .or_else(|| string(&v["command"]))
        .or_else(|| submitted_command(v["submit_line"].as_str()?, &record.name).map(str::to_owned));
    JobSpec {
        name: record.name.clone(),
        partition: record.partition.clone(),
        command: command.unwrap_or_default(),
        working_dir: string(&v["current_working_directory"])
            .or_else(|| string(&v["working_directory"]))
            .unwrap_or_default(),
        env: Default::default(),
        nodes: count(&v["node_count"])
            .or_else(|| count(&v["allocation_nodes"]))
            .unwrap_or(record.nodes.len() as u32)
            .max(1),
        cpus: record.cpus,
        gpus: shards.unwrap_or(record.gpus),
        gpu_type: if shards.is_some() {
            Some("shard".into())
        } else {
            record.gpu_type.clone()
        },
        memory_gb: record.memory_gb,
        time_limit_secs: record.time_limit_secs,
        // The displayed priority is assigned by the scheduler, not requested by the job.
        priority: 0,
        spare: record.gpu_role == Some(GpuRole::SpareGuest),
        checkpoint_cmd: None,
    }
}

pub(super) fn gpu(v: &Value) -> Result<GpuSlot> {
    let holder = |guest| v["jobs"].as_array()?.iter().find(|j| j["guest"] == guest);
    let owner = holder(false);
    let guest_job = string(&v["guest_job"]).or_else(|| job_id(holder(true)?));
    let percent = |key: &str| v[key].as_f64().map(|n| n.clamp(0.0, 100.0) as f32);
    let responding = v["responding"] != false;
    let measured = responding
        && v["measured"] != false
        && (percent("compute_percent").is_some() || percent("owner_util_pct").is_some());
    let idle = number(&v["idle_secs"]).or_else(|| number(&owner?["idle_seconds"]));
    let guests = percent("guest_percent")
        .or_else(|| percent("guest_util_pct"))
        .unwrap_or_default();
    let owners = percent("owner_util_pct")
        .unwrap_or_else(|| (percent("compute_percent").unwrap_or_default() - guests).max(0.0));
    Ok(GpuSlot {
        node: string(&v["node"]).context("Missing GPU node")?,
        index: count(&v["index"]).context("Missing GPU index")?,
        model: string(&v["model"]).unwrap_or_else(|| "GPU".to_owned()),
        owner_job: string(&v["owner_job"]).or_else(|| owner.and_then(job_id)),
        lend_enabled: v["lend_enabled"].as_bool().unwrap_or(guest_job.is_some()),
        guest_job,
        measured,
        owner_util_pct: if measured { owners } else { 0. },
        guest_util_pct: if measured { guests } else { 0. },
        idle_measured: responding && idle.is_some(),
        idle_secs: idle.unwrap_or_default(),
    })
}

pub(super) fn explanation(text: &str) -> (Option<String>, Vec<String>) {
    let mut summary = Vec::new();
    let mut suggestions = Vec::new();
    let mut dependencies = false;
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        // Purr uses indented bullets for both dependency alternatives and
        // changes that would let a job start. Only the latter are advice.
        if !dependencies && let Some(advice) = line.strip_prefix("- ") {
            suggestions.push(advice.to_owned());
        } else {
            if !line.starts_with("- ") {
                dependencies = line == "It waits for any one of these:";
            }
            summary.push(line);
        }
    }
    (
        (!summary.is_empty()).then(|| summary.join("\n")),
        suggestions,
    )
}

/// Decode a single line of `purr events --follow`, including non-job events
/// and cursor gaps, which require a full snapshot refresh.
///
/// # Errors
///
/// Returns an error if the JSON or required event fields are invalid.
pub fn parse_event(line: &str) -> Result<JobEvent> {
    event(&serde_json::from_str(line)?)
}

pub(super) fn event(v: &Value) -> Result<JobEvent> {
    let kind = string(&v["event"])
        .or_else(|| string(&v["kind"]))
        .context("Missing event kind")?;
    let timestamp = [&v["time"], &v["timestamp"]].into_iter().find_map(|value| {
        value.as_i64().or_else(|| {
            // Testing the upper endpoint strictly prevents a rounded
            // decimal at 2^63 from saturating to an in-range timestamp.
            let time = value.as_f64()?;
            let lower = i64::MIN as f64;
            (lower..-lower).contains(&time).then_some(time as i64)
        })
    });
    ensure!(
        timestamp.is_some() || kind == "gap",
        "Missing or out-of-range event time"
    );
    let message = string(&v["message"]).unwrap_or_else(|| {
        let mut details = vec![kind.replace('_', " ")];
        for field in ["nodes", "partition", "job_state", "reason", "cause", "mode"] {
            if let Some(value) = string(&v[field]).filter(|s| s != "None") {
                details.push(value);
            }
        }
        details.join(" · ")
    });
    Ok(JobEvent {
        timestamp: timestamp.unwrap_or_default(),
        job_id: job_id(v).unwrap_or_default(),
        kind,
        message,
    })
}
