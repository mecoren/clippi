//! 编辑面板的富文本往返与预览辅助：HTML↔文本切换缓存、Markdown 行解析。

/// 从 HTML 切换离开时缓存原文档与提取出的纯文本段落。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlCache {
    pub html: String,
    pub plain: String,
    pub segments: Vec<String>,
}

pub struct TypeSwitch {
    pub value: Option<String>,
    pub cache: Option<HtmlCache>,
}

pub fn is_rich_editor_type(kind: &str) -> bool {
    matches!(kind, "markdown" | "html")
}

pub fn is_html_editor_type(kind: &str) -> bool {
    kind == "html"
}

/// 切换编辑类型对缓冲区的影响：只有 HTML 参与文本往返。
pub fn type_switch(
    old_type: &str,
    new_type: &str,
    current: &str,
    cache: Option<HtmlCache>,
) -> TypeSwitch {
    let leaving_html = is_html_editor_type(old_type) && !is_html_editor_type(new_type);
    if leaving_html {
        let (plain, segments) = extract_text_and_segments(current);
        return TypeSwitch {
            value: Some(plain.clone()),
            cache: Some(HtmlCache {
                html: current.to_string(),
                plain,
                segments,
            }),
        };
    }

    let entering_html = !is_html_editor_type(old_type) && is_html_editor_type(new_type);
    if entering_html {
        let Some(cache) = cache else {
            return TypeSwitch {
                value: None,
                cache: None,
            };
        };
        let restored = if current == cache.plain {
            cache.html.clone()
        } else {
            replace_text_in_html(&cache.html, current, &cache.segments)
        };
        return TypeSwitch {
            value: Some(restored),
            cache: None,
        };
    }

    TypeSwitch { value: None, cache }
}

/// 提取 HTML 的可见文本，同时记录文本段用于反向回填。
pub fn extract_text_and_segments(html: &str) -> (String, Vec<String>) {
    let mut text = String::with_capacity(html.len());
    let mut segments: Vec<String> = Vec::new();
    let mut current_text = String::new();
    let mut current_tag = String::new();
    let mut in_tag = false;
    let mut in_tag_name = true;
    let mut last_was_newline = false;

    for ch in html.chars() {
        if ch == '<' {
            if !current_text.is_empty() {
                if !current_text.chars().all(|c| c.is_whitespace()) {
                    text.push_str(&current_text);
                    segments.push(current_text.clone());
                    last_was_newline = false;
                }
                current_text.clear();
            }
            in_tag = true;
            in_tag_name = true;
            current_tag.clear();
        } else if ch == '>' {
            in_tag = false;
            in_tag_name = false;
            let tag_lower = current_tag.to_lowercase();
            if is_block_tag(&tag_lower) && !last_was_newline {
                text.push('\n');
                last_was_newline = true;
            }
            current_tag.clear();
        } else if in_tag {
            if in_tag_name {
                if current_tag.is_empty() && ch == '/' {
                    current_tag.push(ch);
                } else if ch == '/' || ch.is_whitespace() {
                    in_tag_name = false;
                } else {
                    current_tag.push(ch);
                }
            }
        } else if last_was_newline && ch.is_whitespace() && ch != '\n' {
            continue;
        } else if ch == '\n' {
            if !last_was_newline {
                current_text.push('\n');
            }
        } else {
            current_text.push(ch);
            last_was_newline = false;
        }
    }

    if !current_text.is_empty() {
        let trimmed: String = current_text
            .chars()
            .filter(|&c| c != '\n' || !last_was_newline)
            .collect();
        if !trimmed.chars().all(|c| c.is_whitespace()) {
            text.push_str(&trimmed);
            segments.push(trimmed);
        }
    }

    let mut result = String::with_capacity(text.len());
    let mut prev_newline = false;
    for ch in text.chars() {
        if ch == '\n' {
            if !prev_newline {
                result.push('\n');
                prev_newline = true;
            }
        } else {
            result.push(ch);
            prev_newline = false;
        }
    }
    let result = result.trim().to_string();
    let result = result
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");

    (result, segments)
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "/p" | "/div"
            | "/li"
            | "/tr"
            | "/h1"
            | "/h2"
            | "/h3"
            | "/h4"
            | "/h5"
            | "/h6"
            | "/table"
            | "/ul"
            | "/ol"
            | "/blockquote"
            | "/section"
            | "/article"
            | "/header"
            | "/footer"
            | "/nav"
            | "/main"
            | "/pre"
            | "/figure"
            | "/figcaption"
            | "/dl"
            | "/dt"
            | "/dd"
            | "/td"
            | "/th"
            | "/hr"
    ) || tag.starts_with("br")
}

/// 把编辑后的纯文本按行回填到原 HTML 的文本节点；行数不一致时放弃改写。
pub fn replace_text_in_html(html: &str, new_plain: &str, old_segments: &[String]) -> String {
    let new_segments: Vec<&str> = new_plain.lines().collect();
    if new_segments.len() != old_segments.len() {
        return html.to_string();
    }
    let mut result = html.to_string();
    for (old, new) in old_segments.iter().zip(new_segments.iter()) {
        if old == new {
            continue;
        }
        let pattern = format!(">{old}<");
        if let Some(pos) = result.find(&pattern) {
            let replacement = format!(">{new}<");
            result.replace_range(pos..pos + pattern.len(), &replacement);
        }
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdLineKind {
    Heading(u8),
    Bullet,
    Quote,
    Code,
    Text,
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdLine {
    pub kind: MdLineKind,
    pub text: String,
}

/// 轻量 Markdown 预览行解析：标题 / 列表 / 引用 / 代码块 / 段落。
pub fn markdown_lines(source: &str) -> Vec<MdLine> {
    let mut lines = Vec::new();
    let mut in_code = false;
    for raw in source.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(MdLine {
                kind: MdLineKind::Code,
                text: raw.to_string(),
            });
            continue;
        }
        if trimmed.is_empty() {
            lines.push(MdLine {
                kind: MdLineKind::Blank,
                text: String::new(),
            });
            continue;
        }
        if let Some((level, rest)) = heading(trimmed) {
            lines.push(MdLine {
                kind: MdLineKind::Heading(level),
                text: strip_inline(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            lines.push(MdLine {
                kind: MdLineKind::Quote,
                text: strip_inline(rest.trim_start_matches(' ')),
            });
            continue;
        }
        if let Some(rest) = bullet(trimmed) {
            lines.push(MdLine {
                kind: MdLineKind::Bullet,
                text: strip_inline(rest),
            });
            continue;
        }
        lines.push(MdLine {
            kind: MdLineKind::Text,
            text: strip_inline(trimmed),
        });
    }
    lines
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &line[hashes..];
    let rest = rest.strip_prefix(' ')?;
    let rest = rest.trim_end_matches('#').trim_end();
    Some((hashes as u8, rest))
}

fn bullet(line: &str) -> Option<&str> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some(rest);
        }
    }
    let digits = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        let rest = &line[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some(rest);
        }
    }
    None
}

fn strip_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '!'
            && i + 1 < chars.len()
            && chars[i + 1] == '['
            && let Some((label, next)) = link_at(&chars, i + 1)
        {
            out.push_str(&label);
            i = next;
            continue;
        }
        if chars[i] == '['
            && let Some((label, next)) = link_at(&chars, i)
        {
            out.push_str(&label);
            i = next;
            continue;
        }
        if chars[i] == '`' {
            i += 1;
            continue;
        }
        if (chars[i] == '*' || chars[i] == '_') && i + 1 < chars.len() && chars[i + 1] == chars[i] {
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn link_at(chars: &[char], start: usize) -> Option<(String, usize)> {
    if chars.get(start) != Some(&'[') {
        return None;
    }
    let mut end = start + 1;
    while end < chars.len() && chars[end] != ']' {
        end += 1;
    }
    if end + 1 >= chars.len() || chars[end + 1] != '(' {
        return None;
    }
    let mut close = end + 2;
    while close < chars.len() && chars[close] != ')' {
        close += 1;
    }
    if close >= chars.len() {
        return None;
    }
    let label: String = chars[start + 1..end].iter().collect();
    Some((label, close + 1))
}

pub fn html_preview_text(source: &str) -> String {
    clippi_core::core::html_text::visible_text(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_round_trip_restores_document_and_tracks_edits() {
        let html = "<p>hello</p><p>world</p>";
        let plain_switch = type_switch("html", "plain_text", html, None);
        let plain = plain_switch.value.clone().unwrap();
        assert_eq!(plain, "hello\nworld");
        let cache = plain_switch.cache.unwrap();

        let restored = type_switch("plain_text", "html", &plain, Some(cache.clone()));
        assert_eq!(restored.value.as_deref(), Some(html));

        let edited = type_switch("plain_text", "html", "hello\nagain", Some(cache));
        assert_eq!(edited.value.as_deref(), Some("<p>hello</p><p>again</p>"));
    }

    #[test]
    fn entering_html_without_cache_keeps_buffer() {
        let switched = type_switch("markdown", "html", "<p>as typed</p>", None);
        assert_eq!(switched.value, None);
        assert!(switched.cache.is_none());
    }

    #[test]
    fn markdown_preview_parses_blocks_and_strips_inline_markers() {
        let lines = markdown_lines(
            "# Title\n\n- item **bold** and [link](https://example.com)\n> quote\n```\ncode *raw*\n```\n1. first",
        );
        assert_eq!(
            lines[0],
            MdLine {
                kind: MdLineKind::Heading(1),
                text: "Title".into()
            }
        );
        assert_eq!(lines[1].kind, MdLineKind::Blank);
        assert_eq!(
            lines[2],
            MdLine {
                kind: MdLineKind::Bullet,
                text: "item bold and link".into()
            }
        );
        assert_eq!(
            lines[3],
            MdLine {
                kind: MdLineKind::Quote,
                text: "quote".into()
            }
        );
        assert_eq!(
            lines[4],
            MdLine {
                kind: MdLineKind::Code,
                text: "code *raw*".into()
            }
        );
        assert_eq!(
            lines[5],
            MdLine {
                kind: MdLineKind::Bullet,
                text: "first".into()
            }
        );
    }

    #[test]
    fn html_preview_shows_visible_text_only() {
        let text = html_preview_text(
            "<html><head><style>p{color:red}</style></head><body><p>Body&nbsp;text</p><script>x()</script></body></html>",
        );
        assert!(text.contains("Body text"));
        assert!(!text.contains("color:red"));
        assert!(!text.contains("x()"));
    }
}
