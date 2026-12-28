# Nem PoE2 Companion

Local-first desktop companion for **Path of Exile 2 (`1.0` — *Conquerors of Wraeclast*)** built in pure Rust (`eframe` / `egui`). Tracks live character progress strictly read-only from `Client.txt`, renders the embedded PoE 2 `1.0` passive tree with connected step-by-step pathing, evaluates equipped gear with 1-click official Trade2 search links, manages shared Acts 1–6 permanent campaign bonuses, generates NeverSink-safe Co-Op and Solo loot filters, and syncs home LAN co-op sessions over a 4-digit PIN.

## GGG Terms of Service & Privacy Guarantee

- **Zero memory reading** — reads `Client.txt` strictly read-only.
- **Zero game automation** — no synthetic keystrokes, clicks, overlays injecting inputs, or macros.
- **Zero scraping & zero `POESESSID`** — official `pathofexile.com/trade2` integration constructs deterministic offline search URLs locally and opens them in your default browser on explicit click. Zero background HTTP/API calls against Grinding Gear Games servers, zero session-cookie access, and zero cloud accounts or telemetry.
- **Optional GitHub update check** — all PoE 2 gameplay features run 100% locally/offline; on startup (and when you click **Check for updates** in Tab 6), the optional in-app updater queries `api.github.com` over HTTPS to check for newer companion releases and verifies downloaded artifacts against `SHA256SUMS.txt`.

## Features (6-Tab Obsidian Forge Shell · `Ctrl+1..6`)

1. **`1. Leveling Guide`**
   - Scalable Path of Building style **Build Dropdown** with **`+ Import .build / PoB2`**, inline **`Rename`**, and inline-confirmed **`Delete`** across every build (including the 3 removable PoE 2 `1.0` starter examples: *Eclipse Blade of Night Assassin*, *Minion Army Spirit Walker*, and *Ice Shot Arrow Deadeye*).
   - Official GGG `BuildPlanner\*.build` discovery/import/lossless export and Path of Building 2 XML/share-code import with automatic deterministic **Act 1–6 campaign passive level-budget slicing** for single-tree builds (`> 18` allocated nodes).
   - Live `Client.txt` level/zone tracking, PoE 2 `1.0` gem attribute color badges (`STR` / `DEX` / `INT` counts), clickable 9-slot **Upgrade Regex Builder** (strict 250-character PoE 2 cap), and live-zone Act permanent bonus reminders.
2. **`2. Passive Tree`**
   - Embedded offline PoE 2 `1.0` vector passive tree (`5,023` nodes, curved PoB2 orbit arcs, cursor-anchored zoom/pan, node search, and camera presets).
   - Connected branch-first step numbering (`1 -> 2 -> 3...`), bright Cyan **Next Up** frontier highlights, live `Client.txt` allocate/unallocate tracking, 1-click **Mark Path Taken up to Here**, and **Sync Count**.
3. **`3. Gear & Trade`**
   - Authentic **1:1 PoE 2 Paper Doll** spatial layout powered by **64 embedded dark-fantasy transparent RGBA icons** (32 full-color equipped + 32 sculpted muted-slate empty reliefs) with dynamic per-build & per-Act weapon/off-hand auto-swapping, dual-wield Off Hand horizontal mirroring, synced notched **`[I]`/`[II]` Weapon Set** swap tabs, and clean button-free slot tiles.
   - Compact single-row **Telemetry Strip** (Character + Spec Pill, live `Fire` / `Cold` / `Light` / `Chaos` mini resistance bars, `EQUIPPED X/15` / `LIFE` / `WPN DPS` chips, and `Paste Item (Ctrl+V)`) paired with a full-height **Slot Inspector & Trade2** panel featuring 1-click **Find Upgrade on Trade2**, **Copy Trade2 URL**, rarity-tinted mod matching (`✓`), and live **Build Stat Priorities** (`MATCHED` / `UPGRADE TARGET`).
4. **`4. Campaign Bonuses`**
   - Complete 16-row Acts 1–6 permanent campaign bonus tracker isolated per build (`24` Weapon Set Passives, `+100` Max Spirit, `+30%` Elemental Resists, `+20` Flat Life, `+5%` Max Life) with optional read-only LAN partner completion badges.
5. **`5. Co-Op Loot Filter`**
   - Safe NeverSink `[[0100]]` Co-Op and Solo override merger protecting Uniques, Vaal Uniques, high-socket/high-quality/corrupted/mirrored bases, Tier 2+ unidentified items, and `[0301]` chancing bases.
   - Two-tier whole-file validator, `.bak`-backed app-owned writing (`Nem-*.filter`), optional bundled or custom PCM16 `.wav` alerts (`nem_coop_slot1_dagger.wav`, `nem_coop_slot2_ranged.wav`, `nem_solo_bow.wav`), and 1-click LAN push.
6. **`6. Co-Op & Settings`**
   - Editable **`Your Name`** and **`Partner Name`** display labels (defaulting to `Player 1` and `Partner`), **`Restore Starter Builds`**, local path auto-detection (`Client.txt` and PoE 2 user directory), official Trade2 league/status/buyout preferences, zero-config LAN Co-Op Host/Joiner controls with copyable `IP:Port` + 4-digit PIN, and SHA-256 verified in-app self-updates.
- **Always-on-Top Compact Mini-Bar** — single-row pin mode with live zone/level, lead gem link, 1-click vendor regex copy, and next unclaimed bonus checkbox.

## Installation & Checksum Verification

Download the latest release from [GitHub Releases](https://github.com/Nemreaper/Nem-PoE2-Companion/releases/latest):

- **Windows Installer (Recommended):** `Nem-PoE2-Companion-v0.3.3-windows-x64-setup.exe`
  - Per-user install into `%LOCALAPPDATA%\Programs\Nem PoE2 Companion` (no administrator prompt required).
  - Automatically upgrades prior versions while preserving your saved settings and builds in `%LOCALAPPDATA%\NemPoE2Companion`.
- **Windows Portable ZIP:** `Nem-PoE2-Companion-v0.3.3-windows-x64.zip` — extract anywhere and run `NemPoE2Companion.exe`.

### Verify `SHA256SUMS.txt`

Every release publishes a `SHA256SUMS.txt` file covering all `.zip` and `.exe` artifacts:

```powershell
# Windows (PowerShell) — compare the printed Hash against the matching line in SHA256SUMS.txt
Get-FileHash .\Nem-PoE2-Companion-v0.3.3-windows-x64-setup.exe -Algorithm SHA256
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

- `app/core` (`nem-poe2-core`) — Read-only `Client.txt` parser, `LogTailer`, pure `CompanionSession` reducer, starter packs, GGG `.build` / PoB2 importers, offline passive tree graph, regex builder, offline Trade2 URL builder, equipped gear parser, and Acts 1–6 permanent bonus catalog.
- `app/filter` (`nem-poe2-filter`) — Safe NeverSink `[[0100]]` override merger, two-tier whole-file validator, bundled WAV chime synthesizer, and `.bak`-backed writer.
- `app/lan` (`nem-poe2-lan`) — Encapsulated home LAN co-op actor with joiner-initiated UDP discovery, 4-digit PIN authentication, LWW bonus sync, and SHA-256 verified filter transfer.
- `app/window` (`nem-poe2-window`, binary `NemPoE2Companion`) — 6-tab Obsidian Forge `eframe` desktop shell, Compact Mini-Bar, and pure-Rust SHA-256 verified in-app self-updater.

## License

Licensed under the [MIT License](LICENSE). Third-party game-data attributions live in `licenses/THIRD-PARTY-LICENSES.txt`.
