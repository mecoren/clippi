//! Portable history export/import formats (Clippi JSON, CSV, Markdown).
//!
//! Pure data layer shared by the UI and future CLI. ClipboardItem is a DB row
//! with non-serializable timestamps, so the portable shape is a small record
//! carrying the user-visible fields only.

use crate::core::types::ClipboardItem;
use serde::{Deserialize, Serialize};

pub const CSV_HEADER: &str = "content_type,text,tags,favorite,note,created_at,source_app";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRecord {
    pub content_type: String,
    pub text: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub note: String,
    pub created_at: String,
    pub source_app: String,
}

impl ExportRecord {
    pub fn from_item(item: &ClipboardItem) -> Self {
        Self {
            content_type: item.content_type.as_str().to_string(),
            text: item.full_text.clone(),
            tags: item.tags.iter().map(|tag| tag.name.clone()).collect(),
            favorite: item.is_favorite,
            note: item.note.clone(),
            created_at: item.created_at.to_rfc3339(),
            source_app: item.source_app_name.clone(),
        }
    }
}

pub fn to_json(records: &[ExportRecord]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(records)
}

pub fn from_json(json: &str) -> Result<Vec<ExportRecord>, serde_json::Error> {
    serde_json::from_str(json)
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn to_csv(records: &[ExportRecord]) -> String {
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for record in records {
        let fields = [
            record.content_type.clone(),
            record.text.clone(),
            record.tags.join(";"),
            record.favorite.to_string(),
            record.note.clone(),
            record.created_at.clone(),
            record.source_app.clone(),
        ];
        let line = fields
            .iter()
            .map(|field| csv_escape(field))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn parse_csv_line(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    if quoted {
        return Err("unterminated quoted CSV field".into());
    }
    fields.push(current);
    Ok(fields)
}

/// Parse the CSV emitted by [`to_csv`]. Multi-line quoted fields are joined
/// before parsing so notes and text containing newlines survive a roundtrip.
pub fn from_csv(csv: &str) -> Result<Vec<ExportRecord>, String> {
    let mut rows = Vec::new();
    let mut row = String::new();
    for line in csv.lines() {
        if !row.is_empty() {
            row.push('\n');
        }
        row.push_str(line);
        let quoted = row.chars().filter(|&c| c == '"').count() % 2 == 1;
        if !quoted {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        return Err("unterminated quoted CSV row".into());
    }
    let mut records = Vec::new();
    for (index, line) in rows.into_iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let fields = parse_csv_line(&line)?;
        if index == 0 && fields.join(",") == CSV_HEADER {
            continue;
        }
        if fields.len() != 7 {
            return Err(format!("expected 7 CSV fields, got {}", fields.len()));
        }
        let tags = fields[2]
            .split(';')
            .filter(|tag| !tag.is_empty())
            .map(str::to_string)
            .collect();
        records.push(ExportRecord {
            content_type: fields[0].clone(),
            text: fields[1].clone(),
            tags,
            favorite: fields[3].eq_ignore_ascii_case("true"),
            note: fields[4].clone(),
            created_at: fields[5].clone(),
            source_app: fields[6].clone(),
        });
    }
    Ok(records)
}

pub fn to_markdown(records: &[ExportRecord]) -> String {
    let mut out = String::from("# Clippi History\n\n");
    for record in records {
        out.push_str(&format!("## {}\n\n", record.created_at));
        out.push_str("```text\n");
        out.push_str(&record.text.replace("```", "`\u{200b}`\u{200b}`"));
        out.push_str("\n```\n\n");
        if !record.note.is_empty() {
            out.push_str(&format!("- Note: {}\n", record.note));
        }
        if !record.tags.is_empty() {
            out.push_str(&format!("- Tags: {}\n", record.tags.join(", ")));
        }
        if record.favorite {
            out.push_str("- Favorite\n");
        }
        if !record.source_app.is_empty() {
            out.push_str(&format!("- Source: {}\n", record.source_app));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(index: usize) -> ExportRecord {
        ExportRecord {
            content_type: "plain_text".into(),
            text: format!("line {index}\nwith, comma and \"quote\""),
            tags: vec![format!("tag{}", index % 3), "shared".into()],
            favorite: index.is_multiple_of(2),
            note: format!("note {index}"),
            created_at: format!("2026-01-01T00:00:{:02}+00:00", index % 60),
            source_app: "TestApp".into(),
        }
    }

    #[test]
    fn json_roundtrip_preserves_all_records() {
        let records: Vec<_> = (0..1000).map(sample).collect();
        let json = to_json(&records).unwrap();
        assert_eq!(from_json(&json).unwrap(), records);
    }

    #[test]
    fn csv_roundtrip_preserves_special_characters() {
        let records: Vec<_> = (0..1000).map(sample).collect();
        let csv = to_csv(&records);
        assert_eq!(from_csv(&csv).unwrap(), records);
    }

    #[test]
    fn markdown_contains_every_record() {
        let records: Vec<_> = (0..10).map(sample).collect();
        let md = to_markdown(&records);
        assert!(md.starts_with("# Clippi History"));
        for record in &records {
            assert!(md.contains(&record.note));
        }
    }
}
