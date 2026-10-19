use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chunk {
    pub id: usize,
    pub start: u64,
    pub end: u64,
    pub current: u64,
    pub completed: bool,
}

impl Chunk {
    pub fn new(id: usize, start: u64, end: u64) -> Self {
        Self {
            id,
            start,
            end,
            current: start,
            completed: false,
        }
    }

    /// Total size of this chunk in bytes
    pub fn total_bytes(&self) -> u64 {
        if self.end >= self.start {
            self.end - self.start + 1
        } else {
            0
        }
    }

    /// Bytes downloaded so far
    pub fn downloaded_bytes(&self) -> u64 {
        if self.completed {
            self.total_bytes()
        } else if self.current >= self.start {
            (self.current - self.start).min(self.total_bytes())
        } else {
            0
        }
    }

    /// Remaining bytes to download
    pub fn remaining_bytes(&self) -> u64 {
        self.total_bytes().saturating_sub(self.downloaded_bytes())
    }
}

/// Split a file of `total_size` bytes into `num_chunks` parts.
pub fn calculate_chunks(total_size: u64, num_chunks: usize) -> Vec<Chunk> {
    if total_size == 0 || num_chunks == 0 {
        return Vec::new();
    }

    let chunk_size = total_size / num_chunks as u64;
    let mut chunks = Vec::with_capacity(num_chunks);

    let mut start = 0u64;
    for i in 0..num_chunks {
        let end = if i == num_chunks - 1 {
            total_size - 1
        } else {
            start + chunk_size - 1
        };

        chunks.push(Chunk::new(i, start, end));
        start = end + 1;
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_chunks() {
        let chunks = calculate_chunks(100, 4);
        assert_eq!(chunks.len(), 4);
        assert_eq!((chunks[0].start, chunks[0].end), (0, 24));
        assert_eq!((chunks[1].start, chunks[1].end), (25, 49));
        assert_eq!((chunks[2].start, chunks[2].end), (50, 74));
        assert_eq!((chunks[3].start, chunks[3].end), (75, 99));

        let total: u64 = chunks.iter().map(|c| c.total_bytes()).sum();
        assert_eq!(total, 100);
    }
}
