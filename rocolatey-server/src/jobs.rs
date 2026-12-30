// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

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
        created_at: std::time::SystemTime::now(),
        logs: Vec::new(),
    };
    store.write().await.insert(id, job);

    tokio::spawn(run_choco_background(id, cmd, store.clone()));
    Ok(id)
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
                job.status = JobStatus::Failed {
                    error: format!("spawn error: {}", e),
                };
                job.logs.push(format!("spawn error: {}", e));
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
            "", // "stdout",
        )));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(read_stream_into_logs(
            stderr,
            id,
            store.clone(),
            "", // "stderr",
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
                job.status = JobStatus::Failed {
                    error: format!("wait error: {}", e),
                };
                job.logs.push(format!("wait error: {}", e));
            }
        }
    }
}

// helper to read stdout/stderr lines and append to job logs
async fn read_stream_into_logs<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    stream: R,
    id: Uuid,
    store: JobStore,
    label: &str,
) {
    let mut reader = tokio::io::BufReader::new(stream);
    loop {
        let mut buf = Vec::new();
        match tokio::io::AsyncBufReadExt::read_until(&mut reader, b'\n', &mut buf).await {
            Ok(0) => break, // stream closed
            Ok(_) => {
                // convert bytes to string, replacing invalid UTF-8 sequences
                let s = String::from_utf8_lossy(&buf);
                let line = s.trim_end_matches(['\n', '\r']);

                let mut map = store.write().await;
                if let Some(job) = map.get_mut(&id) {
                    let entry = if label.is_empty() {
                        line.to_string()
                    } else {
                        format!("[{}] {}", label, line)
                    };

                    job.logs.push(entry);
                    if job.logs.len() > 1000 {
                        job.logs.drain(0..(job.logs.len() - 1000));
                    }
                }
            }
            Err(e) => {
                let mut map = store.write().await;
                if let Some(job) = map.get_mut(&id) {
                    job.logs.push(format!("stream read error: {}", e));
                }
                break;
            }
        }
    }
}
