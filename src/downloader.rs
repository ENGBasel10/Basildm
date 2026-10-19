use crate::chunk::calculate_chunks;
use crate::state::DownloadState;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, RANGE, USER_AGENT};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs::OpenOptions;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Mutex;
use url::Url;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 BasilDM/0.1";

pub struct DownloadOptions {
    pub url: String,
    pub output: Option<PathBuf>,
    pub connections: usize,
    pub resume: bool,
    pub show_chunks: bool,
}

pub struct Downloader {
    client: reqwest::Client,
}

impl Downloader {
    pub fn new() -> Result<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));

        let client = reqwest::Client::builder()
            .default_headers(default_headers)
            .redirect(reqwest::redirect::Policy::limited(10))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build()
            .context("Failed to build HTTP client")?;

        Ok(Self { client })
    }

    /// Probe URL to detect total size, range support, and suggested filename.
    pub async fn probe(&self, url: &str) -> Result<(u64, bool, String)> {
        println!("\x1b[1;36m[i] Probing URL:\x1b[0m {}", url);

        // Try HEAD first
        let head_res = self.client.head(url).send().await;
        if let Ok(res) = head_res {
            if res.status().is_success() {
                let headers = res.headers();
                let filename = Self::extract_filename(headers, url);
                let supports_ranges = headers
                    .get(ACCEPT_RANGES)
                    .and_then(|v| v.to_str().ok())
                    .map(|v| v.to_lowercase().contains("bytes"))
                    .unwrap_or(false);

                let content_length = headers
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);

                if content_length > 0 {
                    return Ok((content_length, supports_ranges, filename));
                }
            }
        }

        // Fallback: Test with a small GET Range request
        let range_res = self
            .client
            .get(url)
            .header(RANGE, "bytes=0-0")
            .send()
            .await
            .context("Failed to send probe request")?;

        let status = range_res.status();
        let headers = range_res.headers();
        let filename = Self::extract_filename(headers, url);

        let supports_ranges = status == reqwest::StatusCode::PARTIAL_CONTENT;

        let total_size = if let Some(content_range) = headers.get("content-range").and_then(|v| v.to_str().ok()) {
            // Format: "bytes 0-0/1234567"
            if let Some(slash_pos) = content_range.rfind('/') {
                content_range[slash_pos + 1..].trim().parse::<u64>().unwrap_or(0)
            } else {
                0
            }
        } else {
            headers
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
        };

        Ok((total_size, supports_ranges, filename))
    }

    fn extract_filename(headers: &HeaderMap, url: &str) -> String {
        // 1. Try Content-Disposition
        if let Some(cd) = headers.get(CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()) {
            if let Some(name) = cd.split("filename=").nth(1) {
                let clean = name.trim().trim_matches('"').trim_matches('\'');
                if !clean.is_empty() {
                    return clean.to_string();
                }
            }
        }

        // 2. Try URL path
        if let Ok(parsed) = Url::parse(url) {
            if let Some(segments) = parsed.path_segments() {
                if let Some(last) = segments.last() {
                    let decoded = urlencoding_decode(last);
                    if !decoded.is_empty() && decoded != "/" {
                        return decoded;
                    }
                }
            }
        }

        "downloaded_file".to_string()
    }

    pub async fn start_download(&self, opts: DownloadOptions) -> Result<()> {
        let (total_size, supports_ranges, suggested_name) = self.probe(&opts.url).await?;

        let dest_path = if let Some(ref out) = opts.output {
            if out.is_dir() {
                out.join(suggested_name)
            } else {
                out.clone()
            }
        } else {
            PathBuf::from(suggested_name)
        };

        println!("\x1b[1;32m[+] File:\x1b[0m {:?}", dest_path.file_name().unwrap_or_default());
        if total_size > 0 {
            println!(
                "\x1b[1;32m[+] Size:\x1b[0m {:.2} MB ({} bytes)",
                total_size as f64 / (1024.0 * 1024.0),
                total_size
            );
        } else {
            println!("\x1b[1;33m[!] Size:\x1b[0m Unknown (Streaming mode)");
        }
        println!(
            "\x1b[1;32m[+] Multi-connection (Ranges):\x1b[0m {}",
            if supports_ranges { "Supported (Enabled)" } else { "Not supported (Single-connection)" }
        );

        if supports_ranges && total_size > 0 && opts.connections > 1 {
            self.download_multithreaded(opts, dest_path, total_size).await
        } else {
            self.download_single(opts, dest_path, total_size).await
        }
    }

    async fn download_multithreaded(
        &self,
        opts: DownloadOptions,
        dest_path: PathBuf,
        total_size: u64,
    ) -> Result<()> {
        let num_connections = opts.connections.clamp(1, 32);

        // Resume or initialize state
        let state = if opts.resume {
            if let Ok(Some(existing)) = DownloadState::load_from_file(&dest_path) {
                if existing.total_size == total_size && existing.url == opts.url {
                    println!("\x1b[1;32m[+] Resuming previous download session...\x1b[0m");
                    existing
                } else {
                    DownloadState::new(
                        opts.url.clone(),
                        dest_path.to_string_lossy().to_string(),
                        total_size,
                        true,
                        calculate_chunks(total_size, num_connections),
                    )
                }
            } else {
                DownloadState::new(
                    opts.url.clone(),
                    dest_path.to_string_lossy().to_string(),
                    total_size,
                    true,
                    calculate_chunks(total_size, num_connections),
                )
            }
        } else {
            DownloadState::new(
                opts.url.clone(),
                dest_path.to_string_lossy().to_string(),
                total_size,
                true,
                calculate_chunks(total_size, num_connections),
            )
        };

        // Pre-allocate destination file
        {
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&dest_path)
                .await
                .with_context(|| format!("Failed to create destination file: {:?}", dest_path))?;
            file.set_len(total_size)
                .await
                .context("Failed to pre-allocate file length")?;
        }

        let mp = MultiProgress::new();

        // Main overall progress bar
        let main_style = ProgressStyle::default_bar()
            .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({percent}%) | {bytes_per_sec} | ETA: {eta}")?
            .progress_chars("#>-");

        let main_pb = mp.add(ProgressBar::new(total_size));
        main_pb.set_style(main_style);
        main_pb.set_position(state.total_downloaded());

        // Setup individual chunk bars if requested
        let chunk_pbs: Vec<Option<ProgressBar>> = if opts.show_chunks {
            state
                .chunks
                .iter()
                .map(|c| {
                    let style = ProgressStyle::default_bar()
                        .template("  Part {prefix:>2}: [{bar:25.yellow/dim}] {percent:>3}% ({bytes_per_sec})")
                        .unwrap_or_else(|_| ProgressStyle::default_bar());
                    let pb = mp.add(ProgressBar::new(c.total_bytes()));
                    pb.set_style(style);
                    pb.set_prefix(c.id.to_string());
                    pb.set_position(c.downloaded_bytes());
                    Some(pb)
                })
                .collect()
        } else {
            vec![None; state.chunks.len()]
        };

        let shared_state = Arc::new(Mutex::new(state));
        let dest_path_clone = dest_path.clone();
        let total_downloaded_atomic = Arc::new(AtomicU64::new(shared_state.lock().await.total_downloaded()));

        // Spawn chunk worker tasks
        let mut tasks = Vec::new();
        for (i, chunk) in shared_state.lock().await.chunks.iter().enumerate() {
            if chunk.completed {
                continue;
            }

            let client = self.client.clone();
            let url = opts.url.clone();
            let dest_path = dest_path.clone();
            let chunk_id = chunk.id;
            let start = chunk.current;
            let end = chunk.end;
            let main_pb = main_pb.clone();
            let chunk_pb = chunk_pbs[i].clone();
            let shared_state = shared_state.clone();
            let total_downloaded = total_downloaded_atomic.clone();

            tasks.push(tokio::spawn(async move {
                Self::download_chunk(
                    client,
                    url,
                    dest_path,
                    chunk_id,
                    start,
                    end,
                    main_pb,
                    chunk_pb,
                    shared_state,
                    total_downloaded,
                )
                .await
            }));
        }

        // Wait for all chunk tasks
        for task in tasks {
            task.await
                .context("Chunk worker task panicked")??;
        }

        main_pb.finish_with_message("Download completed successfully!");

        // Remove .basildm state file on successful download
        DownloadState::remove_state_file(&dest_path_clone);
        println!("\n\x1b[1;32m[✓] Completed: {:?}\x1b[0m\n", dest_path_clone);

        Ok(())
    }

    async fn download_chunk(
        client: reqwest::Client,
        url: String,
        dest_path: PathBuf,
        chunk_id: usize,
        mut current_offset: u64,
        end_offset: u64,
        main_pb: ProgressBar,
        chunk_pb: Option<ProgressBar>,
        shared_state: Arc<Mutex<DownloadState>>,
        total_downloaded: Arc<AtomicU64>,
    ) -> Result<()> {
        if current_offset > end_offset {
            let mut state = shared_state.lock().await;
            if let Some(c) = state.chunks.get_mut(chunk_id) {
                c.completed = true;
            }
            return Ok(());
        }

        let range_header = format!("bytes={}-{}", current_offset, end_offset);
        let res = client
            .get(&url)
            .header(RANGE, range_header)
            .send()
            .await
            .with_context(|| format!("Failed to request chunk {}", chunk_id))?;

        if !res.status().is_success() && res.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            bail!("Chunk {} returned error status: {}", chunk_id, res.status());
        }

        let mut file = OpenOptions::new()
            .write(true)
            .open(&dest_path)
            .await
            .with_context(|| format!("Chunk {} failed to open destination file", chunk_id))?;

        file.seek(SeekFrom::Start(current_offset))
            .await
            .context("Failed to seek to chunk offset")?;

        let mut stream = res.bytes_stream();
        let mut last_save = tokio::time::Instant::now();

        while let Some(item) = stream.next().await {
            let bytes = item.with_context(|| format!("Error streaming bytes in chunk {}", chunk_id))?;
            file.write_all(&bytes).await?;

            let len = bytes.len() as u64;
            current_offset += len;
            total_downloaded.fetch_add(len, Ordering::Relaxed);

            main_pb.inc(len);
            if let Some(ref pb) = chunk_pb {
                pb.inc(len);
            }

            // Periodic state save every 3 seconds
            if last_save.elapsed() > Duration::from_secs(3) {
                last_save = tokio::time::Instant::now();
                let mut state = shared_state.lock().await;
                if let Some(c) = state.chunks.get_mut(chunk_id) {
                    c.current = current_offset;
                }
                let _ = state.save_to_file(&dest_path);
            }
        }

        file.flush().await?;

        // Mark completed in state
        {
            let mut state = shared_state.lock().await;
            if let Some(c) = state.chunks.get_mut(chunk_id) {
                c.current = current_offset;
                c.completed = true;
            }
            let _ = state.save_to_file(&dest_path);
        }

        if let Some(ref pb) = chunk_pb {
            pb.finish();
        }

        Ok(())
    }

    async fn download_single(
        &self,
        opts: DownloadOptions,
        dest_path: PathBuf,
        total_size: u64,
    ) -> Result<()> {
        let res = self
            .client
            .get(&opts.url)
            .send()
            .await
            .context("Failed to start download stream")?;

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&dest_path)
            .await
            .with_context(|| format!("Failed to create destination file: {:?}", dest_path))?;

        let pb = ProgressBar::new(if total_size > 0 { total_size } else { 0 });
        let style = if total_size > 0 {
            ProgressStyle::default_bar()
                .template("{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {bytes}/{total_bytes} ({percent}%) | {bytes_per_sec} | ETA: {eta}")?
                .progress_chars("#>-")
        } else {
            ProgressStyle::default_spinner()
                .template("{spinner:.green} [{elapsed_precise}] {bytes} downloaded | {bytes_per_sec}")?
        };
        pb.set_style(style);

        let mut stream = res.bytes_stream();
        while let Some(item) = stream.next().await {
            let bytes = item.context("Error streaming file content")?;
            file.write_all(&bytes).await?;
            pb.inc(bytes.len() as u64);
        }

        file.flush().await?;
        pb.finish_with_message("Download completed!");

        println!("\n\x1b[1;32m[✓] Completed: {:?}\x1b[0m\n", dest_path);
        Ok(())
    }
}

fn urlencoding_decode(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if hex.len() == 2 {
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    result.push(byte as char);
                    continue;
                }
            }
            result.push('%');
            result.push_str(&hex);
        } else {
            result.push(c);
        }
    }
    result
}
