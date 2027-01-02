// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::process::Command as TokioCommand;
use tokio::sync::RwLock;
use uuid::Uuid;
use warp::Filter;

use crate::server_auth::deny_as_rejection;
use rocolatey_lib::server::{
    JobState, JobStatus, RocoServerChocoCommandRequest, RocoServerDenyCode,
};

pub type JobStore = Arc<RwLock<HashMap<Uuid, JobState>>>;

const ALLOWED_CHOCO_COMMANDS: &[&str] = &[
    "install",
    "upgrade",
    "uninstall",
    "list",
    "search",
    "info",
    "outdated",
];

const MAX_JOBS: usize = 256;
const FINISHED_JOB_TTL: Duration = Duration::from_secs(3600);
const MAX_JOB_LOG_LINES: usize = 1000;

pub(crate) fn new_job_store() -> JobStore {
    Arc::new(RwLock::new(HashMap::new()))
}

pub(crate) fn job_store_filter(
    store: JobStore,
) -> impl Filter<Extract = (JobStore,), Error = std::convert::Infallible> + Clone {
    warp::any().map(move || store.clone())
}

/// Validate the command, register a pending job, and spawn its background execution.
pub(crate) async fn enqueue_choco_command(
    cmd: RocoServerChocoCommandRequest,
    store: &JobStore,
    request_id: &str,
) -> Result<Uuid, warp::Rejection> {
    if !ALLOWED_CHOCO_COMMANDS.contains(&cmd.command.as_str()) {
        return Err(deny_as_rejection(
            request_id,
            RocoServerDenyCode::ForbiddenOperation,
            format!("Forbidden choco command: {}", cmd.command),
            None,
        ));
    }

    let id = Uuid::new_v4();
    let job = JobState {
        id,
        status: JobStatus::Pending,
        created_at: SystemTime::now(),
        logs: Vec::new(),
        log_offset: 0,
    };
    let mut map = store.write().await;
    prune_finished_jobs(&mut map, job.created_at);
    map.insert(id, job);
    drop(map);

    tokio::spawn(run_choco_background(id, cmd, store.clone()));
    Ok(id)
}

/// Drop finished jobs older than the retention window and cap store size.
/// Active (pending/running) jobs are never evicted.
fn prune_finished_jobs(map: &mut HashMap<Uuid, JobState>, now: SystemTime) {
    map.retain(|_, job| match job.status {
        JobStatus::Pending | JobStatus::Running => true,
        JobStatus::Completed { .. } | JobStatus::Failed { .. } => now
            .duration_since(job.created_at)
            .map(|age| age < FINISHED_JOB_TTL)
            .unwrap_or(false),
    });

    while map.len() > MAX_JOBS {
        let oldest_finished = map
            .iter()
            .filter(|(_, job)| !matches!(job.status, JobStatus::Pending | JobStatus::Running))
            .min_by_key(|(_, job)| job.created_at)
            .map(|(id, _)| *id);
        match oldest_finished {
            Some(id) => {
                map.remove(&id);
            }
            None => break,
        }
    }
}

/// Append a log line while keeping the buffer bounded and tracking trimmed lines.
fn append_log(job: &mut JobState, line: String) {
    job.logs.push(line);
    if job.logs.len() > MAX_JOB_LOG_LINES {
        let drained = job.logs.len() - MAX_JOB_LOG_LINES;
        job.logs.drain(0..drained);
        job.log_offset += drained;
    }
}

async fn run_choco_background(id: Uuid, cmd: RocoServerChocoCommandRequest, store: JobStore) {
    // mark Running
    {
        let mut map = store.write().await;
        if let Some(job) = map.get_mut(&id) {
            job.status = JobStatus::Running;
            println!(" - Started job {}: {:?} {:?}", id, cmd.command, cmd.args);
        }
    }

    // spawn process and stream stdout/stderr linewise into job.logs
    let mut child = match TokioCommand::new("choco.exe")
        .arg(&cmd.command)
        .args(&cmd.args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let mut map = store.write().await;
            if let Some(job) = map.get_mut(&id) {
                let msg = format!("spawn error: {}", e);
                job.status = JobStatus::Failed { error: msg.clone() };
                append_log(job, msg);
            }
            return;
        }
    };

    // merge stdout and stderr reading tasks (simple approach: read both concurrently)
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(read_stream_into_logs(
            stdout,
            id,
            store.clone(),
        )));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(read_stream_into_logs(
            stderr,
            id,
            store.clone(),
        )));
    }

    // wait for child to exit
    let status = child.wait().await;

    // wait for readers to finish
    for r in readers {
        let _ = r.await;
    }

    match status {
        Ok(s) => {
            let code = s.code().unwrap_or(-1);
            let mut map = store.write().await;
            if let Some(job) = map.get_mut(&id) {
                job.status = JobStatus::Completed { exit_code: code };
            }
        }
        Err(e) => {
            let mut map = store.write().await;
            if let Some(job) = map.get_mut(&id) {
                let msg = format!("wait error: {}", e);
                job.status = JobStatus::Failed { error: msg.clone() };
                append_log(job, msg);
            }
        }
    }
}

// helper to read stdout/stderr lines and append to job logs
async fn read_stream_into_logs<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    stream: R,
    id: Uuid,
    store: JobStore,
) {
    let mut reader = tokio::io::BufReader::new(stream);
    loop {
        let mut buf = Vec::new();
        match tokio::io::AsyncBufReadExt::read_until(&mut reader, b'\n', &mut buf).await {
            Ok(0) => break, // stream closed
            Ok(_) => {
                // convert bytes to string, replacing invalid UTF-8 sequences
                let s = String::from_utf8_lossy(&buf);
                let line = s.trim_end_matches(['\n', '\r']).to_string();

                let mut map = store.write().await;
                if let Some(job) = map.get_mut(&id) {
                    append_log(job, line);
                }
            }
            Err(e) => {
                let mut map = store.write().await;
                if let Some(job) = map.get_mut(&id) {
                    append_log(job, format!("stream read error: {}", e));
                }
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job_with_age(id: Uuid, status: JobStatus, created_at: SystemTime) -> JobState {
        JobState {
            id,
            status,
            created_at,
            logs: Vec::new(),
            log_offset: 0,
        }
    }

    #[test]
    fn append_log_tracks_trimmed_lines() {
        let mut job = job_with_age(Uuid::new_v4(), JobStatus::Running, SystemTime::now());
        for i in 0..(MAX_JOB_LOG_LINES + 5) {
            append_log(&mut job, format!("line {}", i));
        }
        assert_eq!(job.logs.len(), MAX_JOB_LOG_LINES);
        assert_eq!(job.log_offset, 5);
        assert_eq!(job.logs[0], "line 5");
        // Client cursor for 1000 printed lines starts at index 995 in the buffer.
        let start = 1000usize.saturating_sub(job.log_offset);
        assert_eq!(job.logs[start], "line 1000");
    }

    #[test]
    fn prune_finished_jobs_evicts_expired_and_keeps_active() {
        let now = SystemTime::now();
        let mut map = HashMap::new();
        let active = Uuid::new_v4();
        let fresh = Uuid::new_v4();
        let expired = Uuid::new_v4();
        map.insert(
            active,
            job_with_age(
                active,
                JobStatus::Running,
                now - FINISHED_JOB_TTL - Duration::from_secs(10),
            ),
        );
        map.insert(
            fresh,
            job_with_age(
                fresh,
                JobStatus::Completed { exit_code: 0 },
                now - Duration::from_secs(10),
            ),
        );
        map.insert(
            expired,
            job_with_age(
                expired,
                JobStatus::Failed {
                    error: "old".into(),
                },
                now - FINISHED_JOB_TTL - Duration::from_secs(10),
            ),
        );

        prune_finished_jobs(&mut map, now);
        assert!(map.contains_key(&active));
        assert!(map.contains_key(&fresh));
        assert!(!map.contains_key(&expired));
    }

    #[test]
    fn prune_finished_jobs_caps_store_size() {
        let now = SystemTime::now();
        let mut map = HashMap::new();
        for i in 0..(MAX_JOBS + 10) {
            let id = Uuid::new_v4();
            let created_at = now - Duration::from_secs((MAX_JOBS + 10 - i) as u64);
            map.insert(
                id,
                job_with_age(id, JobStatus::Completed { exit_code: 0 }, created_at),
            );
        }
        prune_finished_jobs(&mut map, now);
        assert_eq!(map.len(), MAX_JOBS);
    }

    #[test]
    fn job_state_deserializes_without_log_offset() {
        let id = Uuid::new_v4();
        let json = serde_json::json!({
            "id": id,
            "status": "Pending",
            "created_at": SystemTime::now(),
            "logs": ["hello"]
        });
        let job: JobState = serde_json::from_value(json).expect("deserialize legacy job state");
        assert_eq!(job.log_offset, 0);
        assert_eq!(job.logs, vec!["hello"]);
    }
}
