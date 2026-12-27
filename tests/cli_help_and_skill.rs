use std::fs;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn cli_help_and_install_skill_subcommands_work_end_to_end() {
    let exe = env!("CARGO_BIN_EXE_agent-loop");

    // --help and help must exit 0 with full subcommand reference
    for flag in ["--help", "-h", "help"] {
        let out = Command::new(exe).arg(flag).output().unwrap();
        assert!(out.status.success(), "flag {} should exit 0", flag);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("freeze"));
        assert!(stdout.contains("run"));
        assert!(stdout.contains("inspect"));
        assert!(stdout.contains("install-skill"));
    }

    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let base = std::env::temp_dir().join(format!("cli-skill-test-{}", nanos));
    let agents_dir = base.join("agents");
    let claude_dir = base.join("claude");

    let inst = Command::new(exe)
        .args([
            "install-skill",
            "--agents-dir",
            &agents_dir.to_string_lossy(),
            "--claude-dir",
            &claude_dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(
        inst.status.success(),
        "install-skill failed: {}",
        String::from_utf8_lossy(&inst.stderr)
    );
    assert!(agents_dir.join("agent-loop/SKILL.md").exists());
    assert!(claude_dir.join("agent-loop/SKILL.md").exists());

    let uninst = Command::new(exe)
        .args([
            "uninstall-skill",
            "--agents-dir",
            &agents_dir.to_string_lossy(),
            "--claude-dir",
            &claude_dir.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert!(uninst.status.success());
    assert!(!agents_dir.join("agent-loop").exists());
    assert!(!claude_dir.join("agent-loop").exists());

    let _ = fs::remove_dir_all(&base);
}
