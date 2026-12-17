//! Authenticode verification (embedded and catalog signatures), cached and run off the UI path.
//! Verification is offline: no revocation checks and no network retrieval.
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum SignatureStatus {
    /// Valid signature that chains to a trusted root (revocation not checked).
    Trusted,
    /// Signed, but the certificate chain could not be trusted offline.
    Untrusted,
    /// The file contents do not match its signature.
    Invalid,
    Unsigned,
    /// Verification has not finished yet.
    Pending,
    /// The file could not be inspected.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct SignatureInfo {
    pub status: SignatureStatus,
    pub publisher: Option<String>,
}

impl SignatureInfo {
    pub fn of(status: SignatureStatus) -> Self {
        Self {
            status,
            publisher: None,
        }
    }
}

type Stamp = (u64, Option<SystemTime>);
type Entries = Arc<Mutex<HashMap<PathBuf, (Stamp, SignatureInfo)>>>;

/// One background worker verifies files; lookups never block on verification.
pub struct SignatureCache {
    entries: Entries,
    queue: Sender<(PathBuf, Stamp)>,
}

impl SignatureCache {
    pub fn new() -> Self {
        let entries: Entries = Arc::default();
        let (queue, jobs) = channel::<(PathBuf, Stamp)>();
        let results = entries.clone();
        // The thread ends when the cache (and with it the sender) is dropped.
        let spawned = std::thread::Builder::new()
            .name("signatures".into())
            .spawn(move || {
                for (path, stamp) in jobs {
                    let info = verify(&path);
                    if let Ok(mut m) = results.lock() {
                        m.insert(path, (stamp, info));
                    }
                }
            });
        if let Err(e) = spawned {
            log::warn!("signature worker not started: {e}");
        }
        Self { entries, queue }
    }

    /// Like `get`, but verifies on the calling thread instead of answering `Pending`.
    pub fn get_now(&self, path: &Path) -> SignatureInfo {
        let Ok(meta) = std::fs::metadata(path) else {
            return SignatureInfo::of(SignatureStatus::Unavailable);
        };
        let stamp = (meta.len(), meta.modified().ok());
        if let Ok(m) = self.entries.lock()
            && let Some((cached, info)) = m.get(path)
            && *cached == stamp
            && info.status != SignatureStatus::Pending
        {
            return info.clone();
        }
        let info = verify(path);
        if let Ok(mut m) = self.entries.lock() {
            m.insert(path.to_path_buf(), (stamp, info.clone()));
        }
        info
    }

    pub fn get(&self, path: &Path) -> SignatureInfo {
        let Ok(meta) = std::fs::metadata(path) else {
            return SignatureInfo::of(SignatureStatus::Unavailable);
        };
        let stamp = (meta.len(), meta.modified().ok());
        let Ok(mut m) = self.entries.lock() else {
            return SignatureInfo::of(SignatureStatus::Unavailable);
        };
        if let Some((cached, info)) = m.get(path)
            && *cached == stamp
        {
            return info.clone();
        }
        let pending = SignatureInfo::of(SignatureStatus::Pending);
        m.insert(path.to_path_buf(), (stamp, pending.clone()));
        if self.queue.send((path.to_path_buf(), stamp)).is_err() {
            return SignatureInfo::of(SignatureStatus::Unavailable);
        }
        pending
    }
}

impl Default for SignatureCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
pub fn verify(_path: &Path) -> SignatureInfo {
    SignatureInfo::of(SignatureStatus::Unavailable)
}

#[cfg(windows)]
pub use win::verify;

#[cfg(windows)]
mod win {
    use super::{SignatureInfo, SignatureStatus};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Security::Cryptography::Catalog::*;
    use windows::Win32::Security::Cryptography::{
        CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
    };
    use windows::Win32::Security::WinTrust::*;
    use windows::core::{PCWSTR, w};

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub fn verify(path: &Path) -> SignatureInfo {
        let Ok(file) = std::fs::File::open(path) else {
            return SignatureInfo::of(SignatureStatus::Unavailable);
        };
        let wpath = wide(path);
        let mut info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(wpath.as_ptr()),
            ..Default::default()
        };
        let embedded = trust(WTD_CHOICE_FILE, WINTRUST_DATA_0 { pFile: &mut info });
        if embedded.status != SignatureStatus::Unsigned {
            return embedded;
        }
        // Most Windows components carry no embedded signature; they are listed in a catalog.
        let handle = HANDLE(file.as_raw_handle());
        [w!("SHA256"), w!("SHA1")]
            .into_iter()
            .find_map(|alg| verify_by_catalog(&wpath, handle, alg))
            .unwrap_or(embedded)
    }

    /// `None` when no catalog lists this file.
    fn verify_by_catalog(wpath: &[u16], file: HANDLE, algorithm: PCWSTR) -> Option<SignatureInfo> {
        // SAFETY: handles come from the matching acquire calls and are released below;
        // every pointer refers to a buffer that outlives the call using it.
        unsafe {
            let mut admin = 0isize;
            CryptCATAdminAcquireContext2(&mut admin, None, algorithm, None, None).ok()?;
            let result = (|| {
                let mut len = 0u32;
                // The sizing call reports an error by design; only the length matters.
                let _ = CryptCATAdminCalcHashFromFileHandle2(admin, file, &mut len, None, None);
                if len == 0 {
                    return None;
                }
                let mut hash = vec![0u8; len as usize];
                CryptCATAdminCalcHashFromFileHandle2(
                    admin,
                    file,
                    &mut len,
                    Some(hash.as_mut_ptr()),
                    None,
                )
                .ok()?;
                let catalog = CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None);
                if catalog == 0 {
                    return None;
                }
                let mut cat = CATALOG_INFO {
                    cbStruct: size_of::<CATALOG_INFO>() as u32,
                    ..Default::default()
                };
                let found = CryptCATCatalogInfoFromContext(catalog, &mut cat, 0).is_ok();
                let tag: Vec<u16> = hash
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect::<String>()
                    .encode_utf16()
                    .chain(Some(0))
                    .collect();
                let verdict = found.then(|| {
                    let mut info = WINTRUST_CATALOG_INFO {
                        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                        pcwszCatalogFilePath: PCWSTR(cat.wszCatalogFile.as_ptr()),
                        pcwszMemberTag: PCWSTR(tag.as_ptr()),
                        pcwszMemberFilePath: PCWSTR(wpath.as_ptr()),
                        hMemberFile: file,
                        pbCalculatedFileHash: hash.as_mut_ptr(),
                        cbCalculatedFileHash: len,
                        hCatAdmin: admin,
                        ..Default::default()
                    };
                    trust(
                        WTD_CHOICE_CATALOG,
                        WINTRUST_DATA_0 {
                            pCatalog: &mut info,
                        },
                    )
                });
                let _ = CryptCATAdminReleaseCatalogContext(admin, catalog, 0);
                verdict
            })();
            let _ = CryptCATAdminReleaseContext(admin, 0);
            result
        }
    }

    fn trust(choice: WINTRUST_DATA_UNION_CHOICE, subject: WINTRUST_DATA_0) -> SignatureInfo {
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: choice,
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
            Anonymous: subject,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // SAFETY: `data` and the subject it points to live across both calls, and the
        // state allocated by VERIFY is released by CLOSE.
        unsafe {
            let hr = WinVerifyTrust(HWND::default(), &mut action, (&raw mut data).cast()) as u32;
            let status = match hr {
                0 => SignatureStatus::Trusted,
                // No signature, or a file format that cannot carry one.
                0x800B_0100 | 0x800B_0001 | 0x800B_0003 => SignatureStatus::Unsigned,
                // TRUST_E_BAD_DIGEST
                0x8009_6010 => SignatureStatus::Invalid,
                _ => SignatureStatus::Untrusted,
            };
            let publisher = (status != SignatureStatus::Unsigned)
                .then(|| signer_name(data.hWVTStateData))
                .flatten();
            data.dwStateAction = WTD_STATEACTION_CLOSE;
            WinVerifyTrust(HWND::default(), &mut action, (&raw mut data).cast());
            SignatureInfo { status, publisher }
        }
    }

    /// SAFETY: `state` must be the live state handle of a WinVerifyTrust VERIFY call.
    unsafe fn signer_name(state: HANDLE) -> Option<String> {
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
            if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
                return None;
            }
            let cert = (*(*signer).pasCertChain).pCert;
            if cert.is_null() {
                return None;
            }
            let mut buf = [0u16; 256];
            let n =
                CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
            (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn system32(file: &str) -> PathBuf {
        let root = std::env::var("SystemRoot").unwrap();
        Path::new(&root).join("System32").join(file)
    }

    #[test]
    fn windows_component_is_trusted_with_a_microsoft_publisher() {
        let info = verify(&system32("notepad.exe"));
        assert_eq!(info.status, SignatureStatus::Trusted, "{info:?}");
        assert!(info.publisher.unwrap().starts_with("Microsoft"));
    }

    #[test]
    fn locally_built_binary_is_unsigned() {
        let me = std::env::current_exe().unwrap();
        assert_eq!(verify(&me).status, SignatureStatus::Unsigned);
    }

    #[test]
    fn missing_file_is_unavailable_not_unsigned() {
        let info = verify(Path::new("Z:\\does\\not\\exist.exe"));
        assert_eq!(info.status, SignatureStatus::Unavailable);
    }

    #[test]
    fn cache_answers_pending_then_the_result() {
        let cache = SignatureCache::new();
        let path = system32("notepad.exe");
        assert_eq!(cache.get(&path).status, SignatureStatus::Pending);
        for _ in 0..200 {
            if cache.get(&path).status != SignatureStatus::Pending {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(cache.get(&path).status, SignatureStatus::Trusted);
    }
}
