//! Reads Windows event log entries: ID, time and event data fields, newest first.
//! Field values come from other programs and are untrusted text: display them, never act on them.
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: u32,
    pub time_ms: i64,
    /// `<Data>` fields in order as (name, value); the name is empty for unnamed fields.
    pub data: Vec<(String, String)>,
}

impl Event {
    /// The named field, or else the unnamed field at `index`.
    pub fn field(&self, name: &str, index: usize) -> Option<&str> {
        self.data
            .iter()
            .find(|(n, _)| n == name)
            .or_else(|| self.data.get(index).filter(|(n, _)| n.is_empty()))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }
}

const MAX_FIELDS: usize = 32;
const MAX_VALUE_CHARS: usize = 300;

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn attribute(tag: &str, name: &str) -> String {
    for quote in ['\'', '"'] {
        let key = format!("{name}={quote}");
        if let Some(i) = tag.find(&key) {
            let rest = &tag[i + key.len()..];
            if let Some(end) = rest.find(quote) {
                return unescape(&rest[..end]);
            }
        }
    }
    String::new()
}

fn data_fields(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while out.len() < MAX_FIELDS
        && let Some(i) = rest.find("<Data")
    {
        let after = &rest[i + 5..];
        let Some(close) = after.find('>') else { break };
        let tag = &after[..close];
        // Skip other elements that start with "Data", such as <DataItem>.
        if !(tag.is_empty() || tag.starts_with(' ') || tag.starts_with('/')) {
            rest = &after[close + 1..];
            continue;
        }
        let name = attribute(tag, "Name");
        if tag.ends_with('/') {
            out.push((name, String::new()));
            rest = &after[close + 1..];
            continue;
        }
        let body = &after[close + 1..];
        let Some(end) = body.find("</Data>") else {
            break;
        };
        let value: String = unescape(body[..end].trim())
            .chars()
            .take(MAX_VALUE_CHARS)
            .collect();
        out.push((name, value));
        rest = &body[end + 7..];
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    AccessDenied,
    NotFound,
    Other(String),
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueryError::AccessDenied => f.write_str("access denied without administrator rights"),
            QueryError::NotFound => f.write_str("log not present on this system"),
            QueryError::Other(m) => write!(f, "could not be read ({m})"),
        }
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction]Z` to milliseconds since the Unix epoch.
pub fn parse_utc_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |a: usize, z: usize| -> Option<i64> { s.get(a..z)?.parse().ok() };
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || !s.ends_with('Z') {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut ms = 0;
    if b[19] == b'.' {
        let digits: String = s[20..]
            .chars()
            .take_while(char::is_ascii_digit)
            .take(3)
            .collect();
        ms = format!("{digits:0<3}").parse().ok()?;
    }
    // Days from 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + ms)
}

/// Extracts the event ID and creation time from an event's XML.
pub fn parse_event(xml: &str) -> Option<Event> {
    let after_tag = &xml[xml.find("<EventID")?..];
    let body = &after_tag[after_tag.find('>')? + 1..];
    let id = body[..body.find('<')?].trim().parse().ok()?;
    let t = &xml[xml.find("SystemTime=")? + "SystemTime=".len()..];
    let quote = t.chars().next()?;
    let t = &t[1..];
    let time_ms = parse_utc_ms(&t[..t.find(quote)?])?;
    Some(Event {
        id,
        time_ms,
        data: data_fields(xml),
    })
}

#[cfg(not(windows))]
pub fn query(_channel: &str, _xpath: &str, _max: usize) -> Result<Vec<Event>, QueryError> {
    Err(QueryError::NotFound)
}

#[cfg(windows)]
pub use win::query;

#[cfg(windows)]
mod win {
    use super::{Event, QueryError, parse_event};
    use windows::Win32::System::EventLog::*;
    use windows::core::PCWSTR;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn map_error(e: windows::core::Error) -> QueryError {
        match e.code().0 as u32 {
            0x8007_0005 => QueryError::AccessDenied,
            // ERROR_EVT_CHANNEL_NOT_FOUND
            0x8007_3A9F => QueryError::NotFound,
            _ => QueryError::Other(e.message()),
        }
    }

    /// Up to `max` events of `channel` matching `xpath`, newest first.
    pub fn query(channel: &str, xpath: &str, max: usize) -> Result<Vec<Event>, QueryError> {
        let (ch, q) = (wide(channel), wide(xpath));
        let mut out = Vec::new();
        // SAFETY: every handle returned is closed exactly once; buffers outlive the calls
        // that fill them and their sizes are passed with them.
        unsafe {
            let results = EvtQuery(
                None,
                PCWSTR(ch.as_ptr()),
                PCWSTR(q.as_ptr()),
                EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
            )
            .map_err(map_error)?;
            let mut buf = vec![0u16; 4096];
            while out.len() < max {
                let mut handles = [0isize; 32];
                let mut returned = 0u32;
                // Fails with ERROR_NO_MORE_ITEMS at the end.
                if EvtNext(results, &mut handles, 5000, 0, &mut returned).is_err() {
                    break;
                }
                for &h in &handles[..returned as usize] {
                    let event = EVT_HANDLE(h);
                    if out.len() < max
                        && let Some(e) = render(event, &mut buf).as_deref().and_then(parse_event)
                    {
                        out.push(e);
                    }
                    let _ = EvtClose(event);
                }
            }
            let _ = EvtClose(results);
        }
        Ok(out)
    }

    /// SAFETY: `event` must be a live event handle.
    unsafe fn render(event: EVT_HANDLE, buf: &mut Vec<u16>) -> Option<String> {
        let (mut used, mut properties) = (0u32, 0u32);
        for _ in 0..2 {
            let ok = unsafe {
                EvtRender(
                    None,
                    event,
                    EvtRenderEventXml.0,
                    (buf.len() * 2) as u32,
                    Some(buf.as_mut_ptr().cast()),
                    &mut used,
                    &mut properties,
                )
            }
            .is_ok();
            if ok {
                let chars = (used as usize / 2).saturating_sub(1);
                return Some(String::from_utf16_lossy(&buf[..chars]));
            }
            buf.resize(used as usize / 2 + 1, 0);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_event_log_timestamps() {
        assert_eq!(parse_utc_ms("1970-01-01T00:00:00.0000000Z"), Some(0));
        assert_eq!(parse_utc_ms("2000-03-01T00:00:00Z"), Some(951_868_800_000));
        assert_eq!(
            parse_utc_ms("2026-12-07T16:24:50.5000000Z"),
            Some(1_796_660_690_500)
        );
        assert_eq!(parse_utc_ms("2026-13-07T16:24:50Z"), None);
        assert_eq!(parse_utc_ms("garbage"), None);
    }

    #[test]
    fn parses_event_xml() {
        let xml = "<Event><System><Provider Name='EventLog'/><EventID Qualifiers='32768'>6008</EventID>\
                   <TimeCreated SystemTime='2026-12-07T16:24:59.0000000Z'/></System></Event>";
        let e = parse_event(xml).unwrap();
        assert_eq!((e.id, e.time_ms), (6008, 1_796_660_699_000));
        assert!(e.data.is_empty());
        assert_eq!(parse_event("<Event/>"), None);
    }

    #[test]
    fn reads_named_unnamed_and_escaped_fields() {
        let xml = "<Event><System><EventID>1000</EventID><TimeCreated SystemTime='2026-12-07T16:24:59Z'/></System>\
                   <EventData><Data Name='AppName'>a&amp;b.exe</Data><Data Name='Empty'/><Data>x</Data>\
                   <DataItem>skip</DataItem></EventData></Event>";
        let e = parse_event(xml).unwrap();
        assert_eq!(e.field("AppName", 9), Some("a&b.exe"));
        assert_eq!(e.field("Empty", 9), None);
        assert_eq!(e.field("missing", 2), Some("x"));
        assert_eq!(e.data.len(), 3);
        let long = format!(
            "<Event><EventID>1</EventID><TimeCreated SystemTime='2026-12-07T16:24:59Z'/><Data>{}</Data></Event>",
            "y".repeat(1000)
        );
        assert_eq!(parse_event(&long).unwrap().data[0].1.len(), MAX_VALUE_CHARS);
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_system_log() {
        // Kernel-General 12 is written at every start-up.
        let events = query(
            "System",
            "*[System[Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12]]",
            3,
        )
        .unwrap();
        assert!(!events.is_empty());
        assert!(events.windows(2).all(|p| p[0].time_ms >= p[1].time_ms));
    }
}
