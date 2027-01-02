# Nem PoE2 Companion

Solo-first local desktop companion for **Path of Exile 2 (`1.0` — *Conquerors of Wraeclast*)** built in pure Rust (`eframe` / `egui`). Tracks live character progress strictly read-only from `Client.txt`, renders the embedded PoE 2 `1.0` passive tree with connected step-by-step pathing, evaluates equipped gear on an authentic 1:1 PoE 2 Paper Doll with 1-click official Trade2 search links, tracks Acts 1–6 permanent campaign bonuses per build, and deploys official NeverSink PoE 2 loot filter presets with one click.

## GGG Terms of Service & Privacy Guarantee

- **Zero memory reading** — reads `Client.txt` strictly read-only.
- **Zero game automation** — no synthetic keystrokes, clicks, overlays injecting inputs, or macros.
- **Zero scraping & zero `POESESSID`** — official `pathofexile.com/trade2` integration constructs deterministic offline search URLs locally and opens them in your default browser on explicit click. Zero background HTTP/API calls against Grinding Gear Games servers, zero session-cookie access, and zero cloud accounts or telemetry.
- **User-initiated NeverSink filter deploy** — clicking **Deploy Filter** performs a strictly user-initiated read-only HTTPS GET against `NeverSinkDev/NeverSink-Filter-for-PoE2` (MIT) with a `<= 2 MiB` streaming cap, strict UTF-8 and header validation, conditional ETag/offline caching, and `.bak`-backed atomic deployment directly into your PoE 2 filter folder (never touching `OnlineFilters\`). Zero background polling.
- **Optional GitHub update check** — on startup (and when you click **Check Updates** in Settings), the optional in-app updater queries `api.github.com` over HTTPS for newer companion releases and verifies downloaded artifacts against `SHA256SUMS.txt`.

## Features (3-Tab Solo-First Obsidian Forge Shell · `Ctrl+1..3`)

- **Unified Solo Top Bar**
  - Scalable Path of Building style **Build Switcher** with **`+ Import`** (`.build` / PoB2 XML), live `Client.txt` character / level / Act / zone readout, quiet **`Pin Mini-Bar`** toggle, and top-right **Settings** gear popover.
  - Includes 3 removable PoE 2 `1.0` starter builds (*Eclipse Blade of Night Assassin*, *Minion Army Spirit Walker*, and *Ice Shot Arrow Deadeye*) plus official GGG `BuildPlanner\*.build` discovery/import and single-tree / multi-`<Spec>` Path of Building 2 import with deterministic **Act 1–6 campaign passive level-budget slicing**.
1. **`1. Leveling Guide`**
   - Single-row continuous level bracket strip with `LIVE` marker across individual Acts 1–6 and Mapping brackets.
   - `Skill -> Support` rows with PoE 2 `1.0` gem attribute color badges (`Dex` Green / `Int` Blue / `Str` Red) and count summary.
   - 9 `#1`–`#6` gear stat cards that click straight to selecting that exact slot on **`3. Gear & Trade`**.
   - **Next Passive Point** quick-jump card above contextual **Act Permanent Bonuses** and **Town Vendor Search** (with expandable per-slot Upgrade Regex Builder capped strictly at 250 characters).
2. **`2. Passive Tree`**
   - Embedded offline PoE 2 `1.0` vector passive tree (`5,023` nodes, curved PoB2 orbit arcs, cursor-anchored zoom/pan, node search, and camera presets) with a clean 3-state legend (**Taken** / **Click Next** / **This Bracket**).
   - Connected branch-first step numbering (`1 -> 2 -> 3...`), bright Cyan **Next Up** frontier highlights, live `Client.txt` allocate/unallocate tracking, 1-click **Mark Path Taken**, and **Sync Count**.
3. **`3. Gear & Trade`**
   - Authentic **1:1 PoE 2 Paper Doll** spatial layout powered by **64 embedded dark-fantasy transparent RGBA icons** (32 full-color equipped + 32 sculpted muted-slate empty reliefs) with dynamic per-build & per-Act weapon/off-hand auto-swapping, dual-wield Off Hand horizontal mirroring, synced notched **`[I]`/`[II]` Weapon Set** tabs, and button-free slot tiles.
   - Single-row **Telemetry Strip** (live `Fire` / `Cold` / `Lightning` / `Chaos` resistance bars, `Equipped X/15`, `Life`, `Weapon DPS`, and `Paste Item (Ctrl+V)`) paired with a **Slot Inspector** featuring a **bundled offline Path of Building 2 (`1.0`) Upgrade Delta Bar** (`% DPS / % EHP` with explicit `PoB2 · Exact`, `Est. PoB2`, `Computing`, `PoB2 · EHP Only`, and `PoB2 N/A` provenance pills for both equipped items and pasted candidates — zero separate PoB2 install required), `#1`–`#6` stat priorities with leveling roll ranges and optional Good-to-Haves, and 1-click **Find Upgrade on Trade2** with **Instant Buyout Only** toggle.
   - **NeverSink Loot Filter Quick-Deploy Bar** — 5 official strictness tiers (`Regular`, `Semi-Strict` default, `Strict`, `Very Strict`, `Uber Strict`), 1-click **`Deploy Filter`**, live `[Item Filter]` reload confirmation from `Client.txt`, and direct links to [NeverSink-Filter-for-PoE2](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2) (MIT) and [FilterBlade.xyz](https://www.filterblade.xyz/?game=Poe2).
- **`Campaign Bonuses (X/16)` Slide-Over Drawer** — right-aligned pill in the tab strip opening a clean per-build Acts 1–6 permanent bonus checklist (`24` Weapon Set Passives, `+100` Max Spirit, `+30%` Elemental Resists, `+20` Flat Life, `+5%` Max Life) with your current Act expanded first and completed Acts collapsed.
- **Settings Gear Popover** — `Client.txt` & PoE 2 Filter Folder pickers, official Trade2 League & Seller Status selectors, build library management (Rename / Edit Bracket / Delete / Restore Starter Builds), and SHA-256 verified **Check Updates**.
- **Always-on-Top Compact Mini-Bar** — single-row pin mode with live zone/level, lead gem link, 1-click vendor regex copy, and next unclaimed bonus checkbox.

## Installation & Checksum Verification

Download the latest release from [GitHub Releases](https://github.com/Nemreaper/Nem-PoE2-Companion/releases/latest):

- **Windows Installer (Recommended):** `Nem-PoE2-Companion-v0.6.0-windows-x64-setup.exe`
  - Per-user install into `%LOCALAPPDATA%\Programs\Nem PoE2 Companion` (no administrator prompt required).
  - Automatically upgrades prior versions while preserving your saved settings and builds in `%LOCALAPPDATA%\NemPoE2Companion`.
- **Windows Portable ZIP:** `Nem-PoE2-Companion-v0.6.0-windows-x64.zip` — extract anywhere and run `NemPoE2Companion.exe`.

### Verify `SHA256SUMS.txt`

Every release publishes a `SHA256SUMS.txt` file covering all `.zip` and `.exe` artifacts:

```powershell
# Windows (PowerShell) — compare the printed Hash against the matching line in SHA256SUMS.txt
Get-FileHash .\Nem-PoE2-Companion-v0.6.0-windows-x64-setup.exe -Algorithm SHA256
```

## Build From Source

Requires Rust `1.96.0` (pinned in `app/rust-toolchain.toml`, Edition 2024):

```sh
cd app
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --bin NemPoE2Companion
```

## Architecture

The workspace under `app/` contains four acyclic crates:

- `app/core` (`nem-poe2-core`) — Read-only `Client.txt` parser, `LogTailer`, pure `CompanionSession` reducer, starter packs, GGG `.build` / PoB2 / Maxroll importers, offline passive tree graph, PoE 2 `1.0` affix threshold catalog, regex builder, offline Trade2 URL builder, equipped gear parser, Acts 1–6 permanent bonus catalog, atomic `.bak`-backed file writer, and user-initiated NeverSink official PoE 2 quick-deploy engine.
- `app/pob2-bridge` (`nem-poe2-pob2-bridge`) — Out-of-process PoB2 engine bridge (`Pob2EnginePort`, Windows Job Object kill handle, lazy atomic runtime extraction, native PoB2 XML alignment & synthesizer, and non-blocking latest-wins worker controller).
- `app/pob2-worker` (`pob2-worker.exe`) — Isolated Windows x64 headless PoB2 LuaJIT calculation worker speaking newline-delimited JSON over stdin/stdout (zero GGG artwork, zero network access).
- `app/window` (`nem-poe2-window`, binary `NemPoE2Companion`) — 3-tab solo-first Obsidian Forge `eframe` desktop shell, Campaign Bonuses & Guide Notes slide-over drawers, Settings popover, Compact Mini-Bar, and pure-Rust SHA-256 verified in-app self-updater.

## Attribution & License

- Licensed under the [MIT License](LICENSE).
- Bundled headless calculation engine and PoE 2 `1.0` game data derived from [PathOfBuildingCommunity/PathOfBuilding-PoE2](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2) (MIT License; see `licenses/PoB2-LICENSE.txt`). Zero GGG artwork, icons, fonts, or sprites are redistributed.
- Official Path of Exile 2 loot filter presets are fetched directly on user click from [NeverSink-Filter-for-PoE2](https://github.com/NeverSinkDev/NeverSink-Filter-for-PoE2) (MIT License, Copyright NeverSink) — customize further at [FilterBlade.xyz](https://www.filterblade.xyz/?game=Poe2).
- Complete Rust crate and third-party game-data attributions live in `licenses/THIRD-PARTY-LICENSES.txt`.
