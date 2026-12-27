use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const EMBEDDED_SKILL_MD: &str = include_str!("../skills/agent-loop/SKILL.md");
pub const SKILL_NAME: &str = "agent-loop";

#[derive(Debug, Clone)]
pub struct SkillInstallResult {
    pub skill_file: PathBuf,
    pub claude_link: Option<PathBuf>,
    pub message: String,
}

fn user_home_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let var = "USERPROFILE";
    #[cfg(not(target_os = "windows"))]
    let var = "HOME";
    env::var(var)
        .map(PathBuf::from)
        .map_err(|_| format!("{} environment variable is not set", var))
}

pub fn default_agents_skills_dir() -> Result<PathBuf, String> {
    Ok(user_home_dir()?.join(".agents").join("skills"))
}

pub fn default_claude_skills_dir() -> Result<PathBuf, String> {
    Ok(user_home_dir()?.join(".claude").join("skills"))
}

fn remove_dir_link(link_path: &Path) -> Result<(), String> {
    if !link_path.exists() && fs::symlink_metadata(link_path).is_err() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        // Removing a Windows directory junction uses remove_dir (never remove_dir_all, which would follow the junction).
        fs::remove_dir(link_path)
            .or_else(|_| fs::remove_file(link_path))
            .map_err(|e| format!("Failed removing existing link {}: {}", link_path.display(), e))
    }
    #[cfg(not(target_os = "windows"))]
    {
        fs::remove_file(link_path)
            .or_else(|_| fs::remove_dir(link_path))
            .map_err(|e| format!("Failed removing existing link {}: {}", link_path.display(), e))
    }
}

fn create_dir_link(link_path: &Path, target_dir: &Path) -> Result<(), String> {
    if let Some(parent) = link_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {}", parent.display(), e))?;
    }
    remove_dir_link(link_path)?;

    #[cfg(target_os = "windows")]
    {
        let out = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link_path.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed invoking mklink /J: {}", e))?;
        if !out.status.success() {
            return Err(format!(
                "mklink /J failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::os::unix::fs::symlink(target_dir, link_path)
            .map_err(|e| format!("Failed creating symlink {}: {}", link_path.display(), e))
    }
}

pub fn install_skill(
    agents_skills_dir: &Path,
    claude_skills_dir: Option<&Path>,
) -> Result<SkillInstallResult, String> {
    let target_dir = agents_skills_dir.join(SKILL_NAME);
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed creating {}: {}", target_dir.display(), e))?;

    let skill_file = target_dir.join("SKILL.md");
    fs::write(&skill_file, EMBEDDED_SKILL_MD)
        .map_err(|e| format!("Failed writing {}: {}", skill_file.display(), e))?;

    let claude_link = if let Some(cdir) = claude_skills_dir {
        let link = cdir.join(SKILL_NAME);
        create_dir_link(&link, &target_dir)?;
        Some(link)
    } else {
        None
    };

    let message = match &claude_link {
        Some(link) => format!(
            "Installed skill at {} and linked {}",
            skill_file.display(),
            link.display()
        ),
        None => format!("Installed skill at {}", skill_file.display()),
    };

    Ok(SkillInstallResult {
        skill_file,
        claude_link,
        message,
    })
}

pub fn uninstall_skill(
    agents_skills_dir: &Path,
    claude_skills_dir: Option<&Path>,
) -> Result<String, String> {
    if let Some(cdir) = claude_skills_dir {
        let link = cdir.join(SKILL_NAME);
        remove_dir_link(&link)?;
    }
    let target_dir = agents_skills_dir.join(SKILL_NAME);
    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)
            .map_err(|e| format!("Failed removing {}: {}", target_dir.display(), e))?;
    }
    Ok(format!("Uninstalled skill from {}", target_dir.display()))
}
