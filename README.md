# ⚡ BasilDM (Basil Download Manager)

[![Rust](https://img.shields.io/badge/language-Rust_2024-orange.svg?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/platform-Windows_10_|_11-blue.svg?style=flat-square&logo=windows)](https://www.microsoft.com/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg?style=flat-square)](LICENSE)
[![Zero Telemetry](https://img.shields.io/badge/telemetry-zero-brightgreen.svg?style=flat-square)](PRODUCT.md)

**BasilDM** is a high-performance, memory-safe download accelerator written in Rust, inspired by the multi-connection architecture of Internet Download Manager (IDM). It features a sleek desktop GUI (with switchable Cyber and Fluent themes) as well as a full-featured terminal CLI.

---

## 🌟 Key Features

- **Multi-Connection Range Acceleration:** Partitions files into up to 32 concurrent HTTP streams (`Range: bytes=start-end`) to saturate available network bandwidth.
- **In-Place File Allocation:** Instantly pre-allocates file bounds on disk and writes streams directly to their byte offsets without expensive post-download file merging.
- **Dynamic Probing & Safe Fallback:** Automatically probes servers for range support; falls back to single-stream downloading if the server doesn't support ranges.
- **Session State & Resume (`.basildm`):** Fault-tolerant state persistence allows resuming interrupted downloads without redownloading completed parts.
- **Dual Visual Themes:**
  - **⚡ Cyber Tech:** High-contrast dark theme with neon cyan, emerald, and amber thread telemetry.
  - **🪟 Fluent Clean:** Calm Windows 11 slate design with smooth corners and native styling.
- **IDM Connection Meters:** Real-time visual monitoring of every active connection channel and its individual progress.
- **Zero Bloat & Zero Telemetry:** Pure native executable with zero background services, ads, or tracking.

---

## 🖥️ User Interface Preview

```
┌──────────────────────────────────────────────────────────┐
│ ⚡ BasilDM ACCELERATOR                 [Threads: 8] [🪟|⚡]│
├──────────────────────────────────────────────────────────┤
│ [ https://example.com/file.zip ] [📋 Paste] [▶ START]    │
│ 📁 Save: Downloads                                       │
├──────────────────────────────────────────────────────────┤
│ 📄 archive.zip                      ⚡ 8 Active Streams  │
│                                                          │
│  SPEED            PROGRESS               TIME LEFT       │
│  ⚡ 24.50 MB/s    78.4%                  00:03           │
│  Peak: 28.1 MB/s  156.8 / 200.0 MB       Downloading     │
│                                                          │
│ [████████████████████████████████████░░░░░░░░░░] 78.4%   │
├──────────────────────────────────────────────────────────┤
│ IDM Connection Threads:              8/8 Channels Active │
│ P01 [████████████████████] ✓ 100%                        │
│ P02 [████████████░░░░░░░░]   62%                         │
├──────────────────────────────────────────────────────────┤
│ ● Downloading archive.zip           Zero Bloat · Pure Rust│
└──────────────────────────────────────────────────────────┘
```

---

## 🚀 Quick Start

### Running the Desktop GUI
Double-click `basildm.exe` or run:
```powershell
.\basildm.exe
```

### Running from Terminal (CLI Mode)
```powershell
# Basic download with default 8 connections:
.\basildm.exe "https://example.com/largefile.zip"

# Download with 16 connections:
.\basildm.exe "https://example.com/largefile.zip" -c 16

# Specify custom destination:
.\basildm.exe "https://example.com/largefile.zip" -o "D:\Downloads\custom_name.zip"

# Resume previous download:
.\basildm.exe "https://example.com/largefile.zip" -r

# Force terminal interactive prompt:
.\basildm.exe --cli
```

---

## 🛠️ Building from Source

### Prerequisites
- [Rust toolchain](https://www.rust-lang.org/tools/install) (`rustup default stable-x86_64-pc-windows-gnu` or MSVC)
- MinGW GCC (for GNU target)

### Build Command
```powershell
cargo build --release
```
The optimized executable will be located at `target/release/basildm.exe`.

---

## 📚 Documentation
- [PRODUCT.md](PRODUCT.md) — Durable product vision, positioning, and user model.
- [ARCHITECTURE.md](ARCHITECTURE.md) — Technical deep-dive on chunking, in-place disk allocation, and threading.

---

## 📄 License
This project is licensed under the [MIT License](LICENSE).
