use crate::chunk::Chunk;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadState {
    pub url: String,
    pub filename: String,
    pub total_size: u64,
    pub supports_ranges: bool,
    pub chunks: Vec<Chunk>,
}

impl DownloadState {
    pub fn new(
        url: String,
        filename: String,
        total_size: u64,
        supports_ranges: bool,
        chunks: Vec<Chunk>,
    ) -> Self {
        Self {
            url,
            filename,
            total_size,
            supports_ranges,
            chunks,
        }
    }

    pub fn state_file_path(dest_file: &Path) -> PathBuf {
        let mut path = dest_file.to_path_buf();
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        path.set_file_name(format!("{}.basildm", filename));
        path
    }

    pub fn save_to_file(&self, dest_file: &Path) -> Result<()> {
        let state_path = Self::state_file_path(dest_file);
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize download state")?;
        std::fs::write(&state_path, json)
            .with_context(|| format!("Failed to write state file: {:?}", state_path))?;
        Ok(())
    }

    pub fn load_from_file(dest_file: &Path) -> Result<Option<Self>> {
        let state_path = Self::state_file_path(dest_file);
        if !state_path.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&state_path)
            .with_context(|| format!("Failed to read state file: {:?}", state_path))?;
        let state: Self = serde_json::from_str(&content)
            .with_context(|| format!("Failed to parse state file: {:?}", state_path))?;
        Ok(Some(state))
    }

    pub fn remove_state_file(dest_file: &Path) {
        let state_path = Self::state_file_path(dest_file);
        if state_path.exists() {
            let _ = std::fs::remove_file(state_path);
        }
    }

    pub fn total_downloaded(&self) -> u64 {
        self.chunks.iter().map(|c| c.downloaded_bytes()).sum()
    }

    pub fn is_completed(&self) -> bool {
        self.chunks.iter().all(|c| c.completed)
    }
}
