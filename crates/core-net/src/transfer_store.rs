//! Resumable transfer journal (ARCHITECTURE §5.5).
//!
//! One small JSON file per transfer records the chunk bitmap, the expected
//! BLAKE3 root and the temporary output path. A reconnect can therefore resume
//! at the first missing chunk instead of restarting the file.

use crate::error::NetError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Journal entry for one transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferJournal {
    /// Transfer identifier (uuid v7 string).
    pub transfer_id: String,
    /// `pc_to_phone` or `phone_to_pc`.
    pub direction: String,
    /// Peer device id.
    pub peer_id: String,
    /// Final destination path.
    pub path: String,
    /// Bytes expected in total.
    pub total_size: u64,
    /// Chunk size used by the sender.
    pub chunk_size: u32,
    /// Expected BLAKE3 root of the whole file, or empty when not yet known.
    pub blake3_root: String,
    /// Bitmap of received chunks, 64 chunks per word.
    pub received_bitmap: Vec<u64>,
    /// Temporary file while the transfer is in flight.
    pub temp_path: String,
    /// Last update, unix milliseconds.
    pub updated_unix_ms: u64,
}

impl TransferJournal {
    /// Number of chunks the file is split into.
    #[must_use]
    pub fn chunk_count(&self) -> u64 {
        if self.chunk_size == 0 {
            0
        } else {
            self.total_size.div_ceil(u64::from(self.chunk_size))
        }
    }

    /// Mark a chunk as received.
    pub fn mark_chunk(&mut self, index: u64) {
        let word = usize::try_from(index / 64).unwrap_or(usize::MAX);
        if word == usize::MAX {
            return;
        }
        if self.received_bitmap.len() <= word {
            self.received_bitmap.resize(word + 1, 0);
        }
        self.received_bitmap[word] |= 1u64 << (index % 64);
    }

    /// Check whether a chunk is already on disk.
    #[must_use]
    pub fn has_chunk(&self, index: u64) -> bool {
        let word = match usize::try_from(index / 64) {
            Ok(word) => word,
            Err(_) => return false,
        };
        self.received_bitmap
            .get(word)
            .is_some_and(|bits| bits & (1u64 << (index % 64)) != 0)
    }

    /// Chunk indices still missing, in ascending order.
    #[must_use]
    pub fn missing_chunks(&self) -> Vec<u64> {
        (0..self.chunk_count())
            .filter(|index| !self.has_chunk(*index))
            .collect()
    }

    /// True when every chunk is present.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.missing_chunks().is_empty()
    }
}

/// Directory of transfer journals.
#[derive(Debug, Clone)]
pub struct TransferStore {
    directory: PathBuf,
}

impl TransferStore {
    /// Create the directory if needed.
    pub fn new(directory: impl AsRef<Path>) -> Result<Self, NetError> {
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory)
            .map_err(|err| NetError::Storage(format!("create {}: {err}", directory.display())))?;
        Ok(Self { directory })
    }

    /// Directory backing this store.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Insert or update a journal entry.
    pub fn save(&self, journal: &TransferJournal) -> Result<(), NetError> {
        let path = self.path_for(&journal.transfer_id)?;
        let mut journal = journal.clone();
        journal.updated_unix_ms = now_unix_ms();
        let encoded = serde_json::to_vec_pretty(&journal)
            .map_err(|err| NetError::Storage(format!("encode journal: {err}")))?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, &encoded)
            .map_err(|err| NetError::Storage(format!("write {}: {err}", temp.display())))?;
        fs::rename(&temp, &path)
            .map_err(|err| NetError::Storage(format!("rename {}: {err}", path.display())))?;
        Ok(())
    }

    /// Load one journal if it exists.
    pub fn load(&self, transfer_id: &str) -> Result<Option<TransferJournal>, NetError> {
        let path = self.path_for(transfer_id)?;
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|err| NetError::Storage(format!("decode {}: {err}", path.display()))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(NetError::Storage(format!("read {}: {err}", path.display()))),
        }
    }

    /// Remove one journal.
    pub fn remove(&self, transfer_id: &str) -> Result<(), NetError> {
        let path = self.path_for(transfer_id)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(NetError::Storage(format!("remove {}: {err}", path.display()))),
        }
    }

    /// All journals in the store.
    pub fn list(&self) -> Result<Vec<TransferJournal>, NetError> {
        let mut out = Vec::new();
        let entries = fs::read_dir(&self.directory)
            .map_err(|err| NetError::Storage(format!("list journals: {err}")))?;
        for entry in entries {
            let entry = entry.map_err(|err| NetError::Storage(format!("dir entry: {err}")))?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let bytes = fs::read(&path)
                .map_err(|err| NetError::Storage(format!("read {}: {err}", path.display())))?;
            match serde_json::from_slice::<TransferJournal>(&bytes) {
                Ok(journal) => out.push(journal),
                Err(_) => continue,
            }
        }
        out.sort_by_key(|journal| journal.transfer_id.clone());
        Ok(out)
    }

    /// Remove journals older than `ttl`.
    pub fn prune_expired(&self, ttl: Duration) -> Result<usize, NetError> {
        let cutoff = SystemTime::now()
            .checked_sub(ttl)
            .unwrap_or(UNIX_EPOCH)
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let mut removed = 0usize;
        for journal in self.list()? {
            if journal.updated_unix_ms < cutoff {
                self.remove(&journal.transfer_id)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    fn path_for(&self, transfer_id: &str) -> Result<PathBuf, NetError> {
        if transfer_id.is_empty()
            || !transfer_id
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() || ch == '-')
        {
            return Err(NetError::InvalidField("transfer_id"));
        }
        Ok(self.directory.join(format!("{transfer_id}.json")))
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal() -> TransferJournal {
        TransferJournal {
            transfer_id: "0190b7c4-0000-7000-8000-000000000001".to_owned(),
            direction: "phone_to_pc".to_owned(),
            peer_id: "00ff11aa".to_owned(),
            path: "/tmp/photo.jpg".to_owned(),
            total_size: 3 * 1024 * 1024 + 17,
            chunk_size: 1024 * 1024,
            blake3_root: "abc".to_owned(),
            received_bitmap: Vec::new(),
            temp_path: "/tmp/photo.jpg.part".to_owned(),
            updated_unix_ms: 0,
        }
    }

    #[test]
    fn chunk_bitmap_tracks_progress() {
        let mut entry = journal();
        assert_eq!(entry.chunk_count(), 4);
        assert_eq!(entry.missing_chunks(), vec![0, 1, 2, 3]);
        entry.mark_chunk(0);
        entry.mark_chunk(3);
        entry.mark_chunk(70);
        assert!(entry.has_chunk(0));
        assert!(!entry.has_chunk(1));
        assert_eq!(entry.missing_chunks(), vec![1, 2]);
        assert!(!entry.is_complete());
        entry.mark_chunk(1);
        entry.mark_chunk(2);
        assert!(entry.is_complete());
    }

    #[test]
    fn saves_loads_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let store = TransferStore::new(dir.path()).unwrap();
        let entry = journal();
        store.save(&entry).unwrap();
        let loaded = store.load(&entry.transfer_id).unwrap().unwrap();
        assert_eq!(loaded.transfer_id, entry.transfer_id);
        assert_eq!(loaded.total_size, entry.total_size);
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(store.prune_expired(Duration::from_secs(3600)).unwrap(), 0);
        store.remove(&entry.transfer_id).unwrap();
        assert!(store.load(&entry.transfer_id).unwrap().is_none());
    }

    #[test]
    fn rejects_path_traversal_in_transfer_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = TransferStore::new(dir.path()).unwrap();
        assert!(store.load("../../etc/passwd").is_err());
        assert!(store.load("").is_err());
    }
}
