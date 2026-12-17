//! Read-only Docker Engine queries over Docker Desktop's local named pipe. Only GET requests are
//! sent; nothing is started, stopped or removed, and no `docker` command is run.
use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

pub const PIPE: &str = r"\\.\pipe\docker_engine";
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE: usize = 32 << 20;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub name: String,
    pub image: String,
    /// e.g. "running", "exited"
    pub state: String,
    /// e.g. "Up 2 hours", "Exited (0) 3 days ago"
    pub status: String,
    /// Bytes written by the container itself (its writable layer).
    pub writable_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct DockerSpace {
    pub images: u64,
    pub images_bytes: u64,
    /// Images no container uses: removable with `docker image prune -a`.
    pub unused_images_bytes: u64,
    pub build_cache_bytes: u64,
    /// Build cache not in use: removable with `docker builder prune`.
    pub build_cache_reclaimable: u64,
    pub volumes: u64,
    /// Volumes hold data and are never counted as reclaimable.
    pub volumes_bytes: u64,
    /// Writable layers of stopped containers: removable with `docker container prune`.
    pub stopped_containers_bytes: u64,
}

impl DockerSpace {
    pub fn reclaimable(&self) -> u64 {
        self.unused_images_bytes + self.build_cache_reclaimable + self.stopped_containers_bytes
    }
}

fn u64_of(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(Value::as_i64)
        .map_or(0, |n| n.max(0) as u64)
}

/// Parses `GET /system/df`.
pub fn parse_df(df: &Value) -> (DockerSpace, Vec<Container>) {
    let list = |k: &str| {
        df.get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut s = DockerSpace::default();
    for img in list("Images") {
        s.images += 1;
        // Shared layers are counted once, under the image that lists them first.
        let size = u64_of(&img, "Size").saturating_sub(u64_of(&img, "SharedSize"));
        s.images_bytes += size;
        if img.get("Containers").and_then(Value::as_i64) == Some(0) {
            s.unused_images_bytes += size;
        }
    }
    for b in list("BuildCache") {
        let size = u64_of(&b, "Size");
        s.build_cache_bytes += size;
        let busy = b.get("InUse").and_then(Value::as_bool).unwrap_or(false)
            || b.get("Shared").and_then(Value::as_bool).unwrap_or(false);
        if !busy {
            s.build_cache_reclaimable += size;
        }
    }
    for v in list("Volumes") {
        s.volumes += 1;
        s.volumes_bytes += v.get("UsageData").map_or(0, |u| u64_of(u, "Size"));
    }
    let containers: Vec<Container> = list("Containers")
        .iter()
        .map(|c| Container {
            name: c
                .get("Names")
                .and_then(Value::as_array)
                .and_then(|n| n.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_start_matches('/')
                .to_string(),
            image: c
                .get("Image")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            state: c
                .get("State")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            status: c
                .get("Status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            writable_bytes: u64_of(c, "SizeRw"),
        })
        .collect();
    s.stopped_containers_bytes = containers
        .iter()
        .filter(|c| c.state != "running")
        .map(|c| c.writable_bytes)
        .sum();
    (s, containers)
}

/// Decodes an HTTP/1.1 response: status code and body, de-chunked when needed.
pub fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("incomplete response")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let body = &raw[split + 4..];
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or("no status line")?;
    let chunked = lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    if !chunked {
        return Ok((status, body.to_vec()));
    }
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let eol = rest
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("bad chunk header")?;
        let size_text = String::from_utf8_lossy(&rest[..eol]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "bad chunk size")?;
        rest = &rest[eol + 2..];
        if size == 0 {
            break;
        }
        if rest.len() < size + 2 {
            return Err("truncated chunk".into());
        }
        out.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
    Ok((status, out))
}

/// Why Docker could not be queried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerError {
    /// The engine pipe does not exist: Docker is not running.
    NotRunning,
    Failed(String),
}

fn get_blocking(pipe: &str, path: &str) -> Result<Value, DockerError> {
    let mut p = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => DockerError::NotRunning,
            _ => DockerError::Failed(e.to_string()),
        })?;
    write!(
        p,
        "GET {path} HTTP/1.1\r\nHost: docker\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| DockerError::Failed(e.to_string()))?;
    let mut raw = Vec::new();
    // The server closes the pipe after the response; a broken pipe marks the end too.
    match Read::by_ref(&mut p)
        .take(MAX_RESPONSE as u64)
        .read_to_end(&mut raw)
    {
        Ok(_) => {}
        Err(e) if e.raw_os_error() == Some(109) && !raw.is_empty() => {}
        Err(e) => return Err(DockerError::Failed(e.to_string())),
    }
    let (status, body) = parse_response(&raw).map_err(DockerError::Failed)?;
    if status != 200 {
        return Err(DockerError::Failed(format!("HTTP {status}")));
    }
    serde_json::from_slice(&body).map_err(|e| DockerError::Failed(e.to_string()))
}

/// GETs `path` from the engine. A hung engine cannot block the caller longer than the timeout.
pub fn get(pipe: &str, path: &str) -> Result<Value, DockerError> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (pipe, path) = (pipe.to_string(), path.to_string());
    std::thread::Builder::new()
        .name("docker-query".into())
        .spawn(move || {
            let _ = tx.send(get_blocking(&pipe, &path));
        })
        .map_err(|e| DockerError::Failed(e.to_string()))?;
    rx.recv_timeout(TIMEOUT).unwrap_or_else(|_| {
        Err(DockerError::Failed(
            "Docker did not answer within 5 s".into(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_chunked_responses_are_decoded() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"a\":1}";
        assert_eq!(parse_response(plain).unwrap(), (200, b"{\"a\":1}".to_vec()));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        assert_eq!(
            parse_response(chunked).unwrap(),
            (200, b"{\"a\":1}".to_vec())
        );
        assert!(
            parse_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nff\r\nshort")
                .is_err()
        );
        assert_eq!(
            parse_response(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap().0,
            404
        );
    }

    #[test]
    fn disk_usage_separates_reclaimable_space_from_data() {
        let df: Value = serde_json::json!({
            "Images": [
                {"Size": 1000, "SharedSize": 200, "Containers": 1},
                {"Size": 500, "SharedSize": 0, "Containers": 0}
            ],
            "Containers": [
                {"Names": ["/web"], "Image": "nginx", "State": "running", "Status": "Up 2 hours", "SizeRw": 10},
                {"Names": ["/old"], "Image": "redis", "State": "exited", "Status": "Exited (0) 3 days ago", "SizeRw": 70}
            ],
            "Volumes": [{"UsageData": {"Size": 9000}}],
            "BuildCache": [{"Size": 300, "InUse": false, "Shared": false}, {"Size": 40, "InUse": true}]
        });
        let (s, c) = parse_df(&df);
        assert_eq!(
            (s.images, s.images_bytes, s.unused_images_bytes),
            (2, 1300, 500)
        );
        assert_eq!((s.build_cache_bytes, s.build_cache_reclaimable), (340, 300));
        assert_eq!((s.volumes, s.volumes_bytes), (1, 9000));
        assert_eq!(s.stopped_containers_bytes, 70);
        assert_eq!(s.reclaimable(), 500 + 300 + 70);
        assert_eq!(c[0].name, "web");
    }

    #[test]
    fn a_missing_pipe_means_not_running() {
        assert_eq!(
            get(r"\\.\pipe\sv-no-such-pipe", "/_ping"),
            Err(DockerError::NotRunning)
        );
    }

    /// A fake engine on a private pipe answers one request with a chunked response.
    #[cfg(windows)]
    #[test]
    fn queries_a_named_pipe_server() {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::Storage::FileSystem::{
            FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        };
        use windows::Win32::System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT,
        };
        use windows::core::HSTRING;
        let name = format!(r"\\.\pipe\sv-test-docker-{}", std::process::id());
        // SAFETY: the handle is used only by the server thread and closed there.
        let server = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(name.as_str()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                1,
                65536,
                65536,
                0,
                None,
            )
        };
        assert!(!server.is_invalid());
        let handle = server.0 as isize;
        let server_thread = std::thread::spawn(move || unsafe {
            let h = windows::Win32::Foundation::HANDLE(handle as *mut _);
            let _ = ConnectNamedPipe(h, None);
            // A single read can return part of the request; read until the headers end.
            let mut request = Vec::new();
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let mut buf = [0u8; 4096];
                let mut read = 0u32;
                if ReadFile(h, Some(&mut buf), Some(&mut read), None).is_err() || read == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..read as usize]);
            }
            let request = String::from_utf8_lossy(&request).to_string();
            let reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\n{\"ok\":\r\n5\r\ntrue}\r\n0\r\n\r\n";
            let mut written = 0u32;
            let _ = WriteFile(h, Some(reply), Some(&mut written), None);
            let _ = FlushFileBuffers(h);
            let _ = CloseHandle(h);
            request
        });
        let value = get(&name, "/system/df").unwrap();
        assert_eq!(value, serde_json::json!({"ok": true}));
        assert!(
            server_thread
                .join()
                .unwrap()
                .starts_with("GET /system/df HTTP/1.1\r\n")
        );
    }
}
