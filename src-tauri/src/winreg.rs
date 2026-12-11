//! Read-only registry helpers shared by the collectors.
#![cfg(windows)]

use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

pub use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Opens a key for reading; `Ok(None)` if it does not exist.
fn open(root: HKEY, path: &str) -> Result<Option<HKEY>, WIN32_ERROR> {
    let p = wide(path);
    let mut key = HKEY::default();
    // SAFETY: `p` outlives the call; the caller closes the key.
    let r = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(p.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    match r {
        ERROR_SUCCESS => Ok(Some(key)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(e),
    }
}

/// Values of a registry key: (name, type, data). Empty if the key does not exist.
pub fn values(root: HKEY, path: &str) -> Result<Vec<(String, u32, Vec<u8>)>, WIN32_ERROR> {
    let mut out = Vec::new();
    let Some(key) = open(root, path)? else {
        return Ok(out);
    };
    // SAFETY: the key is closed below; buffer lengths are passed with the buffers and reset
    // before each call.
    unsafe {
        let mut data = vec![0u8; 4096];
        let mut index = 0;
        loop {
            let mut name = [0u16; 16384];
            let mut name_len = name.len() as u32;
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            let r = RegEnumValueW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if r == ERROR_MORE_DATA {
                data.resize(data_len as usize, 0);
                continue;
            }
            if r != ERROR_SUCCESS {
                break;
            }
            out.push((
                String::from_utf16_lossy(&name[..name_len as usize]),
                kind,
                data[..data_len as usize].to_vec(),
            ));
            index += 1;
        }
        let _ = RegCloseKey(key);
    }
    Ok(out)
}

/// Names of a key's subkeys. Empty if the key does not exist.
pub fn subkeys(root: HKEY, path: &str) -> Result<Vec<String>, WIN32_ERROR> {
    let mut out = Vec::new();
    let Some(key) = open(root, path)? else {
        return Ok(out);
    };
    // SAFETY: the key is closed below; the name buffer length is reset before each call.
    unsafe {
        let mut index = 0;
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let r = RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
            index += 1;
        }
        let _ = RegCloseKey(key);
    }
    Ok(out)
}

/// A REG_SZ / REG_EXPAND_SZ value as text.
pub fn text(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_string()
}

/// A REG_DWORD value.
pub fn dword(data: &[u8]) -> Option<u32> {
    data.get(..4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_and_subkeys_of_a_known_key() {
        let keys = subkeys(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT").unwrap();
        assert!(keys.iter().any(|k| k == "CurrentVersion"));
        let v = values(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        )
        .unwrap();
        let product = v.iter().find(|(n, _, _)| n == "ProductName").unwrap();
        assert!(text(&product.2).starts_with("Windows"));
        assert!(
            values(HKEY_CURRENT_USER, r"Software\sv-no-such-key")
                .unwrap()
                .is_empty()
        );
        assert_eq!(dword(&[1, 0, 0, 0]), Some(1));
        assert_eq!(dword(&[1]), None);
    }
}
