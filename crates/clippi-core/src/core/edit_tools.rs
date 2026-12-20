//! 编辑面板的文本工具（与 gpui 壳 `ui/edit_panel.rs` 同口径）：
//! 格式化 JSON、清洗文本、Base64 解码、URL 解码。纯函数，无界面依赖。

/// 格式化 JSON：解析失败时原样返回。
pub fn json_format(text: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string()),
        Err(_) => text.to_string(),
    }
}

/// 清洗文本：统一换行、逐行去首尾空白、丢空行、行内连续空白折叠为一个空格。
pub fn trim_text(text: &str) -> String {
    let text = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let mut result = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut prev_ws = false;
        for ch in trimmed.chars() {
            if ch.is_whitespace() {
                if !prev_ws {
                    result.push(' ');
                    prev_ws = true;
                }
            } else {
                result.push(ch);
                prev_ws = false;
            }
        }
        result.push('\n');
    }
    if result.ends_with('\n') {
        result.pop();
    }
    result
}

/// Base64 解码（兼容 `data:...;base64,` 前缀；标准与 URL-safe 两种字母表）；失败时原样返回。
pub fn decode_base64(text: &str) -> String {
    use base64::Engine;
    let encoded = if let Some(pos) = text.find(";base64,") {
        &text[pos + 8..]
    } else {
        text
    };
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) {
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    match base64::engine::general_purpose::URL_SAFE.decode(encoded) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => text.to_string(),
    }
}

/// URL 百分号解码；输入不是合法 UTF-8 时原样返回。
pub fn url_decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8()
        .map(|decoded| decoded.into_owned())
        .unwrap_or_else(|_| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_format_pretty_prints_and_keeps_invalid_input() {
        assert_eq!(json_format(r#"{"a":1}"#), "{\n  \"a\": 1\n}");
        assert_eq!(json_format("not json"), "not json");
    }

    #[test]
    fn trim_text_drops_blank_lines_and_collapses_spaces() {
        assert_eq!(trim_text("  a   b  \r\n\r\n c\t d \n"), "a b\nc d");
        assert_eq!(trim_text("   \n \n"), "");
    }

    #[test]
    fn base64_decode_handles_standard_data_urls_and_garbage() {
        assert_eq!(decode_base64("aGVsbG8="), "hello");
        assert_eq!(decode_base64("data:text/plain;base64,aGVsbG8="), "hello");
        assert_eq!(decode_base64("@@@"), "@@@");
    }

    #[test]
    fn url_decode_expands_percent_escapes() {
        assert_eq!(url_decode("a%20b%E4%B8%AD"), "a b中");
        assert_eq!(url_decode("plain"), "plain");
    }
}
