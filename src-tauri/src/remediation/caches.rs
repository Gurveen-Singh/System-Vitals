//! Browser and package download caches: where they are, and whether their program is running.
//! Only cache folders are listed: never cookies, history, passwords, bookmarks, extensions or
//! site storage, which browsers keep in other folders of the same profile.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Chrome,
    Edge,
    Brave,
    Firefox,
    Npm,
    Pip,
    Yarn,
}

impl Program {
    pub fn name(self) -> &'static str {
        match self {
            Program::Chrome => "Chrome",
            Program::Edge => "Edge",
            Program::Brave => "Brave",
            Program::Firefox => "Firefox",
            Program::Npm => "npm",
            Program::Pip => "pip",
            Program::Yarn => "Yarn",
        }
    }

    /// Whether one of the running processes (lower-case name and command line) is this program.
    pub fn is_running(self, processes: &[(String, String)]) -> bool {
        processes.iter().any(|(name, cmd)| match self {
            Program::Chrome => name == "chrome.exe",
            Program::Edge => name == "msedge.exe",
            Program::Brave => name == "brave.exe",
            Program::Firefox => name == "firefox.exe",
            Program::Npm => {
                name == "node.exe" && (cmd.contains("npm-cli.js") || cmd.contains("npx-cli.js"))
            }
            Program::Yarn => {
                name == "node.exe" && (cmd.contains("yarn.js") || cmd.contains("yarn.cjs"))
            }
            Program::Pip => {
                name.starts_with("pip") || (name.starts_with("python") && cmd.contains("-m pip"))
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheLocation {
    /// Stable for one review: the program and the folder.
    pub id: String,
    pub program: Program,
    /// For example "Default profile, Cache".
    pub label: String,
    pub path: PathBuf,
}

/// Chromium keeps these per profile; everything else in the profile is left alone.
const CHROMIUM_CACHES: [&str; 3] = ["Cache", "Code Cache", "GPUCache"];

fn is_chromium_profile(name: &str) -> bool {
    name == "Default" || name.starts_with("Profile ")
}

/// The caches that exist under the user's local app data folder.
pub fn locations(local: &Path) -> Vec<CacheLocation> {
    let mut out = Vec::new();
    let mut add = |program: Program, label: String, path: PathBuf| {
        if path.is_dir() {
            out.push(CacheLocation {
                id: format!(
                    "{}:{}",
                    program.name(),
                    path.to_string_lossy().to_lowercase()
                ),
                program,
                label,
                path,
            });
        }
    };
    for (program, user_data) in [
        (Program::Chrome, r"Google\Chrome\User Data"),
        (Program::Edge, r"Microsoft\Edge\User Data"),
        (Program::Brave, r"BraveSoftware\Brave-Browser\User Data"),
    ] {
        let Ok(profiles) = std::fs::read_dir(local.join(user_data)) else {
            continue;
        };
        let mut names: Vec<String> = profiles
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| is_chromium_profile(n))
            .collect();
        names.sort();
        for profile in names {
            for cache in CHROMIUM_CACHES {
                add(
                    program,
                    format!("{profile} profile, {cache}"),
                    local.join(user_data).join(&profile).join(cache),
                );
            }
        }
    }
    if let Ok(profiles) = std::fs::read_dir(local.join(r"Mozilla\Firefox\Profiles")) {
        let mut names: Vec<String> = profiles
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for profile in names {
            add(
                Program::Firefox,
                format!("{profile} profile, cache2"),
                local
                    .join(r"Mozilla\Firefox\Profiles")
                    .join(&profile)
                    .join("cache2"),
            );
        }
    }
    add(
        Program::Npm,
        "Package cache".into(),
        local.join("npm-cache"),
    );
    add(
        Program::Pip,
        "Package cache".into(),
        local.join(r"pip\cache"),
    );
    add(
        Program::Yarn,
        "Package cache".into(),
        local.join(r"Yarn\Cache"),
    );
    out
}

/// Running processes as (lower-case name, lower-case command line).
pub fn running_processes() -> Vec<(String, String)> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet),
    );
    sys.processes()
        .values()
        .map(|p| {
            let cmd = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            (
                p.name().to_string_lossy().to_lowercase(),
                cmd.to_lowercase(),
            )
        })
        .collect()
}
