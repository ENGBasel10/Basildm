# Product

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

## Stack

Rust 2024 with `eframe` (egui 0.29), `tokio` (multi-threaded async runtime), `reqwest` (HTTP/2 & HTTP/1.1 with rustls), `rfd` (native file dialogs), and `indicatif` (terminal metrics).

## Users

Developers, power users, and everyday Windows users downloading large files from the web who want maximum saturation of their network bandwidth without the bloat, ads, telemetry, or browser-hijacking seen in traditional commercial download managers.

## Product Purpose

BasilDM delivers a blazing-fast, lightweight, clean-room download accelerator inspired by the multi-connection architecture of Internet Download Manager (IDM). It enables instant multi-part chunked downloading, real-time visual inspection of connection threads, in-place disk allocation, and seamless pause/resume capabilities in a standalone zero-dependency executable.

## Positioning

Unlike bloated proprietary download managers laden with adware, trial expiration, and background telemetry, BasilDM is a single native binary built in memory-safe Rust that provides transparent, evidence-based connection thread visualization, instantaneous disk allocation with zero file-merging delay, and a customizable interface.

## Operating Context

- Windows 10 & 11 desktop environments.
- Primary workflow: pasting a download URL, instantly inspecting server capabilities (Content-Length and Range support), monitoring real-time throughput and connection thread meters, and directly opening the completed file in Windows Explorer.
- Operates both as an immediate desktop GUI window on double-click and as a headless/high-speed CLI utility for scripts and terminal power users.

## Capabilities and Constraints

- **Multi-Connection Range Acceleration:** Dynamic partitioning of files into 1–32 concurrent chunks using HTTP `Range: bytes=start-end`.
- **In-Place File Allocation:** Immediate pre-allocation on disk via `set_len` and parallel concurrent offset seeking (`SeekFrom::Start`), avoiding post-download file stitching.
- **Session State Persistence:** Fault-tolerant pause and resume via local `.basildm` state files.
- **Dual Visual Theme System:** Switchable between:
  1. *Cyber Tech / Developer Mode:* High-contrast dark theme with neon cyan/emerald/amber thread gauges and telemetry meters.
  2. *Windows 11 Fluent Clean Mode:* Balanced, calm native aesthetic with soft typography and subtle accents.
- **Zero External Dependencies:** Single native executable with embedded graphics backend, fonts, and network stack.

## Brand Commitments

- **Name:** BasilDM (Basil Download Manager).
- **Tone:** Fast, reliable, respectful of user resources, professional, transparent.
- **Aesthetic:** High-density, high-information, functional telemetry without unnecessary decorative clutter.

## Evidence on Hand

- Fully operational core engine in `src/chunk.rs`, `src/downloader.rs`, `src/state.rs`.
- Working desktop GUI in `src/gui.rs` verified with native `eframe`/`egui`.
- Verified multi-connection throughput and range capability testing on production CDNs.

## Product Principles

1. **Velocity First:** The interface must never delay or impede network throughput or disk I/O.
2. **Visual Telemetry:** Give users transparent, enjoyable insight into how their bandwidth is divided across connection parts (the signature IDM experience).
3. **Frictionless Resilience:** Resuming an interrupted download must be effortless, reliable, and automatic.
4. **Theme Flexibility:** Respect user aesthetic preference by allowing a seamless switch between cyber-developer telemetry and calm native Fluent styling.
