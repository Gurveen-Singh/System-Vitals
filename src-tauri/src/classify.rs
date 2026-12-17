//! Deterministic process classification. Every result carries the reasons behind it.
//! An unfamiliar name or a missing signature is never treated as evidence of malice.
use crate::signature::{SignatureInfo, SignatureStatus};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ProcessClass {
    EssentialWindows,
    UserApplication,
    BackgroundApplication,
    ThirdPartyService,
    DevelopmentTool,
    Unknown,
    PotentiallySuspicious,
}

pub struct Subject<'a> {
    pub pid: u32,
    pub name: &'a str,
    pub exe_path: Option<&'a str>,
    pub signature: &'a SignatureInfo,
    /// This process, or another running from the same file, has a visible window.
    pub program_has_window: bool,
    pub hosts_services: bool,
    /// e.g. `C:\Windows`
    pub system_root: &'a str,
}

/// Kernel-owned processes with no executable file.
const KERNEL: &[&str] = &["system", "registry", "memory compression", "secure system"];
/// Core Windows programs: protected (path often unreadable) and common impersonation targets.
const CORE: &[&str] = &[
    "csrss.exe",
    "dwm.exe",
    "explorer.exe",
    "lsass.exe",
    "services.exe",
    "smss.exe",
    "svchost.exe",
    "wininit.exe",
    "winlogon.exe",
];
const DEV_TOOLS: &[&str] = &[
    "adb.exe",
    "cargo.exe",
    "code.exe",
    "devenv.exe",
    "docker desktop.exe",
    "docker.exe",
    "dockerd.exe",
    "git.exe",
    "gradle.exe",
    "idea64.exe",
    "java.exe",
    "javaw.exe",
    "mongod.exe",
    "mysqld.exe",
    "node.exe",
    "postgres.exe",
    "pycharm64.exe",
    "python.exe",
    "redis-server.exe",
    "rustc.exe",
    "wsl.exe",
];

pub fn classify(s: &Subject) -> (ProcessClass, Vec<String>) {
    use ProcessClass::*;
    let name = s.name.to_lowercase();
    let publisher = s.signature.publisher.as_deref().unwrap_or("");
    let trusted = s.signature.status == SignatureStatus::Trusted;
    let in_windows_dir = s.exe_path.is_some_and(|p| {
        let root = format!("{}\\", s.system_root.trim_end_matches('\\').to_lowercase());
        p.to_lowercase().starts_with(&root)
    });
    let done = |class, reason: String| (class, vec![reason]);

    if s.signature.status == SignatureStatus::Invalid {
        return done(
            PotentiallySuspicious,
            "File contents do not match its digital signature. It may be damaged or modified; verify with your security software.".into(),
        );
    }
    if CORE.contains(&name.as_str())
        && s.exe_path.is_some()
        && !in_windows_dir
        && matches!(
            s.signature.status,
            SignatureStatus::Unsigned | SignatureStatus::Untrusted
        )
    {
        return done(
            PotentiallySuspicious,
            "Uses the name of a core Windows program but runs from outside the Windows folder without a trusted signature.".into(),
        );
    }
    if s.pid <= 4 || (s.exe_path.is_none() && KERNEL.contains(&name.as_str())) {
        return done(EssentialWindows, "Windows kernel process.".into());
    }
    if s.exe_path.is_none() {
        return if CORE.contains(&name.as_str()) {
            done(
                EssentialWindows,
                "Identified by name only: this protected process cannot be inspected without elevation.".into(),
            )
        } else {
            done(
                Unknown,
                "Executable cannot be inspected without elevation.".into(),
            )
        };
    }
    if s.signature.status == SignatureStatus::Pending {
        return done(Unknown, "Signature check in progress.".into());
    }

    // Store packages are signed as a whole, so their files often carry no signature.
    // Only the system can write to this folder.
    let packaged = s.signature.status == SignatureStatus::Unsigned
        && s.exe_path
            .is_some_and(|p| p.to_lowercase().contains(r"\program files\windowsapps\"));
    if packaged && !s.hosts_services && !DEV_TOOLS.contains(&name.as_str()) {
        let class = if s.program_has_window {
            UserApplication
        } else {
            BackgroundApplication
        };
        return done(
            class,
            "Installed Windows app package; the package signature is not checked here.".into(),
        );
    }

    let windows_signed = trusted && publisher.starts_with("Microsoft Windows");
    if windows_signed
        && ((in_windows_dir && (!s.program_has_window || CORE.contains(&name.as_str())))
            || s.hosts_services)
    {
        return done(
            EssentialWindows,
            format!("Windows component signed by {publisher}."),
        );
    }
    if s.hosts_services {
        return if trusted && publisher.starts_with("Microsoft") {
            done(
                BackgroundApplication,
                "Microsoft service that is not a core Windows component.".into(),
            )
        } else {
            done(
                ThirdPartyService,
                "Hosts a Windows service and is not signed by Microsoft.".into(),
            )
        };
    }
    if DEV_TOOLS.contains(&name.as_str()) {
        return done(
            DevelopmentTool,
            "File name matches a known development tool.".into(),
        );
    }
    if s.program_has_window {
        return done(UserApplication, "This program has an open window.".into());
    }
    if trusted {
        return done(
            BackgroundApplication,
            "Signed program running without a window.".into(),
        );
    }
    done(
        Unknown,
        "No trusted signature, window or service to identify it. This alone does not indicate a problem.".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProcessClass::*;

    fn sig(status: SignatureStatus, publisher: Option<&str>) -> SignatureInfo {
        SignatureInfo {
            status,
            publisher: publisher.map(Into::into),
        }
    }

    fn run(
        name: &str,
        path: Option<&str>,
        signature: SignatureInfo,
        window: bool,
        service: bool,
    ) -> ProcessClass {
        classify(&Subject {
            pid: 100,
            name,
            exe_path: path,
            signature: &signature,
            program_has_window: window,
            hosts_services: service,
            system_root: "C:\\Windows",
        })
        .0
    }

    fn unsigned() -> SignatureInfo {
        sig(SignatureStatus::Unsigned, None)
    }

    #[test]
    fn unfamiliar_unsigned_program_is_unknown_not_suspicious() {
        let c = run(
            "zzqx.exe",
            Some("C:\\Tools\\zzqx.exe"),
            unsigned(),
            false,
            false,
        );
        assert_eq!(c, Unknown);
    }

    #[test]
    fn tampered_file_is_suspicious() {
        let s = sig(SignatureStatus::Invalid, Some("Contoso"));
        let c = run("app.exe", Some("C:\\Apps\\app.exe"), s, true, false);
        assert_eq!(c, PotentiallySuspicious);
    }

    #[test]
    fn core_name_outside_windows_without_signature_is_suspicious() {
        let c = run(
            "svchost.exe",
            Some("C:\\Users\\a\\svchost.exe"),
            unsigned(),
            false,
            false,
        );
        assert_eq!(c, PotentiallySuspicious);
        // A look-alike folder must not count as the Windows folder.
        let c = run(
            "lsass.exe",
            Some("C:\\WindowsFake\\lsass.exe"),
            unsigned(),
            false,
            false,
        );
        assert_eq!(c, PotentiallySuspicious);
    }

    #[test]
    fn windows_components_and_kernel_processes_are_essential() {
        let s = || {
            sig(
                SignatureStatus::Trusted,
                Some("Microsoft Windows Publisher"),
            )
        };
        let path = Some("C:\\Windows\\System32\\svchost.exe");
        assert_eq!(run("svchost.exe", path, s(), false, true), EssentialWindows);
        assert_eq!(
            run("Registry", None, unsigned(), false, false),
            EssentialWindows
        );
        assert_eq!(
            run("csrss.exe", None, unsigned(), false, false),
            EssentialWindows
        );
        // A Windows-signed app the user opened is not "essential".
        let notepad = Some("C:\\Windows\\System32\\notepad.exe");
        assert_eq!(
            run("notepad.exe", notepad, s(), true, false),
            UserApplication
        );
    }

    #[test]
    fn services_apps_and_tools() {
        let vendor = || sig(SignatureStatus::Trusted, Some("Contoso Ltd"));
        let path = Some("C:\\Program Files\\Contoso\\a.exe");
        assert_eq!(run("a.exe", path, vendor(), false, true), ThirdPartyService);
        assert_eq!(run("a.exe", path, vendor(), true, false), UserApplication);
        assert_eq!(
            run("a.exe", path, vendor(), false, false),
            BackgroundApplication
        );
        assert_eq!(
            run("node.exe", path, vendor(), false, false),
            DevelopmentTool
        );
    }

    #[test]
    fn store_packaged_apps_are_not_unknown() {
        let path = Some(r"C:\Program Files\WindowsApps\Vendor.App_1.0\app.exe");
        let c = run("app.exe", path, unsigned(), false, false);
        assert_eq!(c, BackgroundApplication);
    }

    #[test]
    fn nothing_is_concluded_while_the_signature_is_pending() {
        let s = sig(SignatureStatus::Pending, None);
        let c = run("svchost.exe", Some("C:\\x\\svchost.exe"), s, false, true);
        assert_eq!(c, Unknown);
    }
}
