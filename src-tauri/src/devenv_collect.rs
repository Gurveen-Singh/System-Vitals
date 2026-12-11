//! Reads WSL, Docker and development-process information. Read-only: no command is run, and
//! Docker is only queried through its engine API.
use crate::devenv::*;
use crate::docker::{self, DockerError};
use crate::ownership;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const COMMAND_CHARS: usize = 300;
const ORPHAN_AFTER_SECS: u64 = 3600;
/// Ports from here up are usually temporary or private connections, not servers.
const EPHEMERAL_PORTS: u16 = 49152;

pub enum Classified {
    /// Summed per application (editors, Docker Desktop, the WSL virtual machine).
    App(&'static str),
    Process(DevKind, Option<String>),
}

const APPS: &[(&str, &str)] = &[
    ("code.exe", "Visual Studio Code"),
    ("cursor.exe", "Cursor"),
    ("devenv.exe", "Visual Studio"),
    ("idea64.exe", "IntelliJ IDEA"),
    ("pycharm64.exe", "PyCharm"),
    ("webstorm64.exe", "WebStorm"),
    ("rider64.exe", "Rider"),
    ("clion64.exe", "CLion"),
    ("goland64.exe", "GoLand"),
    ("studio64.exe", "Android Studio"),
    ("docker desktop.exe", "Docker Desktop"),
    ("com.docker.backend.exe", "Docker Desktop"),
    ("com.docker.build.exe", "Docker Desktop"),
    ("com.docker.dev-envs.exe", "Docker Desktop"),
    ("vmmem", "WSL virtual machine"),
    ("vmmem.exe", "WSL virtual machine"),
    ("vmmemwsl", "WSL virtual machine"),
    ("vmmemwsl.exe", "WSL virtual machine"),
];

const DATABASES: &[(&str, &str)] = &[
    ("postgres.exe", "PostgreSQL"),
    ("mysqld.exe", "MySQL"),
    ("mariadbd.exe", "MariaDB"),
    ("mongod.exe", "MongoDB"),
    ("redis-server.exe", "Redis"),
    ("memurai.exe", "Memurai"),
    ("sqlservr.exe", "SQL Server"),
];

const RUNTIMES: &[&str] = &[
    "node.exe",
    "python.exe",
    "pythonw.exe",
    "deno.exe",
    "bun.exe",
    "java.exe",
    "javaw.exe",
    "dotnet.exe",
    "ruby.exe",
    "php.exe",
    "php-cgi.exe",
];

/// Recognised from the command line, in order.
const TOOLS: &[(&str, &str)] = &[
    ("gradledaemon", "Gradle daemon"),
    ("kotlincompiledaemon", "Kotlin daemon"),
    ("kotlin.daemon", "Kotlin daemon"),
    ("mvnd", "Maven daemon"),
    ("vite", "Vite"),
    ("webpack", "webpack"),
    ("next dev", "Next.js"),
    ("next\\dist", "Next.js"),
    ("react-scripts", "Create React App"),
    ("nuxt", "Nuxt"),
    ("astro", "Astro"),
    ("@angular", "Angular"),
    ("nodemon", "nodemon"),
    ("runserver", "Django"),
    ("flask", "Flask"),
    ("uvicorn", "Uvicorn"),
    ("gunicorn", "Gunicorn"),
    ("jupyter", "Jupyter"),
    ("dotnet watch", "dotnet watch"),
    ("http.server", "Python http.server"),
    ("live-server", "live-server"),
];

pub fn classify(name: &str, command: &str, listening: bool) -> Option<Classified> {
    let name = name.to_lowercase();
    if let Some((_, app)) = APPS.iter().find(|(n, _)| *n == name) {
        return Some(Classified::App(app));
    }
    if let Some((_, db)) = DATABASES.iter().find(|(n, _)| *n == name) {
        return Some(Classified::Process(DevKind::Database, Some(db.to_string())));
    }
    if !RUNTIMES.contains(&name.as_str()) {
        return None;
    }
    let cmd = command.to_lowercase();
    let tool = TOOLS
        .iter()
        .find(|(pattern, _)| cmd.contains(pattern))
        .map(|(_, t)| t.to_string());
    let kind = if tool.as_deref().is_some_and(|t| t.ends_with("daemon")) {
        DevKind::BuildDaemon
    } else if listening {
        DevKind::DevServer
    } else {
        DevKind::Runtime
    };
    Some(Classified::Process(kind, tool))
}

/// `memory=` in the [wsl2] section of a .wslconfig file.
pub fn wsl_memory_limit(text: &str) -> Option<String> {
    let mut in_wsl2 = false;
    for line in text.lines() {
        let line = line.split(['#', ';']).next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_wsl2 = line.eq_ignore_ascii_case("[wsl2]");
        } else if in_wsl2
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("memory")
        {
            return Some(value.trim().to_string());
        }
    }
    None
}

fn disk_size(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    Some(crate::storage_scan::on_disk(path).unwrap_or(meta.len()))
}

fn wsl(problems: &mut Vec<String>) -> WslInfo {
    let mut info = WslInfo::default();
    let mut disks: Vec<VirtualDisk> = Vec::new();
    let add_disk = |path: PathBuf, owner: &str, disks: &mut Vec<VirtualDisk>| {
        let key = path.to_string_lossy().to_lowercase();
        if disks.iter().any(|d| d.path.to_lowercase() == key) {
            return;
        }
        if let Some(bytes) = disk_size(&path) {
            disks.push(VirtualDisk {
                path: path.to_string_lossy().into_owned(),
                bytes,
                owner: owner.to_string(),
            });
        }
    };
    #[cfg(windows)]
    {
        use crate::winreg::*;
        const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
        let default = values(HKEY_CURRENT_USER, LXSS)
            .unwrap_or_default()
            .into_iter()
            .find(|(n, _, _)| n == "DefaultDistribution")
            .map(|(_, _, d)| text(&d));
        match subkeys(HKEY_CURRENT_USER, LXSS) {
            Ok(keys) => {
                for key in keys {
                    let vals =
                        values(HKEY_CURRENT_USER, &format!(r"{LXSS}\{key}")).unwrap_or_default();
                    let get = |n: &str| {
                        vals.iter()
                            .find(|(name, _, _)| name == n)
                            .map(|(_, _, d)| d.clone())
                    };
                    let Some(name) = get("DistributionName").map(|d| text(&d)) else {
                        continue;
                    };
                    let version = get("Version").and_then(|d| dword(&d)).unwrap_or(1);
                    if let Some(base) = get("BasePath").map(|d| text(&d)) {
                        let base = base.trim_start_matches(r"\\?\").to_string();
                        add_disk(Path::new(&base).join("ext4.vhdx"), &name, &mut disks);
                    }
                    info.distros.push(WslDistro {
                        default: default.as_deref() == Some(key.as_str()),
                        name,
                        version,
                    });
                }
            }
            Err(e) => problems.push(format!("WSL distributions: registry error {}", e.0)),
        }
    }
    // Docker Desktop keeps its data disk outside the registered distributions.
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let docker = Path::new(&local).join(r"Docker\wsl");
        for sub in ["disk", "data", "main"] {
            if let Ok(entries) = std::fs::read_dir(docker.join(sub)) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("vhdx"))
                    {
                        add_disk(p, "Docker Desktop", &mut disks);
                    }
                }
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && let Ok(text) = std::fs::read_to_string(Path::new(&profile).join(".wslconfig"))
    {
        info.config_found = true;
        info.memory_limit = wsl_memory_limit(&text);
    }
    disks.sort_by_key(|d| std::cmp::Reverse(d.bytes));
    info.virtual_disks = disks;
    info
}

fn docker_info() -> DockerInfo {
    let installed = std::env::var("ProgramFiles").is_ok_and(|p| {
        Path::new(&p)
            .join(r"Docker\Docker\Docker Desktop.exe")
            .exists()
    });
    match docker::get(docker::PIPE, "/version") {
        Err(DockerError::NotRunning) => DockerInfo {
            state: if installed {
                DockerState::NotRunning
            } else {
                DockerState::NotInstalled
            },
            ..Default::default()
        },
        Err(DockerError::Failed(e)) => DockerInfo {
            state: DockerState::Unreachable,
            detail: Some(e),
            ..Default::default()
        },
        Ok(version) => {
            let mut info = DockerInfo {
                state: DockerState::Running,
                version: version
                    .get("Version")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                ..Default::default()
            };
            match docker::get(docker::PIPE, "/system/df") {
                Ok(df) => {
                    let (space, containers) = docker::parse_df(&df);
                    info.space = Some(space);
                    info.containers = containers;
                }
                Err(DockerError::Failed(e)) => info.detail = Some(e),
                Err(DockerError::NotRunning) => {
                    info.detail = Some("Docker stopped during the query".into())
                }
            }
            info
        }
    }
}

pub fn collect() -> DevReport {
    let mut problems = Vec::new();
    let wsl_info = wsl(&mut problems);
    let docker = docker_info();

    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet),
    );
    let ports = listening_ports();
    let windows = ownership::pids_with_windows();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    let mut apps: HashMap<&'static str, DevApp> = HashMap::new();
    let mut processes = Vec::new();
    let mut vm = (false, 0u64);
    for p in sys.processes().values() {
        let pid = p.pid().as_u32();
        let name = p.name().to_string_lossy().into_owned();
        let command: String = p
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let own_ports = ports.get(&pid).cloned().unwrap_or_default();
        match classify(&name, &command, !own_ports.is_empty()) {
            None => {}
            Some(Classified::App(app)) => {
                let a = apps.entry(app).or_insert(DevApp {
                    name: app.to_string(),
                    processes: 0,
                    mem_bytes: 0,
                });
                a.processes += 1;
                a.mem_bytes += p.memory();
                if app == "WSL virtual machine" {
                    vm = (true, vm.1 + p.memory());
                }
            }
            Some(Classified::Process(kind, tool)) => {
                let uptime_secs = now.saturating_sub(p.start_time());
                // A recorded parent that is gone, or a newer process reusing its ID.
                let parent_alive = p
                    .parent()
                    .and_then(|pp| sys.process(pp))
                    .is_some_and(|pp| pp.start_time() <= p.start_time());
                let orphaned = matches!(kind, DevKind::Runtime | DevKind::DevServer)
                    && !parent_alive
                    && !windows.contains(&pid)
                    && uptime_secs > ORPHAN_AFTER_SECS;
                processes.push(DevProcess {
                    pid,
                    name,
                    kind,
                    tool,
                    ports: own_ports,
                    mem_bytes: p.memory(),
                    uptime_secs,
                    orphaned,
                    command: command.chars().take(COMMAND_CHARS).collect(),
                });
            }
        }
    }
    let mut info = wsl_info;
    info.vm_running = vm.0;
    // The VM process is protected; a zero reading means it could not be read.
    info.vm_memory_bytes = (vm.0 && vm.1 > 0).then_some(vm.1);
    let mut apps: Vec<DevApp> = apps.into_values().collect();
    apps.sort_by_key(|a| std::cmp::Reverse(a.mem_bytes));
    processes.sort_by(|a, b| {
        (a.kind as u8)
            .cmp(&(b.kind as u8))
            .then(b.mem_bytes.cmp(&a.mem_bytes))
    });
    DevReport {
        collected_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
        wsl: info,
        docker,
        apps,
        processes,
        problems,
    }
}

/// Listening TCP ports below the ephemeral range, by process ID (IPv4 and IPv6).
#[cfg(windows)]
pub fn listening_ports() -> HashMap<u32, Vec<u16>> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let mut out: HashMap<u32, HashSet<u16>> = HashMap::new();
    for (family, row_size) in [
        (AF_INET.0 as u32, size_of::<MIB_TCPROW_OWNER_PID>()),
        (AF_INET6.0 as u32, size_of::<MIB_TCP6ROW_OWNER_PID>()),
    ] {
        let mut size = 0u32;
        let mut buf: Vec<u64> = Vec::new();
        // SAFETY: the first call reports the size; the second fills a buffer of at least that
        // size. Rows are read unaligned and only within the reported entry count and size.
        unsafe {
            let _ = GetExtendedTcpTable(
                None,
                &mut size,
                false,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            for _ in 0..3 {
                buf.resize((size as usize).div_ceil(8) + 1, 0);
                let mut have = (buf.len() * 8) as u32;
                let r = GetExtendedTcpTable(
                    Some(buf.as_mut_ptr().cast()),
                    &mut have,
                    false,
                    family,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                );
                if r == 0 {
                    break;
                }
                size = have; // grew between calls; retry with the new size
                buf.clear();
            }
            if buf.is_empty() {
                continue;
            }
            let base = buf.as_ptr().cast::<u8>();
            let count = base.cast::<u32>().read_unaligned() as usize;
            let rows_start = 4usize;
            if rows_start + count * row_size > buf.len() * 8 {
                continue;
            }
            for i in 0..count {
                let row = base.add(rows_start + i * row_size);
                let (port, pid) = if family == AF_INET.0 as u32 {
                    let r = row.cast::<MIB_TCPROW_OWNER_PID>().read_unaligned();
                    (r.dwLocalPort, r.dwOwningPid)
                } else {
                    let r = row.cast::<MIB_TCP6ROW_OWNER_PID>().read_unaligned();
                    (r.dwLocalPort, r.dwOwningPid)
                };
                let port = u16::from_be((port & 0xffff) as u16);
                if port < EPHEMERAL_PORTS {
                    out.entry(pid).or_default().insert(port);
                }
            }
        }
    }
    out.into_iter()
        .map(|(pid, ports)| {
            let mut v: Vec<u16> = ports.into_iter().collect();
            v.sort_unstable();
            (pid, v)
        })
        .collect()
}

#[cfg(not(windows))]
pub fn listening_ports() -> HashMap<u32, Vec<u16>> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(
        name: &str,
        cmd: &str,
        listening: bool,
    ) -> (Option<DevKind>, Option<String>, Option<&'static str>) {
        match classify(name, cmd, listening) {
            None => (None, None, None),
            Some(Classified::App(a)) => (None, None, Some(a)),
            Some(Classified::Process(k, t)) => (Some(k), t, None),
        }
    }

    #[test]
    fn processes_are_classified_by_name_command_and_ports() {
        assert_eq!(
            kind("node.exe", r"node C:\p\node_modules\vite\bin\vite.js", true),
            (Some(DevKind::DevServer), Some("Vite".into()), None)
        );
        assert_eq!(
            kind("node.exe", "node build.js", false),
            (Some(DevKind::Runtime), None, None)
        );
        assert_eq!(
            kind(
                "java.exe",
                "java -cp x org.gradle.launcher.daemon.bootstrap.GradleDaemon 8.5",
                false
            )
            .0,
            Some(DevKind::BuildDaemon)
        );
        assert_eq!(
            kind("python.exe", "python manage.py runserver", true)
                .1
                .as_deref(),
            Some("Django")
        );
        assert_eq!(kind("postgres.exe", "", true).0, Some(DevKind::Database));
        assert_eq!(kind("Code.exe", "", false).2, Some("Visual Studio Code"));
        assert_eq!(kind("vmmemWSL", "", false).2, Some("WSL virtual machine"));
        assert_eq!(kind("notepad.exe", "", true), (None, None, None));
    }

    #[test]
    fn wsl_memory_limit_is_read_from_the_wsl2_section_only() {
        let cfg = "[wsl2]\n# comment\nprocessors=2\nMemory = 4GB ; inline comment\n[experimental]\nmemory=99GB\n";
        assert_eq!(wsl_memory_limit(cfg).as_deref(), Some("4GB"));
        assert_eq!(wsl_memory_limit("[experimental]\nmemory=8GB\n"), None);
        assert_eq!(wsl_memory_limit(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_listening_socket_of_this_process_is_found() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let ports = listening_ports();
        let mine = ports.get(&std::process::id()).cloned().unwrap_or_default();
        // The OS may pick an ephemeral port, which is filtered out on purpose.
        if port < EPHEMERAL_PORTS {
            assert!(mine.contains(&port), "{port} not in {mine:?}");
        }
        assert!(!ports.is_empty(), "no listening ports found at all");
    }

    /// Prints this machine's developer environment.
    #[test]
    #[ignore = "diagnostic report"]
    fn dev_report() {
        let started = std::time::Instant::now();
        let r = collect();
        println!(
            "collected in {:?}; problems {:?}",
            started.elapsed(),
            r.problems
        );
        println!("WSL: {:?}", r.wsl);
        println!(
            "Docker: {:?} {:?} {:?}",
            r.docker.state, r.docker.version, r.docker.detail
        );
        for a in &r.apps {
            println!(
                "app {} x{} {:.0} MB",
                a.name,
                a.processes,
                a.mem_bytes as f64 / 1048576.0
            );
        }
        for p in &r.processes {
            println!(
                "{:?} {} ({}) tool={:?} ports={:?} {:.0} MB up {} min orphaned={}",
                p.kind,
                p.name,
                p.pid,
                p.tool,
                p.ports,
                p.mem_bytes as f64 / 1048576.0,
                p.uptime_secs / 60,
                p.orphaned
            );
        }
        for f in findings(&r, &crate::engine::Thresholds::default()) {
            println!("FINDING {}: {:?}", f.id, f.evidence);
        }
    }
}
