use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use agent_loop::skill_installer::{install_skill, uninstall_skill, EMBEDDED_SKILL_MD};

#[test]
fn skill_installer_installs_links_and_uninstalls_idempotently() {
    assert!(EMBEDDED_SKILL_MD.starts_with("---"));
    assert!(EMBEDDED_SKILL_MD.contains("name: agent-loop"));
    assert!(EMBEDDED_SKILL_MD.contains("APPROVE|REQUEST_CHANGES"));
    assert!(EMBEDDED_SKILL_MD.contains("actionable|trivial"));

    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let base = std::env::temp_dir().join(format!("skill-installer-test-{}", nanos));
    let agents_dir = base.join("agents-skills");
    let claude_dir = base.join("claude-skills");

    let res = install_skill(&agents_dir, Some(&claude_dir)).unwrap();
    assert!(res.skill_file.exists());
    let link = res.claude_link.as_ref().unwrap();
    assert!(link.join("SKILL.md").exists());
    assert_eq!(fs::read_to_string(link.join("SKILL.md")).unwrap(), EMBEDDED_SKILL_MD);

    // Idempotent re-install must succeed cleanly
    let res2 = install_skill(&agents_dir, Some(&claude_dir)).unwrap();
    assert!(res2.skill_file.exists());

    // Uninstall removes link and skill directory cleanly
    let msg = uninstall_skill(&agents_dir, Some(&claude_dir)).unwrap();
    assert!(msg.contains("Uninstalled"));
    assert!(!res2.skill_file.exists());
    assert!(!link.exists());

    let _ = fs::remove_dir_all(&base);
}
