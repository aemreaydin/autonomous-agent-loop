use std::env;
use std::path::PathBuf;
use std::process;

use agent_loop::cli_adapter::{CliAuditorRunner, CliDoubtReviewer, CliWorker};
use agent_loop::contract::{freeze_front_door_contract, verify_contract_lock};
use agent_loop::gates::{run_all_gates, run_scanner_quality_gate, AllGatesConfig, CommandGateSpec};
use agent_loop::inspect::{inspect_run, render_inspect_json, render_inspect_text, InspectOptions};
use agent_loop::loop_harness::{run_autonomous_loop, LoopConfig};
use agent_loop::skill_installer::{default_agents_skills_dir, default_claude_skills_dir, install_skill, uninstall_skill};

fn print_help() {
    println!(
        "agent-loop — Deterministic autonomous agentic loop harness\n\nUSAGE:\n  agent-loop <COMMAND> [OPTIONS]\n\nCOMMANDS:\n  freeze           Validate & SHA-256 lock SPEC.md, CONSTRAINTS.md, TASKS.json [--repo <dir>] [--owner <name>]\n  verify-lock      Verify contract lock hashes [--repo <dir>]\n  check-gates      Run contract-lock, floor-guard, and command gates [--repo <dir>] [--base <ref>] [--test-cmd <cmd>] [--lint-cmd <cmd>]\n  scanner-gate     Validate semgrep/axe JSON report <semgrep|axe> <report.json>\n  run              Execute slices in isolated git worktree --worker-cmd <cmd> --auditor-cmd <cmd> [--research-cmd <cmd>] [--test-cmd <cmd>] [--lint-cmd <cmd>] [--cleanup-worktree]\n  inspect          Query run telemetry [--repo <dir>] [--run <id>] [--stage <name>] [--failures-only] [--json]\n  install-skill    Install global agent-loop SKILL.md to ~/.agents/skills and link ~/.claude/skills [--agents-dir <dir>] [--claude-dir <dir>] [--no-claude-link]\n  uninstall-skill  Remove installed global agent-loop skill [--agents-dir <dir>] [--claude-dir <dir>]\n  help, --help     Show this help message"
    );
}

fn arg_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        eprintln!("Usage: agent-loop <freeze|verify-lock|check-gates|scanner-gate|run> [--repo <dir>]");
        process::exit(2);
    };
    let rest = &args[1..];
    let repo_dir = arg_val(rest, "--repo")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    match cmd {
        "help" | "--help" | "-h" => {
            print_help();
            process::exit(0);
        }
        "install-skill" => {
            let agents_dir = match arg_val(rest, "--agents-dir").map(PathBuf::from) {
                Some(d) => d,
                None => match default_agents_skills_dir() {
                    Ok(d) => d,
                    Err(e) => {
                        eprintln!("install-skill error: {}", e);
                        process::exit(2);
                    }
                },
            };
            let claude_dir = if rest.iter().any(|a| a == "--no-claude-link") {
                None
            } else {
                match arg_val(rest, "--claude-dir").map(PathBuf::from) {
                    Some(d) => Some(d),
                    None => default_claude_skills_dir().ok(),
                }
            };
            match install_skill(&agents_dir, claude_dir.as_deref()) {
                Ok(res) => {
                    println!("{}", res.message);
                    process::exit(0);
                }
                Err(e) => {
                    eprintln!("install-skill error: {}", e);
                    process::exit(1);
                }
            }
        }
        "uninstall-skill" => {
            let agents_dir = match arg_val(rest, "--agents-dir").map(PathBuf::from) {
                Some(d) => d,
                None => match default_agents_skills_dir() {
                    Ok(d) => d,
                    Err(e) => {
                        eprintln!("uninstall-skill error: {}", e);
                        process::exit(2);
                    }
                },
            };
            let claude_dir = match arg_val(rest, "--claude-dir").map(PathBuf::from) {
                Some(d) => Some(d),
                None => default_claude_skills_dir().ok(),
            };
            match uninstall_skill(&agents_dir, claude_dir.as_deref()) {
                Ok(msg) => {
                    println!("{}", msg);
                    process::exit(0);
                }
                Err(e) => {
                    eprintln!("uninstall-skill error: {}", e);
                    process::exit(1);
                }
            }
        }
        "freeze" => {
            let owner = arg_val(rest, "--owner").unwrap_or_else(|| "human".into());
            let res = freeze_front_door_contract(&repo_dir, &owner, false);
            println!("ok={} exit={} reason={}", res.ok, res.exit_code, res.reason);
            for issue in &res.issues {
                eprintln!("  [{}] {}: {}", issue.code, issue.source, issue.detail);
            }
            process::exit(res.exit_code);
        }
        "verify-lock" => {
            let res = verify_contract_lock(&repo_dir, None);
            println!("ok={} exit={} message={}", res.ok, res.exit_code, res.message);
            process::exit(res.exit_code);
        }
        "check-gates" => {
            let base = arg_val(rest, "--base").unwrap_or_else(|| "HEAD".into());
            let mut commands = Vec::new();
            if let Some(tc) = arg_val(rest, "--test-cmd") {
                commands.push(CommandGateSpec {
                    name: "tests".into(),
                    command: tc,
                    timeout_ms: 60_000,
                });
            }
            if let Some(lc) = arg_val(rest, "--lint-cmd") {
                commands.push(CommandGateSpec {
                    name: "lint".into(),
                    command: lc,
                    timeout_ms: 60_000,
                });
            }
            let res = run_all_gates(
                &repo_dir,
                &AllGatesConfig {
                    base_ref: &base,
                    scope_base_ref: &base,
                    expected_hashes: None,
                    allowed_paths: None,
                    test_files_only: false,
                    commands: &commands,
                    scanners: &[],
                    scanner_report_dir: None,
                    remaining_budget_ms: 120_000,
                },
            );
            for g in &res.results {
                println!("[{}] {} exit={}: {}", g.status, g.name, g.exit_code, g.message);
                for (r, w) in &g.violations {
                    eprintln!("  [{}] {}", r, w);
                }
            }
            process::exit(res.overall_exit_code);
        }
        "scanner-gate" => {
            let (Some(tool), Some(report)) = (rest.first(), rest.get(1)) else {
                eprintln!("Usage: agent-loop scanner-gate <semgrep|axe> <report.json>");
                process::exit(2);
            };
            let res = run_scanner_quality_gate(tool, &PathBuf::from(report), &[], &[]);
            println!("[{}] {}: {}", res.status, res.name, res.message);
            process::exit(res.exit_code);
        }
        "run" => {
            let (Some(worker_cmd), Some(auditor_cmd)) =
                (arg_val(rest, "--worker-cmd"), arg_val(rest, "--auditor-cmd"))
            else {
                eprintln!("agent-loop run requires --worker-cmd <cmd> and --auditor-cmd <cmd>");
                process::exit(2);
            };
            let mut cfg = LoopConfig::new(repo_dir);
            cfg.entry_point = "cli".into();
            if let Some(tc) = arg_val(rest, "--test-cmd") {
                cfg.gate_commands.push(CommandGateSpec {
                    name: "tests".into(),
                    command: tc,
                    timeout_ms: 60_000,
                });
            }
            if let Some(lc) = arg_val(rest, "--lint-cmd") {
                cfg.gate_commands.push(CommandGateSpec {
                    name: "lint".into(),
                    command: lc,
                    timeout_ms: 60_000,
                });
            }
            cfg.keep_worktree = !rest.iter().any(|a| a == "--cleanup-worktree");

            let worker = CliWorker {
                worker_cmd,
                research_cmd: arg_val(rest, "--research-cmd"),
                simplify_cmd: arg_val(rest, "--simplify-cmd"),
            };
            let doubt = arg_val(rest, "--doubt-cmd").map(|c| CliDoubtReviewer { doubt_cmd: c });
            let auditor = CliAuditorRunner { auditor_cmd };

            let outcome = run_autonomous_loop(
                &cfg,
                &worker,
                doubt.as_ref().map(|d| d as &dyn agent_loop::loop_harness::DoubtReviewer),
                &auditor,
            );
            println!(
                "status={} exit={} halt={:?} reason={:?}",
                outcome.status, outcome.exit_code, outcome.halt_code, outcome.reason
            );
            if let Some(p) = &outcome.packet {
                println!("decision_packet={}", p.md_path.display());
            }
            if let Some(e) = &outcome.escalation_path {
                println!("escalation={}", e.display());
            }
            process::exit(outcome.exit_code);
        }
        "inspect" => {
            let opts = InspectOptions {
                run_id: arg_val(rest, "--run"),
                stage_filter: arg_val(rest, "--stage"),
                failures_only: rest.iter().any(|a| a == "--failures-only"),
            };
            match inspect_run(&repo_dir, &opts) {
                Ok(report) => {
                    if rest.iter().any(|a| a == "--json") {
                        println!("{}", render_inspect_json(&report));
                    } else {
                        println!("{}", render_inspect_text(&report));
                    }
                    process::exit(0);
                }
                Err(e) => {
                    eprintln!("inspect error: {}", e);
                    process::exit(2);
                }
            }
        }
        other => {
            eprintln!("Unknown subcommand: {}", other);
            process::exit(2);
        }
    }
}
