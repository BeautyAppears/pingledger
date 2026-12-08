# PingLedger

[中文](README.md)

[![CI](https://github.com/BeautyAppears/pingledger/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/BeautyAppears/pingledger/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A portable, local-first ICMP monitor for Windows. Watch a batch of hosts side by side, keep a real SQLite history, and export the current window as an Excel workbook. Single executable, no installer, no telemetry.

> Status: 0.1.3 preview, Windows x64. UI is currently Chinese.

![PingLedger UI](docs/screenshot.png)

## Why another ping tool

Most small ping utilities show a live table but forget it when you close them. PingLedger keeps per-target samples in a local SQLite database, so you can keep a rolling 7-day history, compare average / P95 / jitter / packet loss, group runs into named result sets, and hand someone an `.xlsx` with raw samples per target.

- Real ICMP through the system `PING.EXE` — no TCP fallback, no fabricated numbers.
- Compact table: trend sparkline, current value, average, min/max, P95, loss %, jitter, sample count.
- Grouping, search, sorting, inline notes, batch paste (`IP-or-host note` per line).
- Fixed-count runs: set packets per target (0 = continuous) and monitoring stops automatically once every target has been probed that many times.
- Result groups: every start creates a group; pause and resume keep appending to it, ending saves it under its end time, and you can rename, reopen, export or delete it later. Saving can be turned off for a memory-only run.
- Copy a JSON summary of the targets you checked (or a single target from its row icon), or export all targets to XLSX (one sheet per host).
- Portable: one `pingledger.exe`; the database lives in `data/pingledger.db` next to it.
- Tray-first by default: closing the window hides it and monitoring keeps running; the close button can instead be set to quit on the **设置** (settings) page. Start, pause and quit are also in the tray menu.
- Alerts: three consecutive failed probes (timeout, unreachable, DNS or execution error) raise a badge, a toast, a window-title change and a taskbar flash.
- Local only: no accounts, no telemetry, no remote calls. The only network traffic is the ICMP probes you ask for.

## Requirements

- Windows 10 1803+ or Windows 11, x64.
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) — preinstalled on Windows 11 and most Windows 10 machines.
- A writable folder for the executable (the app creates `data/` next to it).

## Quick start

1. Download `pingledger-v<version>.zip` from [Releases](https://github.com/BeautyAppears/pingledger/releases/latest) and extract it into a writable parent folder (Desktop, `D:\Tools`, …). You get `pingledger\pingledger.exe`; do not put it under `Program Files`. The ZIP contains only the exe and `LICENSE`; `data/` is created on first run. Each release ships a `.sha256` for the ZIP (`certutil -hashfile <zip> SHA256`). The exe is unsigned, so SmartScreen may warn on first run.
2. Run `pingledger\pingledger.exe`. Paste one target per line, e.g. `8.8.8.8 Google DNS`, pick a group, click **添加目标** (Add targets).
3. Set interval, timeout, **每目标包数** (packets per target, 0 = continuous) and whether to **保存结果** (save results), then click **开始监测** (Start monitoring). Each start creates a new unnamed result group. Monitoring runs in Rust, so it keeps sampling while the window is minimized or hidden. The top tabs switch between **监测** (monitor), **保存结果列表** (saved results) and **设置** (settings); the close-button behavior lives on the settings page. Clicking a sidebar group (**全部目标** or any saved group) only switches the monitoring scope; press **开始监测** to probe the enabled targets in that scope.
4. While monitoring the buttons are **暂停监测** (pause) and **结束监测** (end). Pausing lets in-flight probes finish and keeps their samples; **继续监测** (resume) appends new samples to the same group.
5. **结束监测** names and saves the group with its end time (`YYYY-MM-DD HH:mm:ss`); a group with no samples is discarded. A name given while paused is kept when the group ends.
6. Saved groups are listed in the lower half of the sidebar and on the results page. Hover or focus an entry to rename or delete it; click it to view. Viewing a result lists only that group's targets and shows **继续监测** / **开始新测试** (resume / start a new test); resuming a finished group keeps appending to it under the same name. Resuming probes only the still-checked targets of that result and never adds or checks other targets; unchecked targets stay listed (empty checkbox, not probed) with their existing data. Group selection and saved results are mutually exclusive: clicking a result while a group is being monitored ends and saves that group first, and clicking a group while viewing a result leaves the view and selects that group (press 开始监测 to start probing).
7. Click **导出 XLSX** (Export) and choose a path. Each target becomes a sheet with up to 10,000 samples; exporting a saved result includes all of its samples. The **目标** (targets) column counts the distinct targets that actually have samples in that group, so it follows targets added or removed while resuming; targets that have samples but are currently unchecked are marked as "N 个未勾选" (samples are kept).
8. The **重置样本** (reset samples) icon at the end of a row clears that target's samples: statistics, trend and current value return to empty, and its consecutive-failure alert is cleared. Sampling starts over with the next probe. While viewing or resuming a result, only that target's samples **in that result** are cleared — other results and the live history stay intact; in the live view the target's whole history is still deleted.
9. The two icons to the right of the **样本** (samples) header batch-reset samples or batch-delete targets for every checked (enabled) row, regardless of search and group filters. With nothing checked they ask you to select targets first.
10. Theme, close-button behavior, targets, results and the storage location are on the **设置** page. The interval, timeout, packet count, save switch and those options are stored and restored on the next launch.

### Upgrading

Quit PingLedger, extract the new ZIP into the same parent folder and overwrite `pingledger\pingledger.exe`; keep `pingledger\data\`. Do not delete or replace the whole `pingledger` folder. If you move it elsewhere, back up `data` first.

From 0.1.1 the executable and `data/` were side by side. Create a `pingledger` folder, move the old `data` into it, then extract the 0.1.2 ZIP over it. See [data compatibility](docs/compatibility.md).

## Data and portability

- Database: `data/pingledger.db` next to the executable (`pingledger\data\pingledger.db` for a release ZIP), WAL mode. Back up by moving the whole `data` folder while the app is closed. Before a schema upgrade the app writes `pingledger.db.bak-vN` through SQLite's backup API, including uncheckpointed WAL data; keep or delete it after verifying. It uses `auto_vacuum = INCREMENTAL`: pages freed by deleting results or targets are reclaimed immediately, and an older database is converted (one VACUUM) on first start.
- Compatibility rules for the database, config JSON, XLSX and clipboard JSON are in [docs/compatibility.md](docs/compatibility.md).
- Ordinary samples are kept for 7 days and pruned hourly; samples of finished result groups are kept until the group is deleted from **保存结果列表**. The live table loads at most 10,000 samples per target.
- Deleting a target removes its samples from every result group as well.
- Only one instance per data directory; launching again brings the existing window to the front.
- Renamed from PingLab: if `data/pinglab.db` is still there, it is copied to `data/pingledger.db` on first start and the old file is kept. A database from `%APPDATA%\org.pinglab.desktop` is also migrated when the portable database does not exist. The current application identifier is `org.pingledger.desktop`.

## How it works

| Layer | Responsibility |
| --- | --- |
| WebView2 + Vue 3 | UI, table, trends, dialogs |
| Tauri 2 (Rust) | window, IPC, dialogs, single instance |
| Rust scheduler (`src-tauri/src/monitor.rs`) | probe rounds, 16 targets per batch, retention pruning |
| SQLite via rusqlite | config, samples |
| rust_xlsxwriter | streaming XLSX export (constant memory) |

The UI talks to Rust with `invoke`, and Rust pushes every probe result back as a `probe-result` event. The scheduler lives in Rust on purpose: browser timers are throttled when a window is hidden, which would silently slow down monitoring. Rounds are scheduled against absolute deadlines (the next round is planned from the previous deadline, not from a full sleep after each round), so long runs do not gradually drift slower than the configured interval; individual gaps still vary by the OS timer resolution (about ±10 ms), so a full clock minute can occasionally hold 59/61 samples, and the first/last/current buckets are partial by nature.

## Build from source

Requirements: Node.js 22, pnpm 10, Rust stable (x64 MSVC), Visual Studio 2022 Build Tools with the C++ desktop workload, Windows SDK.

```powershell
git clone https://github.com/BeautyAppears/pingledger.git
cd pingledger
pnpm install --frozen-lockfile
npm run build:app
npm run package:zip
```

The build produces `src-tauri/target/release/pingledger.exe` and copies it to `release/pingledger.exe`. `npm run package:zip` then creates `release/pingledger-v<version>.zip` containing `pingledger/pingledger.exe` and `pingledger/LICENSE`, matching the CI release.

```powershell
npm run dev          # frontend only, no probing (browser preview)
npm run dev:tauri    # real desktop app with hot reload (starts Vite automatically)
npm run typecheck
npm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

`cargo test` includes real ICMP probing against `127.0.0.1`, database migration, retention and export tests. `npm test` covers scheduling/queueing and statistics.

Debug builds load `devUrl` (`http://localhost:1420`); `npm run dev:tauri` starts Vite through `beforeDevCommand`, while a binary produced by plain `cargo build` needs `npm run dev` running. Only `npm run build:app` embeds `dist` and produces a self-contained executable.

## Releases

GitHub Actions runs the type check, frontend tests and Rust tests on `main`. Pushing a `v*` tag builds the portable exe on Windows, packages the ZIP, writes a SHA256 and creates a GitHub Release.

1. Keep the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` in sync.
2. Commit and push.
3. Tag and push, e.g. `git tag v0.1.3 && git push origin v0.1.3`.

The workflow fails when the tag and the three version fields disagree. Assets are `pingledger-v<version>.zip`, its `.sha256`, and `THIRD-PARTY-NOTICES.md`; `LICENSE` is inside the ZIP.

## Limitations

- Windows only. Probing shells out to the localized `PING.EXE`; Chinese and English output are parsed, other locales may show parse errors.
- The UI is Chinese-only for now.
- Ordinary history is kept for 7 days; finished result groups are kept until manually deleted. The live table loads at most 10,000 samples per target, while whole-window curves are aggregated from the raw samples stored in SQLite — about 160 buckets in automatic mode, or a fixed 1 / 5 / 10 / 30 / 60-minute bucket chosen in the dialog (the choice is saved with the config; fixed buckets are aligned to clock boundaries, automatic buckets start at the window start). The chart uses a real time axis with clock-aligned tick labels; hover a point to see its time, average, min/max, sample count and losses, and gaps longer than one bucket are drawn as breaks (no samples). The inline sparkline only draws the latest 60 samples, so its shape can differ.
- No built-in autostart; put a shortcut to the exe in `shell:startup` if you want one.
- Debug builds load the Vite dev server, so `npm run dev` must be running; only `npm run build:app` produces a self-contained exe.

## License

MIT — see [LICENSE](LICENSE). Third-party components are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Issues and pull requests are welcome; read [AGENTS.md](AGENTS.md) before changing code.
