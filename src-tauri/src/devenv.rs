//! Developer environment: WSL, Docker and development processes. Data and rules.
//! Collection lives in `devenv_collect.rs`. Nothing here starts, stops or removes anything.
use crate::docker::{Container, DockerSpace};
use crate::engine::{Thresholds, fix};
use crate::model::*;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct VirtualDisk {
    pub path: String,
    /// Space used on the Windows drive (sparse disks use less than their nominal size).
    pub bytes: u64,
    /// e.g. "Ubuntu" or "Docker Desktop".
    pub owner: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct WslDistro {
    pub name: String,
    pub version: u32,
    pub default: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct WslInfo {
    pub distros: Vec<WslDistro>,
    pub virtual_disks: Vec<VirtualDisk>,
    /// The WSL 2 virtual machine (vmmem / vmmemWSL) is running.
    pub vm_running: bool,
    pub vm_memory_bytes: Option<u64>,
    /// `memory=` from the [wsl2] section of %UserProfile%\.wslconfig, as written.
    pub memory_limit: Option<String>,
    pub config_found: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum DockerState {
    NotInstalled,
    NotRunning,
    Running,
    /// Docker Desktop is running but its engine did not answer.
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DockerInfo {
    pub state: DockerState,
    pub version: Option<String>,
    pub detail: Option<String>,
    pub space: Option<DockerSpace>,
    pub containers: Vec<Container>,
}

impl Default for DockerInfo {
    fn default() -> Self {
        Self {
            state: DockerState::NotInstalled,
            version: None,
            detail: None,
            space: None,
            containers: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum DevKind {
    /// A runtime listening on a TCP port: a development server.
    DevServer,
    /// Gradle, Kotlin and Maven daemons, which stay running between builds by design.
    BuildDaemon,
    Database,
    /// Node, Python, Java and similar processes not listening on a port.
    Runtime,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DevProcess {
    pub pid: u32,
    pub name: String,
    pub kind: DevKind,
    /// e.g. "Vite", "Django", "Gradle daemon".
    pub tool: Option<String>,
    pub ports: Vec<u16>,
    pub mem_bytes: u64,
    pub uptime_secs: u64,
    /// The process that started it is gone, it has no window and it has run for over an hour.
    pub orphaned: bool,
    /// Command line, shortened; shown locally only, never logged.
    pub command: String,
}

/// Editors and container tools, summed per application.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DevApp {
    pub name: String,
    pub processes: u32,
    pub mem_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DevReport {
    pub collected_ms: i64,
    pub wsl: WslInfo,
    pub docker: DockerInfo,
    pub apps: Vec<DevApp>,
    pub processes: Vec<DevProcess>,
    pub problems: Vec<String>,
}

const GIB: f64 = 1_073_741_824.0;

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB)
}

pub fn findings(r: &DevReport, t: &Thresholds) -> Vec<Finding> {
    let mut out = Vec::new();
    let running = r
        .docker
        .containers
        .iter()
        .filter(|c| c.state == "running")
        .count();

    if r.docker.state == DockerState::Running
        && running == 0
        && let Some(mem) = r.wsl.vm_memory_bytes
        && mem as f64 >= GIB
    {
        out.push(Finding {
            id: "DEV-DOCKER-IDLE-001".into(),
            category: Category::Memory,
            title: "Docker is using memory with no containers running".into(),
            description: "Docker Desktop keeps its virtual machine running even when no container is.".into(),
            evidence: vec![
                format!("No running containers ({} stopped)", r.docker.containers.len()),
                format!("The WSL virtual machine holds {}", gb(mem)),
            ],
            hypothesis: "Docker Desktop was left running after use.".into(),
            alternatives: vec!["Another WSL distribution is using the same virtual machine".into()],
            confidence: 0.8,
            severity: Severity::Low,
            affected_processes: vec!["Docker Desktop".into(), "vmmem".into()],
            fixes: vec![
                fix(FixClass::Moderate, "Quit Docker Desktop when you are not using containers", "Containers cannot be started until it runs again", false, false, true),
                fix(FixClass::Moderate, "Lower Docker's memory limit in Docker Desktop settings or %UserProfile%\\.wslconfig", "Containers that need more memory will slow down or fail", false, true, true),
            ],
            estimated_impact: format!("Up to {} returned to Windows", gb(mem)),
            verification: "vmmem memory drops after quitting Docker Desktop".into(),
        });
    }

    if let Some(space) = &r.docker.space {
        let reclaimable = space.reclaimable();
        if reclaimable as f64 >= t.reclaimable_gb * GIB {
            out.push(Finding {
                id: "DEV-DOCKER-SPACE-001".into(),
                category: Category::Storage,
                title: "Docker is holding space it does not need".into(),
                description: "Unused images, build cache and stopped containers take up space in Docker's virtual disk.".into(),
                evidence: vec![
                    format!("Unused images: {}", gb(space.unused_images_bytes)),
                    format!("Unused build cache: {}", gb(space.build_cache_reclaimable)),
                    format!("Stopped containers: {}", gb(space.stopped_containers_bytes)),
                    format!("Volumes ({}): not counted, they hold data", gb(space.volumes_bytes)),
                ],
                hypothesis: "Images and build layers accumulate with each build and pull.".into(),
                alternatives: vec!["Images you keep on purpose for offline use".into()],
                confidence: 0.9,
                severity: Severity::Low,
                affected_processes: vec![],
                fixes: vec![fix(
                    FixClass::Moderate,
                    "In a terminal: docker container prune, docker image prune -a, docker builder prune. These do not remove volumes.",
                    "Removed images are downloaded or rebuilt when next needed",
                    false,
                    false,
                    false,
                )],
                estimated_impact: format!(
                    "About {} freed inside Docker's virtual disk; the disk file itself shrinks only after compacting it",
                    gb(reclaimable)
                ),
                verification: "docker system df shows less reclaimable space".into(),
            });
        }
    }

    let large: Vec<&VirtualDisk> = r
        .wsl
        .virtual_disks
        .iter()
        .filter(|d| d.bytes as f64 >= t.virtual_disk_large_gb * GIB)
        .collect();
    if !large.is_empty() {
        out.push(Finding {
            id: "DEV-VDISK-001".into(),
            category: Category::Storage,
            title: "WSL or Docker virtual disks are large".into(),
            description: "Virtual disks grow as files are added inside them but do not shrink by themselves.".into(),
            evidence: large.iter().map(|d| format!("{}: {} ({})", d.owner, gb(d.bytes), d.path)).collect(),
            hypothesis: "Space freed inside the disk is not returned to Windows until the disk is compacted.".into(),
            alternatives: vec!["The data inside is all in use".into()],
            confidence: 0.75,
            severity: Severity::Low,
            affected_processes: vec![],
            fixes: vec![fix(
                FixClass::Advanced,
                "Free space inside first (for Docker: the prune commands), run wsl --shutdown, then compact the disk with Optimize-VHD or diskpart. Back up first.",
                "Compacting a disk in use or interrupting it can damage the data inside",
                true,
                false,
                false,
            )],
            estimated_impact: "Depends on free space inside the disk; not measured".into(),
            verification: "Virtual disk file is smaller".into(),
        });
    }

    let servers: Vec<&DevProcess> = r
        .processes
        .iter()
        .filter(|p| p.kind == DevKind::DevServer)
        .collect();
    if servers.len() >= t.dev_servers_many {
        let memory: u64 = servers.iter().map(|p| p.mem_bytes).sum();
        out.push(Finding {
            id: "DEV-SERVERS-001".into(),
            category: Category::Background,
            title: "Several development servers are running".into(),
            description: "Each one watches files and uses memory and CPU even when you are not working on it.".into(),
            evidence: {
                let mut e = vec![format!("{} servers using {} in total (limit {})", servers.len(), gb(memory), t.dev_servers_many)];
                e.extend(servers.iter().map(|p| {
                    let ports: Vec<String> = p.ports.iter().map(u16::to_string).collect();
                    format!("{} on port {} ({:.0} min)", p.tool.as_deref().unwrap_or(&p.name), ports.join(", "), p.uptime_secs as f64 / 60.0)
                }));
                e
            },
            hypothesis: "Servers started for earlier work were left running.".into(),
            alternatives: vec!["You are working on several projects at once".into()],
            confidence: 0.85,
            severity: Severity::Low,
            affected_processes: servers.iter().map(|p| format!("{} ({})", p.name, p.pid)).collect(),
            fixes: vec![fix(FixClass::Moderate, "Stop the servers you are not using (Ctrl+C in their terminals)", "Unsaved state in those servers is lost", false, false, true)],
            estimated_impact: format!("Up to {} of memory and their file-watching load", gb(memory)),
            verification: "Fewer development servers listening".into(),
        });
    }

    let orphans: Vec<&DevProcess> = r.processes.iter().filter(|p| p.orphaned).collect();
    if !orphans.is_empty() {
        let memory: u64 = orphans.iter().map(|p| p.mem_bytes).sum();
        out.push(Finding {
            id: "DEV-ORPHANS-001".into(),
            category: Category::Background,
            title: "Development processes were left behind".into(),
            description: "These processes outlived the terminal or tool that started them and have no window.".into(),
            evidence: orphans
                .iter()
                .map(|p| format!("{} ({}), running {:.1} h, {}", p.name, p.pid, p.uptime_secs as f64 / 3600.0, gb(p.mem_bytes)))
                .collect(),
            hypothesis: "A terminal or editor closed without stopping the processes it started.".into(),
            alternatives: vec!["Background services you started on purpose".into()],
            confidence: 0.65,
            severity: Severity::Low,
            affected_processes: orphans.iter().map(|p| format!("{} ({})", p.name, p.pid)).collect(),
            fixes: vec![fix(FixClass::Moderate, "If you do not recognise them as needed, end them in Task Manager", "Work in progress inside them is lost", false, false, true)],
            estimated_impact: format!("About {} of memory", gb(memory)),
            verification: "The processes are no longer running".into(),
        });
    }

    let daemons: Vec<&DevProcess> = r
        .processes
        .iter()
        .filter(|p| p.kind == DevKind::BuildDaemon)
        .collect();
    let daemon_memory: u64 = daemons.iter().map(|p| p.mem_bytes).sum();
    if daemon_memory as f64 >= 1.5 * GIB {
        out.push(Finding {
            id: "DEV-DAEMONS-001".into(),
            category: Category::Background,
            title: "Build daemons are holding memory".into(),
            description: "Gradle and Kotlin daemons stay running after builds to make the next build faster.".into(),
            evidence: vec![format!("{} daemons using {}", daemons.len(), gb(daemon_memory))],
            hypothesis: "Daemons from earlier builds, possibly from different tool versions, are still running.".into(),
            alternatives: vec!["You are building frequently and benefit from them".into()],
            confidence: 0.8,
            severity: Severity::Low,
            affected_processes: daemons.iter().map(|p| format!("{} ({})", p.name, p.pid)).collect(),
            fixes: vec![fix(FixClass::Moderate, "Stop them with gradle --stop when you are done building", "The next build starts more slowly", false, false, true)],
            estimated_impact: format!("About {} of memory", gb(daemon_memory)),
            verification: "Build daemon memory is lower".into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(kind: DevKind, mem_mb: u64, orphaned: bool) -> DevProcess {
        DevProcess {
            pid: 1,
            name: "node.exe".into(),
            kind,
            tool: Some("Vite".into()),
            ports: vec![5173],
            mem_bytes: mem_mb << 20,
            uptime_secs: 7200,
            orphaned,
            command: String::new(),
        }
    }

    fn ids(r: &DevReport) -> Vec<String> {
        findings(r, &Thresholds::default())
            .into_iter()
            .map(|f| f.id)
            .collect()
    }

    #[test]
    fn a_quiet_environment_has_no_findings() {
        let r = DevReport {
            processes: vec![
                process(DevKind::DevServer, 100, false),
                process(DevKind::Runtime, 50, false),
            ],
            ..Default::default()
        };
        assert!(ids(&r).is_empty());
    }

    #[test]
    fn idle_docker_needs_a_reachable_engine_and_real_memory() {
        let mut r = DevReport {
            docker: DockerInfo {
                state: DockerState::Running,
                ..Default::default()
            },
            wsl: WslInfo {
                vm_running: true,
                vm_memory_bytes: Some(3 << 30),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(ids(&r), vec!["DEV-DOCKER-IDLE-001"]);
        r.docker.containers.push(Container {
            name: "web".into(),
            image: "nginx".into(),
            state: "running".into(),
            status: String::new(),
            writable_bytes: 0,
        });
        assert!(ids(&r).is_empty());
        r.docker.containers.clear();
        r.docker.state = DockerState::NotRunning;
        assert!(ids(&r).is_empty());
    }

    #[test]
    fn docker_space_ignores_volumes() {
        let mut r = DevReport::default();
        r.docker.space = Some(DockerSpace {
            volumes_bytes: 100 << 30,
            unused_images_bytes: 2 << 30,
            ..Default::default()
        });
        assert!(ids(&r).is_empty());
        r.docker.space.as_mut().unwrap().build_cache_reclaimable = 4 << 30;
        let f = findings(&r, &Thresholds::default());
        assert_eq!(f[0].id, "DEV-DOCKER-SPACE-001");
        assert!(f[0].fixes[0].summary.contains("do not remove volumes"));
        assert!(!f[0].fixes[0].automated);
    }

    #[test]
    fn servers_orphans_daemons_and_large_disks() {
        let mut r = DevReport {
            processes: vec![process(DevKind::DevServer, 100, false); 3],
            ..Default::default()
        };
        r.processes.push(process(DevKind::Runtime, 300, true));
        r.processes.push(process(DevKind::BuildDaemon, 1600, false));
        r.wsl.virtual_disks.push(VirtualDisk {
            path: "x.vhdx".into(),
            bytes: 40 << 30,
            owner: "Ubuntu".into(),
        });
        assert_eq!(
            ids(&r),
            vec![
                "DEV-VDISK-001",
                "DEV-SERVERS-001",
                "DEV-ORPHANS-001",
                "DEV-DAEMONS-001"
            ]
        );
    }
}
