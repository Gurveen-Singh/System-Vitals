//! Reads Windows event log entries (ID and time only), newest first.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub id: u32,
    pub time_ms: i64,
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
    Some(Event { id, time_ms })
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
        assert_eq!(
            parse_event(xml),
            Some(Event {
                id: 6008,
                time_ms: 1_796_660_699_000
            })
        );
        assert_eq!(parse_event("<Event/>"), None);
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
