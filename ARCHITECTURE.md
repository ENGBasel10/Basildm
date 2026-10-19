# BasilDM Architecture & Engineering Deep-Dive

BasilDM is a clean-room, memory-safe download accelerator written in Rust. It was designed from first principles by analyzing the operational mechanics of traditional high-performance download managers like Internet Download Manager (IDM).

---

## 1. High-Level Architecture Overview

```
                      +-----------------------------+
                      |     User Interface Layer    |
                      |  (egui / eframe GUI & CLI)  |
                      +--------------+--------------+
                                     |
                         GuiCommand  |  GuiEvent
                                     v
                      +-----------------------------+
                      |    Asynchronous Runtime     |
                      |       (Tokio Engine)        |
                      +--------------+--------------+
                                     |
            +------------------------+------------------------+
            |                                                 |
            v                                                 v
  +--------------------+                            +--------------------+
  |    Probe Engine    |                            |    Chunk Engine    |
  |  (HEAD / Range 0)  |                            |  (calculate_chunks)|
  +---------+----------+                            +---------+----------+
            |                                                 |
            v                                                 v
  +----------------------------------------------------------------------+
  |                     Concurrent Worker Tasks (1-32)                   |
  |   HTTP GET Request: `Range: bytes={chunk.current}-{chunk.end}`       |
  |   Stream decoding via Reqwest (rustls / zero-C-dependency)           |
  |   In-place file writing via Tokio AsyncSeek & AsyncWrite             |
  +-----------------------------------+----------------------------------+
                                      |
                                      v
                      +-------------------------------+
                      |   Pre-allocated Sparse File   |
                      |       (Target on Disk)        |
                      +-------------------------------+
```

---

## 2. Core Pillars of Acceleration

### A. HTTP Range Request Partitioning
Standard single-stream HTTP downloads are frequently throttled by ISP shaping, TCP slow-start window constraints, and single-connection server policies.
BasilDM overcomes this by:
1. Sending an initial probe (`HEAD` or `Range: bytes=0-0`) to inspect:
   - `Content-Length`: Total size in bytes.
   - `Accept-Ranges`: Verifying server support for partial byte ranges.
2. Partitioning the target file into $N$ contiguous byte segments:
   $$\text{Range}_i = \left[\text{start}_i, \text{end}_i\right]$$
3. Initiating concurrent HTTP streams that exhaust bandwidth potential.

### B. In-Place Disk Allocation (No-Stitch Assembly)
Traditional downloaders often download $N$ separate temporary files (`part1.tmp`, `part2.tmp`) and then perform an expensive merge operation at the end.
In contrast, BasilDM:
1. Calls `file.set_len(total_size)` immediately upon probe completion.
2. Passes the shared file descriptor or independent thread handles with `FILE_SHARE_READ | FILE_SHARE_WRITE`.
3. Each worker thread seeks directly to its assigned byte position (`SeekFrom::Start(offset)`) and writes chunks in-place.
4. **Result:** When the last byte is downloaded, the file is immediately 100% complete with **zero stitching delay**.

### C. State Persistence & Resumption
Each download maintains an atomic session state containing:
- Target URL & canonical file path.
- Total size & range flags.
- Real-time progress and completion status of each chunk.
This data is flushed to `<filename>.basildm` every few seconds. If the application closes or network fails, BasilDM inspects the state file, skips completed chunks, and resumes pending bytes seamlessly.

### D. Reactive GUI Telemetry
Built using **eframe** and **egui** (Immediate Mode GUI):
- Completely isolated from network I/O: All networking executes in a dedicated Tokio background worker.
- Channels (`std::sync::mpsc`) communicate commands (`Start`, `Cancel`) and events (`Probed`, `Progress`, `Completed`).
- Dynamic 60fps telemetry recalculates instantaneous throughput, peak bandwidth, and ETA on every frame.
