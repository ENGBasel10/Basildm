use crate::chunk::{calculate_chunks, Chunk};
use crate::downloader::Downloader;
use crate::state::DownloadState;
use eframe::egui;
use futures_util::StreamExt;
use reqwest::header::RANGE;
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

pub enum GuiCommand {
    Start {
        url: String,
        output_dir: PathBuf,
        connections: usize,
    },
    Cancel,
}

#[derive(Clone, Debug)]
pub struct ChunkUiState {
    pub id: usize,
    pub downloaded: u64,
    pub total: u64,
    pub completed: bool,
}

pub enum GuiEvent {
    Probed {
        filename: String,
        total_size: u64,
        supports_ranges: bool,
        chunks: Vec<ChunkUiState>,
    },
    Progress {
        downloaded: u64,
        speed_bps: f64,
        eta_secs: u64,
        chunks: Vec<ChunkUiState>,
    },
    Completed(PathBuf),
    Error(String),
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum ThemeMode {
    CyberTech,
    FluentClean,
}

pub struct BasilDmApp {
    theme: ThemeMode,
    url_input: String,
    connections: usize,
    save_dir: PathBuf,
    status_message: String,
    is_downloading: bool,
    is_completed: bool,
    completed_path: Option<PathBuf>,

    // File info
    filename: String,
    total_size: u64,
    supports_ranges: bool,

    // Telemetry & metrics
    downloaded_bytes: u64,
    speed_bps: f64,
    peak_speed_bps: f64,
    eta_secs: u64,
    download_start_time: Option<Instant>,
    total_elapsed_secs: u64,
    chunks: Vec<ChunkUiState>,

    // Communication
    tx_cmd: Sender<GuiCommand>,
    rx_event: Receiver<GuiEvent>,
}

impl BasilDmApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let (tx_cmd, rx_cmd) = channel::<GuiCommand>();
        let (tx_event, rx_event) = channel::<GuiEvent>();

        // Spawn background Tokio runtime thread for handling downloads
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("Failed to create Tokio runtime");

            rt.block_on(async move {
                let downloader = match Downloader::new() {
                    Ok(d) => Arc::new(d),
                    Err(e) => {
                        let _ = tx_event.send(GuiEvent::Error(format!("HTTP Client error: {}", e)));
                        return;
                    }
                };

                let cancel_flag = Arc::new(AtomicBool::new(false));

                while let Ok(cmd) = rx_cmd.recv() {
                    match cmd {
                        GuiCommand::Start {
                            url,
                            output_dir,
                            connections,
                        } => {
                            cancel_flag.store(false, Ordering::Relaxed);
                            let downloader_clone = downloader.clone();
                            let tx_event_clone = tx_event.clone();
                            let cancel_clone = cancel_flag.clone();

                            tokio::spawn(async move {
                                Self::run_download_task(
                                    downloader_clone,
                                    url,
                                    output_dir,
                                    connections,
                                    tx_event_clone,
                                    cancel_clone,
                                )
                                .await;
                            });
                        }
                        GuiCommand::Cancel => {
                            cancel_flag.store(true, Ordering::Relaxed);
                        }
                    }
                }
            });
        });

        let default_dir = dirs_downloads().unwrap_or_else(|| PathBuf::from("."));

        Self {
            theme: ThemeMode::CyberTech,
            url_input: String::new(),
            connections: 8,
            save_dir: default_dir,
            status_message: "Ready to accelerate download".to_string(),
            is_downloading: false,
            is_completed: false,
            completed_path: None,
            filename: String::new(),
            total_size: 0,
            supports_ranges: false,
            downloaded_bytes: 0,
            speed_bps: 0.0,
            peak_speed_bps: 0.0,
            eta_secs: 0,
            download_start_time: None,
            total_elapsed_secs: 0,
            chunks: Vec::new(),
            tx_cmd,
            rx_event,
        }
    }

    async fn run_download_task(
        downloader: Arc<Downloader>,
        url: String,
        output_dir: PathBuf,
        connections: usize,
        tx_event: Sender<GuiEvent>,
        cancel: Arc<AtomicBool>,
    ) {
        let probe_result = downloader.probe(&url).await;
        let (total_size, supports_ranges, filename) = match probe_result {
            Ok(res) => res,
            Err(e) => {
                let _ = tx_event.send(GuiEvent::Error(format!("Connection probe error: {:#}", e)));
                return;
            }
        };

        let dest_path = output_dir.join(&filename);

        let num_conns = if supports_ranges && total_size > 0 {
            connections.clamp(1, 32)
        } else {
            1
        };

        let chunks = if supports_ranges && total_size > 0 && num_conns > 1 {
            calculate_chunks(total_size, num_conns)
        } else {
            vec![Chunk::new(0, 0, if total_size > 0 { total_size - 1 } else { 0 })]
        };

        let chunk_ui_states: Vec<ChunkUiState> = chunks
            .iter()
            .map(|c| ChunkUiState {
                id: c.id,
                downloaded: 0,
                total: c.total_bytes(),
                completed: false,
            })
            .collect();

        let _ = tx_event.send(GuiEvent::Probed {
            filename: filename.clone(),
            total_size,
            supports_ranges,
            chunks: chunk_ui_states,
        });

        // Pre-allocate file on disk
        if total_size > 0 {
            let res = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&dest_path)
                .await;
            if let Ok(file) = res {
                let _ = file.set_len(total_size).await;
            }
        }

        let shared_downloaded = Arc::new(AtomicU64::new(0));
        let mut last_progress_time = Instant::now();
        let mut last_downloaded = 0u64;

        if supports_ranges && total_size > 0 && num_conns > 1 {
            let mut join_handles = Vec::new();
            let chunk_states = Arc::new(tokio::sync::Mutex::new(chunks));

            for (i, _) in chunk_states.lock().await.iter().enumerate() {
                let downloader_c = downloader.clone();
                let url_c = url.clone();
                let dest_path_c = dest_path.clone();
                let chunk_states_c = chunk_states.clone();
                let shared_down_c = shared_downloaded.clone();
                let cancel_c = cancel.clone();

                join_handles.push(tokio::spawn(async move {
                    Self::download_chunk_task(
                        downloader_c,
                        url_c,
                        dest_path_c,
                        i,
                        chunk_states_c,
                        shared_down_c,
                        cancel_c,
                    )
                    .await
                }));
            }

            let mut all_done = false;
            while !all_done {
                tokio::time::sleep(Duration::from_millis(80)).await;

                if cancel.load(Ordering::Relaxed) {
                    let _ = tx_event.send(GuiEvent::Error("Download stopped".to_string()));
                    return;
                }

                let cur_downloaded = shared_downloaded.load(Ordering::Relaxed);
                let elapsed = last_progress_time.elapsed().as_secs_f64();
                let speed_bps = if elapsed > 0.05 {
                    (cur_downloaded.saturating_sub(last_downloaded)) as f64 / elapsed
                } else {
                    0.0
                };
                last_downloaded = cur_downloaded;
                last_progress_time = Instant::now();

                let remaining = total_size.saturating_sub(cur_downloaded);
                let eta_secs = if speed_bps > 100.0 {
                    (remaining as f64 / speed_bps) as u64
                } else {
                    0
                };

                let lock = chunk_states.lock().await;
                let ui_chunks: Vec<ChunkUiState> = lock
                    .iter()
                    .map(|c| ChunkUiState {
                        id: c.id,
                        downloaded: c.downloaded_bytes(),
                        total: c.total_bytes(),
                        completed: c.completed,
                    })
                    .collect();
                all_done = lock.iter().all(|c| c.completed);
                drop(lock);

                let _ = tx_event.send(GuiEvent::Progress {
                    downloaded: cur_downloaded,
                    speed_bps,
                    eta_secs,
                    chunks: ui_chunks,
                });
            }

            for handle in join_handles {
                let _ = handle.await;
            }
        } else {
            // Single-stream fallback
            let client = reqwest::Client::new();
            let res = match client.get(&url).send().await {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx_event.send(GuiEvent::Error(format!("Network stream error: {:#}", e)));
                    return;
                }
            };

            let mut file = match OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&dest_path)
                .await
            {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx_event.send(GuiEvent::Error(format!("File create error: {:#}", e)));
                    return;
                }
            };

            let mut stream = res.bytes_stream();
            let mut downloaded = 0u64;

            while let Some(item) = stream.next().await {
                if cancel.load(Ordering::Relaxed) {
                    let _ = tx_event.send(GuiEvent::Error("Download stopped".to_string()));
                    return;
                }

                match item {
                    Ok(bytes) => {
                        let len = bytes.len() as u64;
                        let _ = file.write_all(&bytes).await;
                        downloaded += len;

                        let elapsed = last_progress_time.elapsed().as_secs_f64();
                        if elapsed > 0.08 {
                            let speed = (downloaded.saturating_sub(last_downloaded)) as f64 / elapsed;
                            last_downloaded = downloaded;
                            last_progress_time = Instant::now();

                            let eta = if speed > 100.0 && total_size > downloaded {
                                ((total_size - downloaded) as f64 / speed) as u64
                            } else {
                                0
                            };

                            let _ = tx_event.send(GuiEvent::Progress {
                                downloaded,
                                speed_bps: speed,
                                eta_secs: eta,
                                chunks: vec![ChunkUiState {
                                    id: 0,
                                    downloaded,
                                    total: total_size,
                                    completed: false,
                                }],
                            });
                        }
                    }
                    Err(e) => {
                        let _ = tx_event.send(GuiEvent::Error(format!("Stream error: {:#}", e)));
                        return;
                    }
                }
            }
            let _ = file.flush().await;
        }

        if cancel.load(Ordering::Relaxed) {
            let _ = tx_event.send(GuiEvent::Error("Download stopped".to_string()));
        } else {
            DownloadState::remove_state_file(&dest_path);
            let _ = tx_event.send(GuiEvent::Completed(dest_path));
        }
    }

    async fn download_chunk_task(
        _downloader: Arc<Downloader>,
        url: String,
        dest_path: PathBuf,
        chunk_idx: usize,
        chunk_states: Arc<tokio::sync::Mutex<Vec<Chunk>>>,
        shared_downloaded: Arc<AtomicU64>,
        cancel: Arc<AtomicBool>,
    ) {
        let (start, end) = {
            let lock = chunk_states.lock().await;
            let c = &lock[chunk_idx];
            (c.start, c.end)
        };

        let client = reqwest::Client::new();
        let range_header = format!("bytes={}-{}", start, end);
        let res = match client.get(&url).header(RANGE, range_header).send().await {
            Ok(r) => r,
            Err(_) => return,
        };

        let mut file = match OpenOptions::new().write(true).open(&dest_path).await {
            Ok(f) => f,
            Err(_) => return,
        };

        if file.seek(SeekFrom::Start(start)).await.is_err() {
            return;
        }

        let mut stream = res.bytes_stream();
        let mut cur_offset = start;

        while let Some(item) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return;
            }

            if let Ok(bytes) = item {
                let len = bytes.len() as u64;
                if file.write_all(&bytes).await.is_err() {
                    return;
                }
                cur_offset += len;
                shared_downloaded.fetch_add(len, Ordering::Relaxed);

                let mut lock = chunk_states.lock().await;
                if let Some(c) = lock.get_mut(chunk_idx) {
                    c.current = cur_offset;
                }
            }
        }

        let _ = file.flush().await;

        let mut lock = chunk_states.lock().await;
        if let Some(c) = lock.get_mut(chunk_idx) {
            c.current = end + 1;
            c.completed = true;
        }
    }
}

impl eframe::App for BasilDmApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Poll events
        while let Ok(event) = self.rx_event.try_recv() {
            match event {
                GuiEvent::Probed {
                    filename,
                    total_size,
                    supports_ranges,
                    chunks,
                } => {
                    self.filename = filename;
                    self.total_size = total_size;
                    self.supports_ranges = supports_ranges;
                    self.chunks = chunks;
                    self.status_message = format!("Downloading {}", self.filename);
                }
                GuiEvent::Progress {
                    downloaded,
                    speed_bps,
                    eta_secs,
                    chunks,
                } => {
                    self.downloaded_bytes = downloaded;
                    self.speed_bps = speed_bps;
                    if speed_bps > self.peak_speed_bps {
                        self.peak_speed_bps = speed_bps;
                    }
                    self.eta_secs = eta_secs;
                    self.chunks = chunks;
                }
                GuiEvent::Completed(path) => {
                    self.is_downloading = false;
                    self.is_completed = true;
                    self.completed_path = Some(path.clone());
                    if let Some(start) = self.download_start_time {
                        self.total_elapsed_secs = start.elapsed().as_secs();
                    }
                    self.status_message = format!("✓ Complete: Saved to {:?}", path.file_name().unwrap_or_default());
                }
                GuiEvent::Error(err) => {
                    self.is_downloading = false;
                    self.status_message = format!("Error: {}", err);
                }
            }
        }

        if self.is_downloading {
            ctx.request_repaint_after(Duration::from_millis(60));
        }

        // Color palettes
        let (
            bg_panel,
            card_bg,
            card_stroke,
            accent_primary,
            accent_secondary,
            accent_success,
            text_headline,
            text_muted,
            radius,
        ) = match self.theme {
            ThemeMode::CyberTech => (
                egui::Color32::from_rgb(10, 14, 22),       // deep void canvas
                egui::Color32::from_rgb(14, 20, 32),       // sleek card
                egui::Color32::from_rgb(28, 42, 66),       // high-tech stroke
                egui::Color32::from_rgb(0, 240, 255),      // electric neon cyan
                egui::Color32::from_rgb(255, 195, 0),      // gold amber
                egui::Color32::from_rgb(0, 230, 120),      // vivid emerald
                egui::Color32::from_rgb(245, 250, 255),    // headline
                egui::Color32::from_rgb(130, 155, 185),    // muted
                5.0,
            ),
            ThemeMode::FluentClean => (
                egui::Color32::from_rgb(26, 26, 26),       // Windows 11 dark canvas
                egui::Color32::from_rgb(36, 36, 36),       // card surface
                egui::Color32::from_rgb(52, 52, 52),       // subtle stroke
                egui::Color32::from_rgb(0, 120, 212),      // Fluent blue
                egui::Color32::from_rgb(160, 175, 195),    // cool gray
                egui::Color32::from_rgb(16, 137, 62),      // mint green
                egui::Color32::from_rgb(255, 255, 255),    // headline
                egui::Color32::from_rgb(165, 165, 165),    // muted
                8.0,
            ),
        };

        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = bg_panel;
        visuals.panel_fill = bg_panel;
        visuals.widgets.noninteractive.bg_fill = card_bg;
        visuals.widgets.inactive.bg_fill = card_bg;
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(
            (card_bg.r() as u16 + 12).min(255) as u8,
            (card_bg.g() as u16 + 12).min(255) as u8,
            (card_bg.b() as u16 + 18).min(255) as u8,
        );
        visuals.widgets.active.bg_fill = accent_primary;
        visuals.selection.bg_fill = accent_primary;
        visuals.widgets.noninteractive.rounding = egui::Rounding::same(radius);
        visuals.widgets.inactive.rounding = egui::Rounding::same(radius);
        visuals.widgets.hovered.rounding = egui::Rounding::same(radius);
        visuals.widgets.active.rounding = egui::Rounding::same(radius);
        ctx.set_visuals(visuals);

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);

            // ================= COMPACT HEADER =================
            ui.horizontal(|ui| {
                ui.heading(
                    egui::RichText::new("⚡ BasilDM")
                        .color(accent_primary)
                        .size(20.0)
                        .strong(),
                );
                ui.label(
                    egui::RichText::new("ACCELERATOR")
                        .color(accent_secondary)
                        .size(11.0)
                        .strong(),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.theme, ThemeMode::FluentClean, "🪟 Fluent");
                    ui.selectable_value(&mut self.theme, ThemeMode::CyberTech, "⚡ Cyber");
                    ui.add_space(10.0);

                    // Threads stepper badge
                    ui.label(egui::RichText::new("Threads:").color(text_muted).size(12.0));
                    ui.add(egui::DragValue::new(&mut self.connections).range(1..=32));
                });
            });

            ui.add_space(6.0);

            // ================= COMPACT URL INPUT BAR =================
            egui::Frame::none()
                .fill(card_bg)
                .rounding(egui::Rounding::same(radius))
                .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let can_start = !self.is_downloading && !self.url_input.trim().is_empty();

                        // Embedded URL TextEdit
                        let url_edit = egui::TextEdit::singleline(&mut self.url_input)
                            .hint_text("Paste download URL here...")
                            .desired_width(ui.available_width() - 250.0);
                        ui.add_sized([ui.available_width() - 250.0, 28.0], url_edit);

                        if ui.button("📋 Paste").clicked() {
                            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                                if let Ok(text) = clipboard.get_text() {
                                    self.url_input = text.trim().to_string();
                                }
                            }
                        }

                        if !self.is_downloading {
                            let start_btn = egui::Button::new(
                                egui::RichText::new("▶ START")
                                    .size(13.0)
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(accent_success)
                            .min_size(egui::vec2(100.0, 28.0));

                            if ui.add_enabled(can_start, start_btn).clicked() {
                                self.is_downloading = true;
                                self.is_completed = false;
                                self.downloaded_bytes = 0;
                                self.peak_speed_bps = 0.0;
                                self.download_start_time = Some(Instant::now());
                                self.status_message = "Probing server channels...".to_string();

                                let _ = self.tx_cmd.send(GuiCommand::Start {
                                    url: self.url_input.trim().to_string(),
                                    output_dir: self.save_dir.clone(),
                                    connections: self.connections,
                                });
                            }
                        } else {
                            let stop_btn = egui::Button::new(
                                egui::RichText::new("⏹ STOP")
                                    .size(13.0)
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(egui::Color32::from_rgb(215, 45, 45))
                            .min_size(egui::vec2(100.0, 28.0));

                            if ui.add(stop_btn).clicked() {
                                let _ = self.tx_cmd.send(GuiCommand::Cancel);
                            }
                        }
                    });

                    // Subline: Save path & Browse
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Save folder:").color(text_muted).size(11.0));
                        let dir_display = self
                            .save_dir
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| self.save_dir.to_string_lossy().to_string());
                        ui.label(egui::RichText::new(format!("📁 {}", dir_display)).color(accent_primary).size(11.0));

                        if ui.button("Browse").clicked() {
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.save_dir = folder;
                            }
                        }
                    });
                });

            ui.add_space(8.0);

            // ================= HERO TELEMETRY (BIG GAUGE & METRICS) =================
            if !self.filename.is_empty() || self.is_downloading || self.is_completed {
                egui::Frame::none()
                    .fill(card_bg)
                    .rounding(egui::Rounding::same(radius))
                    .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        // File Title & Range Badge
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&self.filename)
                                    .color(text_headline)
                                    .size(14.0)
                                    .strong(),
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let badge = if self.supports_ranges {
                                    egui::RichText::new(format!("⚡ {} Active Streams", self.chunks.len()))
                                        .color(accent_success)
                                        .size(11.0)
                                        .strong()
                                } else {
                                    egui::RichText::new("1 Stream (Single)").color(accent_secondary).size(11.0)
                                };
                                ui.label(badge);
                            });
                        });

                        ui.add_space(6.0);

                        // GIANT SPEED & PROGRESS DISPLAY
                        ui.horizontal(|ui| {
                            let speed_mb = self.speed_bps / 1_048_576.0;
                            let peak_mb = self.peak_speed_bps / 1_048_576.0;

                            // Left Big Gauge: Speed
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("SPEED").color(text_muted).size(10.0).strong());
                                ui.label(
                                    egui::RichText::new(format!("{:.2} MB/s", speed_mb))
                                        .color(accent_primary)
                                        .size(30.0)
                                        .strong(),
                                );
                                ui.label(egui::RichText::new(format!("Peak: {:.2} MB/s", peak_mb)).color(text_muted).size(10.0));
                            });

                            ui.add_space(35.0);

                            // Right Big Gauge: Percentage & Ratio
                            let down_mb = self.downloaded_bytes as f64 / 1_048_576.0;
                            let total_mb = self.total_size as f64 / 1_048_576.0;
                            let frac = if self.total_size > 0 {
                                (self.downloaded_bytes as f32 / self.total_size as f32).clamp(0.0, 1.0)
                            } else if self.is_completed {
                                1.0
                            } else {
                                0.0
                            };

                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("PROGRESS").color(text_muted).size(10.0).strong());
                                ui.label(
                                    egui::RichText::new(format!("{:.1}%", frac * 100.0))
                                        .color(accent_success)
                                        .size(30.0)
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new(format!("{:.1} / {:.1} MB", down_mb, total_mb))
                                        .color(text_muted)
                                        .size(10.0),
                                );
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new("TIME LEFT").color(text_muted).size(10.0).strong());
                                    let eta_text = if self.is_completed {
                                        format!("{}s total", self.total_elapsed_secs)
                                    } else if self.eta_secs > 0 {
                                        format!("{:02}:{:02}", self.eta_secs / 60, self.eta_secs % 60)
                                    } else {
                                        "--:--".to_string()
                                    };
                                    ui.label(egui::RichText::new(eta_text).color(text_headline).size(22.0).strong());
                                    ui.label(
                                        egui::RichText::new(if self.is_completed { "Finished ✓" } else { "Downloading" })
                                            .color(if self.is_completed { accent_success } else { text_muted })
                                            .size(10.0),
                                    );
                                });
                            });
                        });

                        ui.add_space(8.0);

                        // WIDE HERO PROGRESS BAR
                        let frac = if self.total_size > 0 {
                            (self.downloaded_bytes as f32 / self.total_size as f32).clamp(0.0, 1.0)
                        } else if self.is_completed {
                            1.0
                        } else {
                            0.0
                        };

                        let pb = egui::ProgressBar::new(frac)
                            .desired_height(28.0)
                            .animate(self.is_downloading)
                            .fill(if self.is_completed { accent_success } else { accent_primary });
                        ui.add(pb);

                        // If Completed, Show Open Actions
                        if self.is_completed {
                            if let Some(ref path) = self.completed_path {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    let open_folder = egui::Button::new(
                                        egui::RichText::new("📂 Open in Explorer")
                                            .size(13.0)
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(egui::Color32::from_rgb(0, 120, 212))
                                    .min_size(egui::vec2(150.0, 30.0));

                                    if ui.add(open_folder).clicked() {
                                        let _ = std::process::Command::new("explorer.exe")
                                            .arg("/select,")
                                            .arg(path)
                                            .spawn();
                                    }
                                });
                            }
                        }
                    });

                // ================= COMPACT CONNECTION PARTS (IDM SIGNATURE) =================
                if self.chunks.len() > 1 {
                    ui.add_space(6.0);
                    egui::Frame::none()
                        .fill(card_bg)
                        .rounding(egui::Rounding::same(radius))
                        .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("IDM Connection Threads:").color(text_headline).size(12.0).strong());
                                let done_count = self.chunks.iter().filter(|c| c.completed).count();
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{}/{} Channels Complete", done_count, self.chunks.len()))
                                            .color(accent_success)
                                            .size(11.0),
                                    );
                                });
                            });

                            ui.add_space(4.0);

                            egui::ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                                for chunk in &self.chunks {
                                    let chunk_frac = if chunk.total > 0 {
                                        (chunk.downloaded as f32 / chunk.total as f32).clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };

                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(format!("P{:02}", chunk.id + 1)).color(text_muted).size(10.0));
                                        ui.add_sized(
                                            [ui.available_width() - 60.0, 12.0],
                                            egui::ProgressBar::new(chunk_frac)
                                                .fill(if chunk.completed { accent_success } else { accent_primary }),
                                        );
                                        if chunk.completed {
                                            ui.label(egui::RichText::new("✓").color(accent_success).size(10.0));
                                        } else {
                                            ui.label(
                                                egui::RichText::new(format!("{:.0}%", chunk_frac * 100.0))
                                                    .color(text_muted)
                                                    .size(10.0),
                                            );
                                        }
                                    });
                                }
                            });
                        });
                }
            } else {
                // Sleek Empty State
                egui::Frame::none()
                    .fill(card_bg)
                    .rounding(egui::Rounding::same(radius))
                    .stroke(egui::Stroke::new(1.0_f32, card_stroke))
                    .inner_margin(egui::Margin::symmetric(20.0, 24.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading(
                                egui::RichText::new("⚡ Ready to Maximize Network Speed")
                                    .color(accent_primary)
                                    .size(16.0)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("Paste a direct download URL above and click START.\nBasilDM partitions the file across parallel connections for instant acceleration.")
                                    .color(text_muted)
                                    .size(12.0),
                            );
                        });
                    });
            }

            // ================= COMPACT FOOTER =================
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(2.0);
                ui.separator();
                ui.horizontal(|ui| {
                    let indicator_color = if self.is_completed {
                        accent_success
                    } else if self.is_downloading {
                        accent_primary
                    } else if self.status_message.starts_with("Error") {
                        egui::Color32::from_rgb(255, 75, 75)
                    } else {
                        text_muted
                    };

                    ui.label(egui::RichText::new("●").color(indicator_color).size(10.0));
                    ui.label(egui::RichText::new(&self.status_message).color(text_headline).size(11.0));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("Zero Bloat · Pure Rust")
                                .color(text_muted)
                                .size(10.0),
                        );
                    });
                });
            });
        });
    }
}

fn dirs_downloads() -> Option<PathBuf> {
    if let Ok(home) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(home).join("Downloads");
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn launch_gui() -> Result<(), eframe::Error> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([620.0, 420.0])
            .with_min_inner_size([540.0, 360.0])
            .with_title("BasilDM - Fast Download Accelerator")
            .with_resizable(true),
        ..Default::default()
    };

    eframe::run_native(
        "BasilDM",
        native_options,
        Box::new(|cc| Ok(Box::new(BasilDmApp::new(cc)))),
    )
}
