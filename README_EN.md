<div align="center">

<img src="src-tauri/icons/128x128.png" alt="ClearMap Logo" width="84" height="84" />

# ClearMap (明白清)

**An Intelligent, Safety-First Windows Disk Space Analyzer & Cleaner Built for Clarity and Peace of Mind**

[简体中文](./README.md) | English

[![Version](https://img.shields.io/badge/version-v1.5.0-10b981?style=flat-square)](./release)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64-0078d6?style=flat-square)](./src-tauri/tauri.conf.json)
[![Stack](https://img.shields.io/badge/stack-Tauri%20v2%20%2B%20Rust%20%2B%20Vue%203-f97316?style=flat-square)](./package.json)
[![Installer](https://img.shields.io/badge/setup-1.29%20MiB-0ea5e9?style=flat-square)](./release)
[![Portable](https://img.shields.io/badge/portable-3.51%20MiB-6366f1?style=flat-square)](./release)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=flat-square)](./LICENSE)

</div>

---

## 📖 Overview

Windows `C:` drives fill up silently behind cryptic folders like `AppData`, `ProgramData`, and `WinSxS`. Everyday users are often stuck between two bad choices: leaving gigabytes of wasted space untouched out of fear, or trusting bloated "PC cleaner" tools that risk deleting personal chat history or breaking the OS.

Built with **Tauri v2 + Rust + Vue 3**, **ClearMap** eliminates adware, background daemons, and irreversible direct deletes, pairing native systems engineering with plain-language clarity:

- **Understand Every Folder**: A custom Canvas 2D interactive treemap combined with a 3-tier semantic engine (**L1 Rules / L2 Local Probe / L3 AI Advisor**) translates obscure paths into readable "File Wiki" cards explaining what a folder is and what happens if it is removed.
- **Clean with Confidence**: 4-tier risk classification, strict green-only batch cart isolation, one-click File Explorer highlight, and built-in visual migration guides for WeChat/QQ data.
- **Built Not to Break Your System**: Hardcoded system-zone guards, live reparse-point loop prevention, **100% Windows Recycle Bin routing** (zero permanent delete calls), and a 5 MB rolling JSONL audit log.

---

## ✨ Key Highlights & Benchmarks

| Area | Capabilities & Measured Results |
| :--- | :--- |
| **Ultra-Lightweight Binary** | `v1.5.0` NSIS installer is only **1.29 MiB**; single-file portable executable is **3.51 MiB**. Uses native Windows APIs (`Win32` / `Wdk` / `WinHTTP` / `DPAPI` / `COM`) directly—zero `reqwest` or OpenSSL bloat. |
| **Fast & Accurate Scanner** | Rust work-stealing parallel traversal (`crossbeam-deque`) + native `NtQueryDirectoryFile` + deterministic 64-bit `FileId` hardlink deduplication + OneDrive cloud-placeholder filtering + junction loop protection.<br>Real-world `C:\` benchmark (**971,399** files / 220 GB): **41.6s** scan time with **`0.000%`** capacity discrepancy vs. Windows OS stats. |
| **L1 + L2 Offline Recognition** | Ships with **75** curated built-in rules (Windows core, granular WeChat/QQ cache vs. chat-data separation, major browsers, and popular desktop apps), plus silent background Registry `Uninstall` & `.exe` PE signature probing (blocking false matches on system/vendor container folders). Achieved **`20/20 (100%)`** Top-20 space consumer recognition on a real `C:\` drive. |
| **L3 AI Directory Advisor** | New in `v1.5.0`: Bring-your-own OpenAI-compatible LLM (**DeepSeek, Qwen/DashScope, SiliconFlow, OpenAI, local Ollama**, or custom endpoint) to explain unfamiliar folders on demand. Includes connection testing and a 500-entry local cache to prevent redundant token spend. |
| **True-Hierarchy Treemap UI** | Custom Canvas 2D Squarified treemap strictly reflecting the **real physical directory hierarchy**—single-click for File Wiki details, double-click to drill down, breadcrumb navigation, `<0.15%` micro-block aggregation, and a live 3-segment drive bar (Used / Recycle Bin / Free). |
| **Reversible Batch Cleanup** | One-click "Select All Safe Caches" into the green-only cart, Recycle Bin quota & `NukeOnDelete` pre-flight check, automatic over-quota batch splitting, silent skipping of exclusively locked files, and post-cleanup summary reports. |

---

## 🛡️ 5-Layer Safety & Privacy Architecture

> [!IMPORTANT]
> ClearMap treats **"never accidentally delete user data or critical OS files"** as a non-negotiable engineering invariant. Every safety boundary is enforced in the Rust backend—never solely by hiding UI buttons.

1. **4-Tier Risk Classification & Green-Only Cart Isolation**
   - `🟢 Safe Cleanup`: Verified regenerable caches/temp folders—the **only** tier allowed into "Select All Safe Caches" and the batch cleanup cart.
   - `🟡 Manual Decision`: Folders that may contain personal data, configs, downloads, or app saves; blocked from batch cart, offering Explorer inspection, migration guides, or standalone secondary-confirmed recycle.
   - `🔴 System Forbidden`: Windows core, boot, and critical runtime directories; action buttons are physically omitted in the UI, and a one-way backend lock prevents external rules from downgrading red zones.
   - `⚪ Unknown`: Unmatched folders that can be enriched by L2 probing or analyzed on demand via L3 AI.
2. **Anti-Hallucination Guardrail (L3 Safety Clamp)**
   - Regardless of how confident an LLM is that a folder is "safe to delete," `apply_l3_safety_clamp` **strictly forbids promoting any AI-classified node to `🟢 Green`**, keeping it physically out of bulk selection and the cleanup cart. AI-identified caches/leftovers are capped at `🟡 ConfirmRecycle` (explicit single-node confirmation).
   - Nodes matching hardcoded forbidden paths, reparse points, or protected subtrees can never be unlocked by AI output.
3. **Hardcoded Guard & Path Injection Protection**
   - Backend `HardcodedGuard` blocks drive roots, core Windows directories, path traversal (`..`), device prefixes (`\\.\`), and live reparse points/symlinks before any file operation.
   - `explorer.exe /select,"..."` launches enforce strict escaping and injection checks.
4. **100% Recycle Bin Routing (Zero Permanent Delete)**
   - All removals go through Windows COM `IFileOperation` (`FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE`). Production code contains **zero direct permanent deletion APIs**. Pre-flight checks inspect Recycle Bin quotas and the `NukeOnDelete` registry flag, halting or batch-splitting safely when needed.
   - Every cleanup writes an audit entry to `%LOCALAPPDATA%\ClearMap\logs\cleanup_history.jsonl` (auto-rotated at 5 MB).
5. **Offline-First & Zero-Content-Upload Privacy Boundary**
   - WebView2 CSP enforces `connect-src 'none'`. Without configuring and explicitly triggering L3 AI on a folder, ClearMap makes **zero network requests**.
   - When invoked manually on a single node, Rust's native `WinHTTP` client transmits only sanitized structural metadata (`maskedRelPath`, total bytes, file count, up to 15 username-masked subfolder names, top 3 file extension ratios, PE company/product tags, and days since modification). **No file contents, personal filenames, or real Windows usernames are ever read or uploaded**, and users can expand the exact sanitized JSON payload right inside the Wiki card.
   - API keys are encrypted at rest via Windows native **DPAPI** (`CryptProtectData`) bound to the current OS user—never stored in plaintext, and only shown masked in the UI.

---

## 🚀 Download & Quick Start

### System Requirements
- **OS**: Windows 10 / Windows 11 (64-bit x64)
- **Runtime**: Microsoft Edge WebView2 Runtime (pre-installed on Windows 11; installable from Microsoft on Windows 10 if absent)

### Pre-Built Releases

Download pre-built binaries from the [`release/`](./release) directory (or GitHub Releases):

| Version | Distribution | Filename | Size | Best For |
| :---: | :--- | :--- | :---: | :--- |
| `v1.5.0` | **NSIS Installer** | `ClearMap_v1.5.0_x64-setup.exe` | **1.29 MiB** | Standard installation with Start Menu shortcut |
| `v1.5.0` | **Portable Single-File** | `ClearMap_v1.5.0_x64_portable.exe` | **3.51 MiB** | Run directly from USB or any folder, zero install |

### Workflow

1. **Launch & Privilege Mode**: Run ClearMap. Switch to **Administrator Full Mode** from the top bar when you want full visibility into protected system directories; declining UAC gracefully falls back to **Standard Mode** for normal scanning and cleanup.
2. **Scan a Drive or Folder**: Select `C:\`, another fixed drive, or "Specify Folder..." from the top bar and start scanning.
3. **Explore & Decide**:
   - **Single-click** any block to inspect its plain-language File Wiki card (purpose, deletion impact, extension breakdown, and safe actions).
   - **Double-click** to drill down through real directories and navigate back via breadcrumbs.
   - Follow built-in visual migration guides for WeChat/QQ chat storage instead of deleting personal records.
4. **Safe Cleanup**: Click "Select All Safe Caches" or pick individual `🟢` items into the bottom cart. ClearMap runs a pre-flight check, moves targets to the Recycle Bin, and displays a cleanup summary.
5. **(Optional) Configure L3 AI Advisor**:
   - Click `AI Settings` in the header, choose a preset (DeepSeek, Qwen, SiliconFlow, OpenAI, local Ollama) or a custom OpenAI-compatible URL, test the connection, and save.
   - Click "AI Analyze" inside any `⚪ Unknown` or `L2` Wiki card to interpret unfamiliar directories on demand; results are cached locally for zero repeat token usage.

### Local Data Directory

All user settings, optional rule extensions, AI cache, and audit logs live cleanly under `%LOCALAPPDATA%\ClearMap\`:

```text
%LOCALAPPDATA%\ClearMap\
├── ai_config.json              # L3 AI endpoint config (API key encrypted via Windows DPAPI)
├── ai_cache.json               # Local L3 AI result cache (keyed by masked path, max 500 entries)
├── rules_ext.json              # (Optional) User L1 rule extensions (protected by red-zone lock)
└── logs\
    ├── cleanup_history.jsonl   # Cleanup audit log (JSONL, 5 MB max per file)
    └── cleanup_history.jsonl.1 # Auto-rotated backup log
```

---

## 🏗️ Architecture & Project Layout

### System Architecture

```mermaid
flowchart LR
    subgraph Frontend["Vue 3 + TypeScript UI (WebView2, CSP connect-src 'none')"]
        UI["TopHeader / WikiCard / CleanupCart / AiSettingsModal"]
        Store["Pinia Stores (scanStore / cartStore)"]
        Canvas["Custom Canvas 2D Squarified Treemap Renderer"]
        UI <--> Store
        Canvas <--> Store
    end

    subgraph IPC["Tauri v2 IPC (18 Commands + Events)"]
        Bridge["Typed Command & Progress Event Bus"]
    end

    subgraph Backend["Native Rust Core (Win32 / Wdk / COM / WinHTTP / DPAPI)"]
        Scanner["Parallel Scanner<br/>NtQueryDirectoryFile + FileId Dedup"]
        Tree["Arena Tree Store + True-Hierarchy Viewport"]
        Classifier["3-Tier Classifier<br/>L1 Rules -> L2 PE/Registry -> L3 WinHTTP AI"]
        Cleaner["Safe Cleaner<br/>HardcodedGuard + Quota Precheck + COM IFileOperation"]
        Persist["Local Storage<br/>DPAPI Keys / ai_cache / 5MB Rolling Audit Log"]

        Scanner --> Tree
        Tree <--> Classifier
        Classifier <--> Persist
        Cleaner --> Persist
    end

    Store <--> Bridge
    Bridge <--> Scanner
    Bridge <--> Tree
    Bridge <--> Classifier
    Bridge <--> Cleaner
```

### Repository Structure

```text
CleanMap/
├── rules/
│   └── builtin_rules.json          # 75 built-in L1 semantic rules (embedded at compile time)
├── src/                            # Vue 3 + TypeScript + Tailwind CSS v4 frontend
│   ├── api/tauri.ts                # Typed wrappers for all 18 Tauri IPC commands
│   ├── components/                 # Header, TreemapView, 7-state WikiCard, Cart, AI & Migration modals
│   ├── core/treemap/               # Squarified layout engine & Canvas 2D renderer
│   ├── stores/                     # Pinia scan state machine & green-only cart store
│   └── types/ipc.ts                # Shared camelCase IPC DTO contracts
├── src-tauri/                      # Tauri v2 + Rust backend
│   ├── src/
│   │   ├── scanner/                # Win32 NtQueryDirectoryFile parallel scanner & hardlink dedup
│   │   ├── store/                  # Arena tree store & real-hierarchy viewport builder
│   │   ├── classifier/             # L1 rules/anchors/fingerprints, L2 Registry/PE probe, L3 WinHTTP AI & DPAPI
│   │   ├── cleaner/                # HardcodedGuard, Recycle Bin quota precheck, two-phase COM recycler
│   │   ├── audit.rs                # 5 MB rolling JSONL audit logger
│   │   ├── privilege.rs            # UAC elevation helper & 3-segment drive capacity reader
│   │   └── commands.rs             # 18 IPC handlers & concurrency orchestration
│   └── tests/real_c_drive_bench.rs # Read-only real C:\ drive accuracy & performance benchmark
├── docs/                           # Engineering specs, PRD, UX docs, and acceptance test report (Chinese)
└── release/                        # Pre-built NSIS installer and portable binaries
```

### Engineering Documentation (Chinese)

- [Product Requirements Document (PRD)](./docs/智能磁盘空间分析与清理工具_PRD.md)
- [Technical Architecture Design](./docs/智能磁盘空间分析与清理工具_技术架构设计文档.md)
- [Interaction & UX Specification](./docs/智能磁盘空间分析与清理工具_交互设计说明文档.md)
- [L3 AI Directory Advisor Technical Design](./docs/superpowers/specs/2026-12-12-l3-ai-advisor-design.md)
- [V1.0 Acceptance Test Report](./docs/V1.0_验收测试报告.md)

---

## 🛠️ Tech Stack & Local Development

### Tech Stack

- **Frontend**: Vue 3.5 · TypeScript 5.7 · Pinia 2.3 · Tailwind CSS v4 · Vite 6 · Vitest
- **Backend & Desktop**: Tauri v2 · Rust (Edition 2021) · `windows` 0.58 · `crossbeam-deque` · `parking_lot` · `serde`

### Prerequisites

1. **Windows 10 / 11 (x64)**
2. **Node.js** (LTS recommended) & **pnpm**
3. **Rust Toolchain** (`rustup` + `x86_64-pc-windows-msvc`) & **Visual Studio Build Tools** (Desktop development with C++)

### Development, Testing & Build Commands

```powershell
# 1. Clone and install frontend dependencies
git clone https://github.com/djkfk/CleanMap.git
cd CleanMap
pnpm install

# 2. Launch desktop app in dev mode with hot reload
pnpm tauri dev

# 3. Run frontend unit tests and TypeScript type checks
pnpm test
pnpm exec vue-tsc --noEmit

# 4. Run Rust backend unit and safety integration tests
cargo test --manifest-path src-tauri/Cargo.toml

# 5. (Optional) Run read-only real C:\ drive benchmark
cargo test --release --manifest-path src-tauri/Cargo.toml --test real_c_drive_bench -- --ignored --nocapture

# 6. Build release artifacts (LTO + symbol stripping + opt-level="s")
pnpm tauri build
```

---

## 📅 Changelog Summary

- **`v1.5.0`** (2026-12)
  - Added **L3 AI Directory Advisor**: Native Rust `WinHTTP` client with 6 OpenAI-compatible presets (including local Ollama), Windows DPAPI API key encryption, 500-entry local cache, and expandable sanitized-payload transparency.
  - Enforced anti-hallucination risk clamping (AI results capped at `🟡 ConfirmRecycle`, never entering the batch cleanup cart).
  - Hardened L2 probe to block false positives on system/vendor container folders and improved L3 JSON fallback parsing.
  - Updated treemap viewport to display strict real directory hierarchies without auto-flattening `Users` containers.
- **`v1.0.0`** (2026-12)
  - Initial offline-first MVP: Win32 `NtQueryDirectoryFile` parallel scanner with hardlink deduplication, Arena tree store, Canvas 2D Squarified treemap, 75 built-in L1 rules + L2 Registry/PE probe, 4-tier classification with green-only cart, two-phase COM `IFileOperation` recycling, and 5 MB rolling audit logs.

---

<a id="license"></a>
## ⚖️ License

This project is open-source software licensed under the **[MIT License](./LICENSE)**.

- You are free to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, subject to preserving the copyright notice and permission notice in all copies or substantial portions of the Software.
- **Disclaimer**: This software is provided "AS IS" without warranty of any kind. While ClearMap enforces multi-layer safety guards and 100% Recycle Bin routing, you are encouraged to keep backups of critical personal data before performing any disk cleanup.
