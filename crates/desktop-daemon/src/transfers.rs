//! Transfer queue for files and photos.
//!
//! One worker moves one file at a time, in the order the jobs arrived. Every
//! snapshot carries the list with its progress, so the window only polls; it
//! never keeps transfer state of its own.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Finished entries kept before the oldest ones are dropped.
const MAX_FINISHED: usize = 20;

/// Where one transfer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferState {
    /// Waiting for its turn.
    Queued,
    /// Moving bytes now.
    Running,
    /// Finished; `result` holds the saved path.
    Done,
    /// Stopped by an error; `error` says why.
    Failed,
    /// Stopped by the user.
    Cancelled,
}

impl TransferState {
    fn finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// One transfer as the window sees it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferView {
    /// Opaque id, kept across retries.
    pub id: String,
    /// `upload`, `download` or `photo`.
    pub kind: String,
    /// File or photo name.
    pub name: String,
    /// Folder on the phone or on the PC.
    pub detail: String,
    /// Total bytes; 0 when the phone did not say.
    pub total_bytes: u64,
    /// Bytes moved so far.
    pub done_bytes: u64,
    /// Current state.
    pub state: TransferState,
    /// Failure reason when `state` is `failed`.
    pub error: String,
    /// Saved path when `state` is `done`.
    pub result: String,
    /// When the entry was added, Unix milliseconds.
    pub added_at_unix_ms: u64,
}

/// What a transfer must do.
#[derive(Debug, Clone)]
pub enum TransferJob {
    /// Copy one desktop file to a phone folder.
    Upload {
        /// Absolute path on this PC.
        local_path: String,
        /// Folder on the phone.
        target_dir: String,
    },
    /// Copy one phone file to the PC.
    Download {
        /// Absolute path on the phone.
        path: String,
        /// Chosen file path; empty uses Downloads\LinkForge.
        save_to: String,
    },
    /// Copy one original photo to the PC.
    Photo {
        /// MediaStore id.
        media_id: i64,
        /// File name without folders.
        name: String,
        /// Chosen file path; empty uses Downloads\LinkForge.
        save_to: String,
    },
}

#[derive(Debug)]
struct Entry {
    view: TransferView,
    job: TransferJob,
    cancel: Arc<AtomicBool>,
}

/// Waiting, running and recent transfers, oldest first.
#[derive(Debug, Default)]
pub struct TransferQueue {
    entries: Vec<Entry>,
    next_id: u64,
}

impl TransferQueue {
    /// Add one job at the end of the queue.
    pub fn push(
        &mut self,
        job: TransferJob,
        kind: &str,
        name: String,
        detail: String,
        total_bytes: u64,
        added_at_unix_ms: u64,
    ) {
        self.next_id = self.next_id.saturating_add(1);
        let id = format!("t{}", self.next_id);
        self.entries.push(Entry {
            view: TransferView {
                id,
                kind: kind.to_owned(),
                name,
                detail,
                total_bytes,
                done_bytes: 0,
                state: TransferState::Queued,
                error: String::new(),
                result: String::new(),
                added_at_unix_ms,
            },
            job,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        self.prune();
    }

    /// Copies for the window, oldest first.
    pub fn views(&self) -> Vec<TransferView> {
        self.entries
            .iter()
            .map(|entry| entry.view.clone())
            .collect()
    }

    /// True when a job is still waiting for the worker.
    pub fn has_queued(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.view.state == TransferState::Queued)
    }

    /// Take the oldest waiting job and mark it as running.
    pub fn next(&mut self) -> Option<(String, TransferJob, Arc<AtomicBool>)> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.view.state == TransferState::Queued)?;
        entry.view.state = TransferState::Running;
        Some((
            entry.view.id.clone(),
            entry.job.clone(),
            Arc::clone(&entry.cancel),
        ))
    }

    /// Ask a queued or running transfer to stop.
    pub fn cancel(&mut self, id: &str) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.view.id == id) else {
            return false;
        };
        match entry.view.state {
            TransferState::Queued => {
                entry.cancel.store(true, Ordering::Relaxed);
                entry.view.state = TransferState::Cancelled;
                true
            }
            TransferState::Running => {
                entry.cancel.store(true, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// Record how many bytes have moved.
    pub fn set_progress(&mut self, id: &str, done_bytes: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.view.id == id) {
            if entry.view.state == TransferState::Running {
                entry.view.done_bytes = done_bytes;
            }
        }
    }

    /// Mark one transfer as finished and keep its saved path.
    pub fn finish_done(&mut self, id: &str, result: String) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.view.id == id) {
            entry.view.state = TransferState::Done;
            entry.view.result = result;
            if entry.view.total_bytes > 0 && entry.view.done_bytes < entry.view.total_bytes {
                entry.view.done_bytes = entry.view.total_bytes;
            }
        }
        self.prune();
    }

    /// Mark one transfer as failed with the reason.
    pub fn finish_failed(&mut self, id: &str, error: String) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.view.id == id) {
            entry.view.state = TransferState::Failed;
            entry.view.error = error;
        }
        self.prune();
    }

    /// Mark one transfer as cancelled by the user.
    pub fn finish_cancelled(&mut self, id: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.view.id == id) {
            entry.view.state = TransferState::Cancelled;
        }
        self.prune();
    }

    /// Put a failed or cancelled transfer back at the end of the queue.
    pub fn retry(&mut self, id: &str, added_at_unix_ms: u64) -> Option<TransferJob> {
        let index = self.entries.iter().position(|entry| {
            entry.view.id == id
                && matches!(
                    entry.view.state,
                    TransferState::Failed | TransferState::Cancelled
                )
        })?;
        let mut entry = self.entries.remove(index);
        entry.cancel = Arc::new(AtomicBool::new(false));
        entry.view.state = TransferState::Queued;
        entry.view.done_bytes = 0;
        entry.view.error.clear();
        entry.view.result.clear();
        entry.view.added_at_unix_ms = added_at_unix_ms;
        let job = entry.job.clone();
        self.entries.push(entry);
        Some(job)
    }

    /// Remove finished transfers; waiting and running ones stay.
    pub fn clear_finished(&mut self) {
        self.entries.retain(|entry| !entry.view.state.finished());
    }

    fn prune(&mut self) {
        while self
            .entries
            .iter()
            .filter(|entry| entry.view.state.finished())
            .count()
            > MAX_FINISHED
        {
            let Some(index) = self
                .entries
                .iter()
                .position(|entry| entry.view.state.finished())
            else {
                break;
            };
            self.entries.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upload(name: &str) -> TransferJob {
        TransferJob::Upload {
            local_path: format!("/tmp/{name}"),
            target_dir: "/storage/emulated/0/Download".to_owned(),
        }
    }

    #[test]
    fn queued_jobs_run_in_order_and_keep_progress() {
        let mut queue = TransferQueue::default();
        queue.push(
            upload("a.txt"),
            "upload",
            "a.txt".to_owned(),
            "/phone".to_owned(),
            100,
            1,
        );
        queue.push(
            upload("b.txt"),
            "upload",
            "b.txt".to_owned(),
            "/phone".to_owned(),
            200,
            2,
        );

        assert!(queue.has_queued());
        let (first, _, _) = queue.next().unwrap();
        queue.set_progress(&first, 40);
        let views = queue.views();
        assert_eq!(views[0].id, first);
        assert_eq!(views[0].state, TransferState::Running);
        assert_eq!(views[0].done_bytes, 40);
        assert_eq!(views[1].state, TransferState::Queued);

        queue.finish_done(&first, "C:/out/a.txt".to_owned());
        let (second, _, cancel_second) = queue.next().unwrap();
        assert_eq!(second, "t2");
        assert!(queue.cancel(&second));
        assert!(cancel_second.load(Ordering::Relaxed));
        assert!(!queue.cancel(&first));

        let views = queue.views();
        assert_eq!(views[0].state, TransferState::Done);
        assert_eq!(views[0].done_bytes, 100);
        assert_eq!(views[0].result, "C:/out/a.txt");
        assert_eq!(views[1].state, TransferState::Running);
        assert!(queue.next().is_none());
    }

    #[test]
    fn cancelling_a_waiting_job_skips_it() {
        let mut queue = TransferQueue::default();
        queue.push(
            upload("a.txt"),
            "upload",
            "a.txt".to_owned(),
            String::new(),
            10,
            1,
        );
        let id = queue.views()[0].id.clone();
        assert!(queue.cancel(&id));
        assert_eq!(queue.views()[0].state, TransferState::Cancelled);
        assert!(!queue.has_queued());
        assert!(queue.next().is_none());
    }

    #[test]
    fn a_retry_goes_to_the_end_and_clears_the_error() {
        let mut queue = TransferQueue::default();
        queue.push(
            upload("a.txt"),
            "upload",
            "a.txt".to_owned(),
            String::new(),
            10,
            1,
        );
        queue.push(
            upload("b.txt"),
            "upload",
            "b.txt".to_owned(),
            String::new(),
            10,
            2,
        );
        let (id, _, cancel) = queue.next().unwrap();
        assert_eq!(id, "t1");
        queue.set_progress(&id, 5);
        queue.finish_failed(&id, "no space".to_owned());

        assert!(queue.retry(&id, 9).is_some());
        let views = queue.views();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].id, "t2");
        assert_eq!(views[1].id, "t1");
        assert_eq!(views[1].state, TransferState::Queued);
        assert_eq!(views[1].done_bytes, 0);
        assert!(views[1].error.is_empty());
        assert_eq!(views[1].added_at_unix_ms, 9);
        assert!(!cancel.load(Ordering::Relaxed));

        let (next_id, _, _) = queue.next().unwrap();
        assert_eq!(next_id, "t2");
        queue.finish_done(&next_id, "/ok".to_owned());
        let (retried, _, _) = queue.next().unwrap();
        assert_eq!(retried, "t1");
        queue.finish_done(&retried, "/ok".to_owned());
        assert!(queue.retry(&retried, 10).is_none());
    }

    #[test]
    fn finished_entries_are_capped_and_can_be_cleared() {
        let mut queue = TransferQueue::default();
        for index in 0..MAX_FINISHED + 3 {
            queue.push(
                upload(&format!("{index}.txt")),
                "upload",
                format!("{index}.txt"),
                String::new(),
                1,
                index as u64,
            );
            let (id, _, _) = queue.next().unwrap();
            queue.finish_done(&id, "/x".to_owned());
        }
        let views = queue.views();
        assert_eq!(views.len(), MAX_FINISHED);
        assert_eq!(views[0].name, "3.txt");

        queue.push(
            upload("live.txt"),
            "upload",
            "live.txt".to_owned(),
            String::new(),
            1,
            99,
        );
        queue.clear_finished();
        let views = queue.views();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].name, "live.txt");
    }

    #[test]
    fn a_view_serializes_in_camel_case() {
        let mut queue = TransferQueue::default();
        queue.push(
            upload("a.txt"),
            "upload",
            "a.txt".to_owned(),
            "/phone".to_owned(),
            10,
            1,
        );
        let (id, _, _) = queue.next().unwrap();
        queue.set_progress(&id, 4);
        let value = serde_json::to_value(&queue.views()[0]).unwrap();
        assert_eq!(value["state"], "running");
        assert_eq!(value["totalBytes"], 10);
        assert_eq!(value["doneBytes"], 4);
        assert_eq!(value["addedAtUnixMs"], 1);
    }
}
