//! Isolated out-of-process Path of Building 2 headless calculation worker.
//!
//! Speaks 1-in-flight NDJSON over stdin/stdout, caches the active loaded build
//! by `build_hash`, immediately exits `0` on stdin EOF / read error (`F5`), and
//! provides `--self-test` for build and CI verification.

mod lua_ffi;

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use lua_ffi::{CalcStats, Pob2LuaRuntime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct WorkerRequest {
    id: u64,
    cmd: String,
    #[serde(default)]
    build_hash: Option<String>,
    #[serde(default)]
    build_xml: Option<String>,
    #[serde(default)]
    slot_name: Option<String>,
    #[serde(default)]
    candidate_item_raw: Option<String>,
    #[serde(default = "default_true")]
    include_ehp: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct WorkerResponse {
    id: u64,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    build_reloaded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<CalcStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate: Option<CalcStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl WorkerResponse {
    fn error(id: u64, msg: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            build_reloaded: None,
            elapsed_ms: None,
            base: None,
            candidate: None,
            error: Some(msg.into()),
        }
    }
}

const SELF_TEST_BUILD_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="20" targetVersion="0_1" className="Ranger" ascendClassName="None" mainSocketGroup="1"/>
  <Tree activeSpec="1">
    <Spec title="SelfTest" treeVersion="1_0" classId="2" ascendClassId="0" nodes="50459"/>
  </Tree>
  <Skills activeSkillSet="1">
    <SkillSet id="1">
      <Skill enabled="true" label="Lightning Arrow" mainActiveSkill="1" mainActiveSkillCalcs="1">
        <Gem nameSpec="Lightning Arrow" skillId="LightningArrowPlayer" level="7" quality="0" enabled="true"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Items activeItemSet="1">
    <Item id="1">
Item Class: Bows
Rarity: Rare
Self Test Bow
Shortbow
--------
Physical Damage: 18-36
Critical Hit Chance: 5.00%
Attacks per Second: 1.25
--------
Item Level: 20
--------
+15 to Dexterity
35% increased Physical Damage
    </Item>
    <Item id="2">
Item Class: Boots
Rarity: Magic
Starter Boots
Rawhide Boots
--------
Evasion Rating: 22
--------
Item Level: 12
--------
+15 to maximum Life
    </Item>
    <ItemSet id="1">
      <Slot name="Weapon 1" itemId="1"/>
      <Slot name="Boots" itemId="2"/>
    </ItemSet>
  </Items>
  <Config activeConfigSet="1">
    <ConfigSet id="1" title="Default"/>
  </Config>
</PathOfBuilding2>"#;

const SELF_TEST_CANDIDATE_BOOTS: &str = r#"Item Class: Boots
Rarity: Rare
Upgrade Stride
Rawhide Boots
--------
Evasion Rating: 48
--------
Item Level: 20
--------
+85 to maximum Life
+25% to Fire Resistance
20% increased Movement Speed"#;

fn runtime_dir_from_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    exe.parent()
        .map(PathBuf::from)
        .ok_or_else(|| "pob2-worker executable has no parent directory".to_string())
}

fn write_json_line(stdout: &mut impl Write, resp: &WorkerResponse) {
    if let Ok(line) = serde_json::to_string(resp)
        && (writeln!(stdout, "{line}").is_err() || stdout.flush().is_err())
    {
        // Broken stdout pipe: terminate cleanly immediately (F5).
        std::process::exit(0);
    }
}

fn run_self_test(runtime_dir: &Path) -> Result<(), String> {
    let started = Instant::now();
    let mut rt = Pob2LuaRuntime::boot(runtime_dir)?;
    rt.load_build(SELF_TEST_BUILD_XML)?;
    let (base, candidate) = rt.eval_swap("Boots", SELF_TEST_CANDIDATE_BOOTS, true)?;

    if !base.combined_dps.is_finite() || base.combined_dps <= 0.0 {
        return Err(format!(
            "self-test failed: base combined_dps must be finite > 0 (got {})",
            base.combined_dps
        ));
    }
    if !base.total_ehp.is_finite() || base.total_ehp <= 0.0 {
        return Err(format!(
            "self-test failed: base total_ehp must be finite > 0 (got {})",
            base.total_ehp
        ));
    }
    if !candidate.combined_dps.is_finite() || candidate.combined_dps <= 0.0 {
        return Err(format!(
            "self-test failed: candidate combined_dps must be finite > 0 (got {})",
            candidate.combined_dps
        ));
    }
    if !candidate.total_ehp.is_finite() || candidate.total_ehp <= 0.0 {
        return Err(format!(
            "self-test failed: candidate total_ehp must be finite > 0 (got {})",
            candidate.total_ehp
        ));
    }
    if candidate.life <= base.life {
        return Err(format!(
            "self-test failed: expected upgrade boots to increase life ({} -> {})",
            base.life, candidate.life
        ));
    }

    let summary = serde_json::json!({
        "self_test": "ok",
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "base": base,
        "candidate": candidate,
    });
    println!("{summary}");
    Ok(())
}

fn run_ndjson_loop(runtime_dir: &Path) -> Result<(), String> {
    let mut rt = Pob2LuaRuntime::boot(runtime_dir)?;
    let mut cached_build_hash: Option<String> = None;

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            // Immediate clean exit on stdin EOF or read error (F5) so worker never
            // orphans or holds DLL locks if the parent process exits or crashes.
            Ok(0) | Err(_) => std::process::exit(0),
            Ok(_) => {}
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: WorkerRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                write_json_line(
                    &mut writer,
                    &WorkerResponse::error(0, format!("invalid request JSON: {err}")),
                );
                continue;
            }
        };

        let started = Instant::now();
        match req.cmd.as_str() {
            "ping" => {
                write_json_line(
                    &mut writer,
                    &WorkerResponse {
                        id: req.id,
                        ok: true,
                        build_reloaded: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        base: None,
                        candidate: None,
                        error: None,
                    },
                );
            }
            "shutdown" => {
                write_json_line(
                    &mut writer,
                    &WorkerResponse {
                        id: req.id,
                        ok: true,
                        build_reloaded: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        base: None,
                        candidate: None,
                        error: None,
                    },
                );
                std::process::exit(0);
            }
            "eval_swap" => {
                let Some(build_hash) = req.build_hash.as_deref().filter(|s| !s.is_empty()) else {
                    write_json_line(
                        &mut writer,
                        &WorkerResponse::error(req.id, "eval_swap missing non-empty build_hash"),
                    );
                    continue;
                };
                let Some(slot_name) = req.slot_name.as_deref().filter(|s| !s.is_empty()) else {
                    write_json_line(
                        &mut writer,
                        &WorkerResponse::error(req.id, "eval_swap missing non-empty slot_name"),
                    );
                    continue;
                };
                let Some(candidate_raw) = req
                    .candidate_item_raw
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                else {
                    write_json_line(
                        &mut writer,
                        &WorkerResponse::error(
                            req.id,
                            "eval_swap missing non-empty candidate_item_raw",
                        ),
                    );
                    continue;
                };

                let mut build_reloaded = false;
                if cached_build_hash.as_deref() != Some(build_hash) {
                    let Some(xml) = req.build_xml.as_deref().filter(|s| !s.trim().is_empty())
                    else {
                        write_json_line(
                            &mut writer,
                            &WorkerResponse::error(
                                req.id,
                                "build_hash cache miss requires build_xml",
                            ),
                        );
                        continue;
                    };
                    // B2: Always clear cached_build_hash BEFORE attempting load_build so a
                    // failed or truncated XML load can never leave a stale previous hash cached.
                    cached_build_hash = None;
                    if let Err(err) = rt.load_build(xml) {
                        write_json_line(&mut writer, &WorkerResponse::error(req.id, err));
                        continue;
                    }
                    cached_build_hash = Some(build_hash.to_string());
                    build_reloaded = true;
                }

                match rt.eval_swap(slot_name, candidate_raw, req.include_ehp) {
                    Ok((base, candidate)) => {
                        write_json_line(
                            &mut writer,
                            &WorkerResponse {
                                id: req.id,
                                ok: true,
                                build_reloaded: Some(build_reloaded),
                                elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                base: Some(base),
                                candidate: Some(candidate),
                                error: None,
                            },
                        );
                    }
                    Err(err) => {
                        write_json_line(&mut writer, &WorkerResponse::error(req.id, err));
                    }
                }
            }
            other => {
                write_json_line(
                    &mut writer,
                    &WorkerResponse::error(req.id, format!("unknown command '{other}'")),
                );
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let self_test = args.iter().any(|a| a == "--self-test");

    let runtime_dir = match runtime_dir_from_exe() {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("pob2-worker fatal: {err}");
            std::process::exit(1);
        }
    };

    let result = if self_test {
        run_self_test(&runtime_dir)
    } else {
        run_ndjson_loop(&runtime_dir)
    };

    if let Err(err) = result {
        eprintln!("pob2-worker error: {err}");
        std::process::exit(1);
    }
}
