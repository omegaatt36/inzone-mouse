//! Logs of the HID traffic between the mouse and a program.
//!
//! The logger in `tools/webhid-logger.js` writes one JSON object per line for
//! INZONE Hub for web, and `inzone --log` writes the same for this project's
//! own traffic. These helpers read and write that format and point out which
//! bytes changed between two reports of the same kind, which is how a
//! setting's position in a report is found: change one slider in the web app
//! and see which offsets move.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("line {line}: {source}")]
    Json {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("line {line}: data is not valid hex")]
    Hex { line: usize },
}

/// Which WebHID call produced the entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    /// Host to device, output report.
    SendReport,
    /// Host to device, feature report.
    SendFeatureReport,
    /// Device to host, answer to a feature report read.
    ReceiveFeatureReport,
    /// Device to host, input report event.
    InputReport,
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Op::SendReport => "out",
            Op::SendFeatureReport => "feat-out",
            Op::ReceiveFeatureReport => "feat-in",
            Op::InputReport => "in",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry {
    t: f64,
    op: Op,
    report_id: u8,
    data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

/// One report as seen on the wire, without the report ID byte.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Milliseconds since the logger started.
    pub t: f64,
    pub op: Op,
    pub report_id: u8,
    pub data: Vec<u8>,
    /// Note typed by the person capturing, e.g. "set DPI to 800".
    pub label: Option<String>,
}

/// Parses a JSON-lines capture. Blank lines are skipped.
pub fn parse(text: &str) -> Result<Vec<Entry>, CaptureError> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawEntry = serde_json::from_str(line).map_err(|source| CaptureError::Json {
            line: line_no,
            source,
        })?;
        let data = decode_hex(&raw.data).ok_or(CaptureError::Hex { line: line_no })?;
        out.push(Entry {
            t: raw.t,
            op: raw.op,
            report_id: raw.report_id,
            data,
            label: raw.label,
        });
    }
    Ok(out)
}

/// One entry as a line of a capture, without the line break.
pub fn to_line(entry: &Entry) -> String {
    let raw = RawEntry {
        t: entry.t,
        op: entry.op,
        report_id: entry.report_id,
        data: encode_hex(&entry.data),
        label: entry.label.clone(),
    };
    serde_json::to_string(&raw).expect("strings and numbers always serialize")
}

/// Decodes hex with optional spaces, e.g. "0a ff" or "0aff".
pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| {
            let hi = (pair[0] as char).to_digit(16)?;
            let lo = (pair[1] as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        })
        .collect()
}

/// Formats bytes as space separated lowercase hex.
pub fn encode_hex(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A byte that differs between two reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteChange {
    pub offset: usize,
    /// `None` when the offset is past the end of that report.
    pub before: Option<u8>,
    pub after: Option<u8>,
}

/// Lists every offset where `before` and `after` differ.
pub fn diff(before: &[u8], after: &[u8]) -> Vec<ByteChange> {
    let len = before.len().max(after.len());
    (0..len)
        .filter_map(|offset| {
            let b = before.get(offset).copied();
            let a = after.get(offset).copied();
            (b != a).then_some(ByteChange {
                offset,
                before: b,
                after: a,
            })
        })
        .collect()
}

/// Pairs each entry with the previous entry of the same op, report ID and
/// first byte, then diffs them. The first byte is used because vendor
/// protocols usually put a command number there, so this compares like with
/// like.
pub fn changes_between_similar(entries: &[Entry]) -> Vec<(usize, usize, Vec<ByteChange>)> {
    let mut out = Vec::new();
    for (i, cur) in entries.iter().enumerate() {
        let prev = entries[..i].iter().enumerate().rev().find(|(_, p)| {
            p.op == cur.op && p.report_id == cur.report_id && p.data.first() == cur.data.first()
        });
        if let Some((j, p)) = prev {
            let changes = diff(&p.data, &cur.data);
            if !changes.is_empty() {
                out.push((j, i, changes));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        assert_eq!(decode_hex("0a ff 00"), Some(vec![0x0a, 0xff, 0x00]));
        assert_eq!(decode_hex("0AfF"), Some(vec![0x0a, 0xff]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
        assert_eq!(encode_hex(&[0x0a, 0xff]), "0a ff");
    }

    #[test]
    fn parse_reads_lines_and_skips_blanks() {
        let log = r#"{"t":1.5,"op":"sendFeatureReport","reportId":6,"data":"01 02","label":"dpi 800"}

{"t":2,"op":"receiveFeatureReport","reportId":6,"data":"0102ff"}"#;
        let entries = parse(log).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].op, Op::SendFeatureReport);
        assert_eq!(entries[0].label.as_deref(), Some("dpi 800"));
        assert_eq!(entries[1].data, vec![1, 2, 0xff]);
    }

    #[test]
    fn a_line_has_the_logger_format_and_reads_back() {
        let entry = Entry {
            t: 12.5,
            op: Op::InputReport,
            report_id: 0,
            data: vec![0xa0, 4],
            label: None,
        };
        let line = to_line(&entry);
        assert_eq!(
            line,
            r#"{"t":12.5,"op":"inputReport","reportId":0,"data":"a0 04"}"#
        );
        assert_eq!(parse(&line).unwrap(), vec![entry]);
    }

    #[test]
    fn parse_reports_bad_line_number() {
        let log = "{\"t\":1,\"op\":\"sendReport\",\"reportId\":1,\"data\":\"0\"}";
        assert!(matches!(parse(log), Err(CaptureError::Hex { line: 1 })));
    }

    #[test]
    fn diff_finds_changed_and_extra_bytes() {
        let changes = diff(&[1, 2, 3], &[1, 9, 3, 4]);
        assert_eq!(
            changes,
            vec![
                ByteChange {
                    offset: 1,
                    before: Some(2),
                    after: Some(9)
                },
                ByteChange {
                    offset: 3,
                    before: None,
                    after: Some(4)
                },
            ]
        );
    }

    #[test]
    fn similar_changes_compare_same_command_only() {
        let e = |op, first: u8, rest: u8| Entry {
            t: 0.0,
            op,
            report_id: 6,
            data: vec![first, rest],
            label: None,
        };
        let entries = vec![
            e(Op::SendFeatureReport, 0x10, 0x01),
            e(Op::SendFeatureReport, 0x20, 0x01),
            e(Op::SendFeatureReport, 0x10, 0x02),
        ];
        let found = changes_between_similar(&entries);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0);
        assert_eq!(found[0].1, 2);
        assert_eq!(found[0].2[0].offset, 1);
    }
}
