//! Clipboard card — renders a single clipboard entry.
//!
//! Matches the original Slint ClipboardList.slint card design:
//! - 10px border-radius, surface bg, 1px border, drop shadow
//! - Content type icon area (left, 36-38px) + content area (right, flex)
//! - Fav indicator bar (left edge, 3px, fav-color, scales with card height)
//! - Selection badge (top-left, 12x12, accent bg)
//! - Bottom info row: tag pills + time label (9px font, 18px pills)
//! - Dynamic height: 68/96/128px based on content type and card-height-mode

use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use base64::Engine;
use gpui::prelude::FluentBuilder;
use gpui::*;

use super::widgets;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::text::{TextView, TextViewStyle};

use crate::ui::transition::keyed_transition;

use super::design::motion;
use clippi_core::core::color::detect_color;
use clippi_core::core::frontend::PANEL_OFFSET_X;
use clippi_core::core::html_text;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::rtf_text;
use clippi_core::core::transfer_types::{
    TRANSFER_STATUS_CLOUD_UID, TRANSFER_STATUS_DOWNLOADING_UID, TRANSFER_STATUS_LOCAL_UID,
    TRANSFER_STATUS_PINNED_UID, TRANSFER_STATUS_RETENTION_UID,
};
use clippi_core::core::types::{
    format_card_time, parse_hex_color, url_domain, url_path, url_site_name, ClipboardItem,
    ContentType, DisplayKind, FileData, FileInfo, HotkeyPasteFormat, RichData,
};

use super::components::sensitive_text::SensitiveText;
use super::components::spinner::activity_spinner;
use super::design::palette::Palette;
use super::design::size::Radius;
use super::font::{sc, scale};
use super::hover_toolbar::{
    button_anchor, buttons_for, toolbar_width, HoverToolbar, HoverToolbarProps, ToolbarBounds,
};
use super::rich_preview::{self, StyledHtmlSpan};
use super::search_highlight;

type CardClickHandler = Rc<dyn Fn(usize, Modifiers, Point<Pixels>, &mut Window, &mut App)>;
/// 按住左键移动：判断是否已成拖出（参数是卡片下标与当前指针位置）。
type CardDragHandler = Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>;
type CardDoubleClickHandler = Rc<dyn Fn(usize, Modifiers, &mut Window, &mut App)>;
type CardActionHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type CardMoreHandler = Rc<dyn Fn(&'static str, Point<Pixels>, &mut Window, &mut App)>;
/// 中键动作：参数是卡片在列表里的下标。
type CardMiddleClickHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type CardWindowHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type CardFormatHandler = Rc<dyn Fn(HotkeyPasteFormat, &mut Window, &mut App)>;

const INFO_PILL_FONT_SIZE: f32 = 9.0;
const INFO_PILL_GAP: f32 = 4.0;
const INFO_PILL_BORDER_WIDTH: f32 = 1.0;
const INFO_PILL_PADDING_X: f32 = 5.0;
const HOTKEY_PILL_ICON_WIDTH: f32 = 9.0;
const HOTKEY_PILL_ICON_GAP: f32 = 3.0;
const TIME_PILL_PADDING_X: f32 = 7.0;
const PANEL_BORDER_WIDTH: f32 = 1.0;
const LIST_PADDING_X: f32 = 8.0;
const CARD_PADDING_X: f32 = 10.0;
/// 卡片顶部信息行：来源图标 + 类型 + 时间，悬浮时右侧滑出操作图标。
const CARD_HEADER_HEIGHT: f32 = 20.0;
/// 头部信息行与内容预览之间的间距。
const CARD_HEADER_GAP: f32 = 4.0;
const CARD_HEADER_ICON_SIZE: f32 = 16.0;
const MAX_ICON_CACHE_JOBS: usize = 4;

#[derive(Clone, Copy)]
enum TransferPillKind {
    Cloud,
    Local,
    Downloading,
}

static ICON_CACHE_JOBS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn try_start_icon_cache_job(key: &str) -> bool {
    let mut jobs = ICON_CACHE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
    if jobs.iter().any(|job| job == key) || jobs.len() >= MAX_ICON_CACHE_JOBS {
        return false;
    }
    jobs.push(key.to_string());
    true
}

fn finish_icon_cache_job(key: &str) {
    ICON_CACHE_JOBS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|job| job != key);
}

/// 同屏卡片的标签、时间与尺寸胶囊高度重复，文本整形按
/// (文本, 字体族, 字号缩放, 内边距) 缓存，避免每帧每张卡片重排一遍。
const PILL_WIDTH_CACHE_CAPACITY: usize = 512;

#[derive(Clone, PartialEq, Eq, Hash)]
struct PillWidthKey {
    text: String,
    font_family: SharedString,
    scale: u32,
    padding: u32,
}

thread_local! {
    static PILL_WIDTH_CACHE: RefCell<HashMap<PillWidthKey, f32>> = RefCell::new(HashMap::new());
}

fn info_pill_width(text: &str, padding_x: f32, window: &Window) -> f32 {
    let style = window.text_style();
    let key = PillWidthKey {
        text: text.to_owned(),
        font_family: style.font_family.clone(),
        scale: scale().to_bits(),
        padding: padding_x.to_bits(),
    };
    if let Some(width) = PILL_WIDTH_CACHE.with(|cache| cache.borrow().get(&key).copied()) {
        return width;
    }
    let text: SharedString = text.to_owned().into();
    let run = window.text_style().to_run(text.len());
    let line = window
        .text_system()
        .shape_line(text, px(INFO_PILL_FONT_SIZE), &[run], None);

    let width = f32::from(line.width).ceil() + padding_x * 2.0 + INFO_PILL_BORDER_WIDTH * 2.0;
    PILL_WIDTH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= PILL_WIDTH_CACHE_CAPACITY {
            cache.clear();
        }
        cache.insert(key, width);
    });
    width
}

fn hotkey_pill_width(hotkey: &str, window: &Window) -> f32 {
    info_pill_width(hotkey, INFO_PILL_PADDING_X, window)
        + HOTKEY_PILL_ICON_WIDTH
        + HOTKEY_PILL_ICON_GAP
}

fn info_row_width(pill_width_sum: f32, pill_count: usize) -> f32 {
    pill_width_sum + INFO_PILL_GAP * pill_count.saturating_sub(1) as f32
}

fn visible_tag_count(
    tag_widths: &[f32],
    fixed_widths: &[f32],
    available_width: f32,
    mut overflow_width: impl FnMut(usize) -> f32,
) -> usize {
    let fixed_width_sum = fixed_widths.iter().sum::<f32>();
    let all_tag_width_sum = tag_widths.iter().sum::<f32>();
    let all_pill_count = fixed_widths.len() + tag_widths.len();

    if info_row_width(fixed_width_sum + all_tag_width_sum, all_pill_count) <= available_width {
        return tag_widths.len();
    }

    for visible_count in (0..tag_widths.len()).rev() {
        let hidden_count = tag_widths.len() - visible_count;
        let visible_width_sum = tag_widths[..visible_count].iter().sum::<f32>();
        let pill_count = fixed_widths.len() + visible_count + 1;
        let width = info_row_width(
            fixed_width_sum + visible_width_sum + overflow_width(hidden_count),
            pill_count,
        );
        if width <= available_width {
            return visible_count;
        }
    }

    0
}

/// Available width for the card's bottom info row, in *design* units so it can
/// be compared against the design-unit pill widths from `info_pill_width`.
/// The outer (window/sidebar) chrome does not zoom, so the real viewport slice
/// is converted back to design units by dividing out the scale.
fn info_row_available_width(window: &Window) -> f32 {
    let card_width_real = f32::from(window.viewport_size().width)
        - PANEL_OFFSET_X
        - PANEL_BORDER_WIDTH * 2.0
        - LIST_PADDING_X * 2.0;
    (card_width_real / scale() - CARD_PADDING_X * 2.0).max(0.0)
}

#[cfg(test)]
mod info_row_tests {
    use super::{
        estimate_card_height, file_name_segments, image_is_waiting_for_sync, remaining_days_ceil,
        rich_preview, visible_tag_count, RichPreview,
    };
    use clippi_core::core::types::{ClipboardItem, ContentType, RichData};
    use gpui::rgb;

    fn rich_item(text: &str, rich: RichData) -> ClipboardItem {
        ClipboardItem::new_text(1, text, ContentType::RichText, None, Some(&rich))
    }

    /// Visible text the card would render for an item, whatever preview
    /// flavour it picked.
    fn preview_visible_text(item: &ClipboardItem) -> String {
        match rich_preview(item) {
            RichPreview::StyledHtml { visible_text, .. } => visible_text,
            RichPreview::Html(html) => clippi_core::core::html_text::visible_text(&html),
            RichPreview::Markdown(text) | RichPreview::Plain(text) => text,
        }
    }

    /// Issue #91: WPS buries the fragment behind ~29 KB of Office XML, so the
    /// bounded list preview kept metadata only and the card rendered nothing.
    #[test]
    fn office_metadata_heavy_preview_renders_the_fragment() {
        let full = clippi_core::core::html_text::office_fragment_html_fixture();
        let preview = clippi_core::core::html_text::preview_html(&full, 4096);
        let item = rich_item(
            "效果良好",
            RichData {
                html: Some(preview),
                ..Default::default()
            },
        );

        assert_eq!(preview_visible_text(&item), "效果良好");
    }

    /// Safety net for previews that are metadata only — a document without a
    /// fragment marker, or history stored before the anchor rule: the card
    /// falls back to the captured plain text instead of rendering Office XML.
    #[test]
    fn metadata_only_preview_falls_back_to_full_text() {
        let full = clippi_core::core::html_text::office_fragment_html_fixture();
        let prefix: String = full.chars().take(4096).collect();
        let item = rich_item(
            "效果良好",
            RichData {
                html: Some(prefix),
                ..Default::default()
            },
        );

        assert_eq!(preview_visible_text(&item), "效果良好");
    }

    #[test]
    fn word_html_with_fragment_renders_styled_preview() {
        let html = r#"<html xmlns:w="urn:schemas-microsoft-com:office:word"><head><style>p.MsoNormal{font-family:"Times New Roman"}</style></head><body lang=ZH-CN><!--StartFragment--><p><span style='color:#ff0000'>带超链接的文字</span></p><!--EndFragment--></body></html>"#;
        let item = rich_item(
            "带超链接的文字",
            RichData {
                html: Some(html.to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::StyledHtml { visible_text, .. } => {
                assert_eq!(visible_text, "带超链接的文字");
            }
            _ => panic!("expected styled html preview"),
        }
    }

    #[test]
    fn word_html_metadata_only_falls_back_to_full_text() {
        let html = r#"<html xmlns:w="urn:schemas-microsoft-com:office:word"><head><style>p.MsoNormal{font-family:"Times New Roman"}</style></head><body><!--StartFragment--><!--EndFragment--></body></html>"#;
        let item = rich_item(
            "与保险公司协调处理索赔并解决问题。",
            RichData {
                html: Some(html.to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => {
                assert_eq!(text, "与保险公司协调处理索赔并解决问题。")
            }
            _ => panic!("expected plain text fallback"),
        }
    }

    #[test]
    fn html_with_only_head_content_falls_back_to_full_text() {
        let html = r#"<html><head><style>p.MsoNormal{font-family:"Times New Roman";}</style></head><body></body></html>"#;
        let item = rich_item(
            "plain fallback text",
            RichData {
                html: Some(html.to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "plain fallback text"),
            _ => panic!("expected plain text fallback"),
        }
    }

    #[test]
    fn rtf_without_text_falls_back_to_full_text() {
        let item = rich_item(
            "fallback text",
            RichData {
                rtf: Some("{\\rtf1\\ansi\\b\\i\\ul}".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "fallback text"),
            _ => panic!("expected plain text fallback"),
        }
    }

    #[test]
    fn rtf_with_text_uses_plain_preview() {
        let item = rich_item(
            "Hello World",
            RichData {
                rtf: Some("{\\rtf1\\ansi Hello World}".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "Hello World"),
            _ => panic!("expected plain preview"),
        }
    }

    #[test]
    fn html_without_visible_text_falls_back_to_rtf() {
        let html = r#"<html><head><style>p.MsoNormal{font-family:"Times New Roman";}</style></head><body></body></html>"#;
        let item = rich_item(
            "富文本内容",
            RichData {
                html: Some(html.to_string()),
                rtf: Some("{\\rtf1\\ansi 富文本内容}".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "富文本内容"),
            _ => panic!("expected RTF fallback preview"),
        }
    }

    #[test]
    fn html_and_rtf_without_text_fall_back_to_full_text() {
        let item = rich_item(
            "plain fallback text",
            RichData {
                html: Some(r#"<html><body></body></html>"#.to_string()),
                rtf: Some("{\\rtf1\\ansi\\b\\i\\ul}".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "plain fallback text"),
            _ => panic!("expected plain text fallback"),
        }
    }

    #[test]
    fn wps_class_styled_cell_renders_styled_preview() {
        // WPS table cell styled through a `<style>` class selector
        // (`.et2` applied to `<td>`) → styled span preview, not plain text.
        let html = r#"<html><head><style>.et2 { color: #ff6600; }</style></head><body><table><tr><td class=et2>测试文本</td></tr></table></body></html>"#;
        let item = rich_item(
            "测试文本",
            RichData {
                html: Some(html.to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::StyledHtml { lines, .. } => {
                assert!(lines
                    .iter()
                    .flatten()
                    .any(|span| span.color == Some(rgb(0xFF6600))));
            }
            _ => panic!("expected styled html preview"),
        }
    }

    #[test]
    fn remaining_days_ceil_never_collapses_day_boundaries() {
        let hour = chrono::Duration::hours(1);
        assert_eq!(remaining_days_ceil(hour * 24), 1);
        // Sub-hour remainders must round up, not truncate.
        assert_eq!(
            remaining_days_ceil(hour * 24 + chrono::Duration::seconds(1)),
            2
        );
        assert_eq!(remaining_days_ceil(hour * 25), 2);
        assert_eq!(
            remaining_days_ceil(hour * 47 + chrono::Duration::minutes(59)),
            2
        );
        assert_eq!(
            remaining_days_ceil(hour * 48 + chrono::Duration::seconds(1)),
            3
        );
    }

    #[test]
    fn file_name_segments_highlight_full_name_terms() {
        // A complete file name as one search term must highlight across the
        // stem/extension split (the filter matches the full name).
        let terms = vec!["report.pdf".to_string()];
        let (stem, ext) = file_name_segments("report.pdf", 6, &terms);
        assert_eq!(stem, vec![("report".to_string(), true)]);
        assert_eq!(ext, vec![(".pdf".to_string(), true)]);
    }

    #[test]
    fn file_name_segments_highlight_stem_only() {
        let terms = vec!["report".to_string()];
        let (stem, ext) = file_name_segments("report.pdf", 6, &terms);
        assert_eq!(stem, vec![("report".to_string(), true)]);
        assert_eq!(ext, vec![(".pdf".to_string(), false)]);
    }

    #[test]
    fn file_name_segments_highlight_extension_only() {
        let terms = vec!["pdf".to_string()];
        let (stem, ext) = file_name_segments("report.pdf", 6, &terms);
        assert_eq!(stem, vec![("report".to_string(), false)]);
        // The dot itself is not part of the match; only "pdf" highlights.
        assert_eq!(
            ext,
            vec![(".".to_string(), false), ("pdf".to_string(), true)]
        );
    }

    #[test]
    fn file_name_segments_highlight_multi_word_across_boundary() {
        // Two terms hitting the stem and the extension separately.
        let terms = vec!["report".to_string(), "pdf".to_string()];
        let (stem, ext) = file_name_segments("report.pdf", 6, &terms);
        assert_eq!(stem, vec![("report".to_string(), true)]);
        assert_eq!(
            ext,
            vec![(".".to_string(), false), ("pdf".to_string(), true)]
        );

        // A term spanning the boundary is split into two highlighted halves.
        let terms = vec!["report.p".to_string()];
        let (stem, ext) = file_name_segments("report.pdf", 6, &terms);
        assert_eq!(stem, vec![("report".to_string(), true)]);
        assert_eq!(
            ext,
            vec![(".p".to_string(), true), ("df".to_string(), false)]
        );
    }

    #[test]
    fn file_name_segments_highlight_chinese_pinyin() {
        // 工作计划 = 4 chars × 3 bytes; .docx = 5 bytes.
        let terms = vec!["gzjh".to_string()];
        let (stem, ext) = file_name_segments("工作计划.docx", 12, &terms);
        assert_eq!(stem, vec![("工作计划".to_string(), true)]);
        assert_eq!(ext, vec![(".docx".to_string(), false)]);
    }

    #[test]
    fn file_name_segments_plain_when_no_terms() {
        let (stem, ext) = file_name_segments("report.pdf", 6, &[]);
        assert_eq!(stem, vec![("report".to_string(), false)]);
        assert_eq!(ext, vec![(".pdf".to_string(), false)]);
    }

    #[test]
    fn shows_all_tags_when_they_fit() {
        let tags = [30.0, 40.0];
        let fixed = [50.0, 60.0];

        assert_eq!(
            visible_tag_count(&tags, &fixed, 192.0, |_| 24.0),
            tags.len()
        );
    }

    #[test]
    fn reserves_space_for_the_hidden_tag_count() {
        let tags = [30.0, 30.0, 30.0];
        let fixed = [40.0, 50.0];
        let visible = visible_tag_count(&tags, &fixed, 156.0, |_| 24.0);

        assert_eq!(visible, 1);
        assert_eq!(tags.len() - visible, 2);
    }

    #[test]
    fn keeps_fixed_pills_and_count_when_no_custom_tag_fits() {
        let tags = [30.0, 30.0];
        let fixed = [40.0, 50.0];

        assert_eq!(visible_tag_count(&tags, &fixed, 118.0, |_| 20.0), 0);
    }

    #[test]
    fn missing_managed_image_with_local_source_is_stale() {
        let image_path = clippi_core::core::paths::images_dir().join("missing-local-image.png");
        let mut item =
            ClipboardItem::new_image(1, &image_path.to_string_lossy(), 1, 100, 100, None);
        item.source_app_name = "Local App".to_string();

        assert!(!image_is_waiting_for_sync(&item));
    }

    #[test]
    fn missing_managed_image_without_local_source_can_still_be_synced() {
        let image_path = clippi_core::core::paths::images_dir().join("missing-synced-image.png");
        let item = ClipboardItem::new_image(1, &image_path.to_string_lossy(), 1, 100, 100, None);

        assert!(image_is_waiting_for_sync(&item));
    }

    #[test]
    fn remote_image_path_card_is_compact_in_auto_height_mode() {
        let mut item = ClipboardItem::new_image(1, r"\\NAS01\share\large-image.png", 1, 0, 0, None);
        item.rich_data = RichData {
            remote_host: Some("NAS01".to_string()),
            ..Default::default()
        }
        .to_json();

        assert_eq!(estimate_card_height(&item, "auto"), 92.0);
    }

    #[test]
    fn explicit_card_height_still_applies_to_remote_image_path_card() {
        let mut item = ClipboardItem::new_image(1, r"\\NAS01\share\large-image.png", 1, 0, 0, None);
        item.rich_data = RichData {
            remote_host: Some("NAS01".to_string()),
            ..Default::default()
        }
        .to_json();

        assert_eq!(estimate_card_height(&item, "medium"), 120.0);
        assert_eq!(estimate_card_height(&item, "high"), 152.0);
    }

    #[test]
    fn note_only_forces_compact_height_in_auto_mode() {
        let mut item = ClipboardItem::new_text(1, "content", ContentType::PlainText, None, None);
        item.note = "note".to_string();

        assert_eq!(estimate_card_height(&item, "auto"), 92.0);
        assert_eq!(estimate_card_height(&item, "low"), 92.0);
        assert_eq!(estimate_card_height(&item, "medium"), 120.0);
        assert_eq!(estimate_card_height(&item, "high"), 152.0);
    }
}

#[cfg(test)]
mod rtf_preview_tests {
    use super::{rich_preview, RichPreview};
    use clippi_core::core::types::{ClipboardItem, ContentType, RichData};

    fn rich_item(text: &str, rich: RichData) -> ClipboardItem {
        ClipboardItem::new_text(1, text, ContentType::RichText, None, Some(&rich))
    }

    /// RTF is the richer representation of the entry, so it wins over the
    /// plain-text flavour — symmetrically with HTML. The payload is decoded with
    /// the document's own escapes (`core::rtf_text`).
    #[test]
    fn rtf_payload_wins_over_the_plain_text_flavour() {
        let item = rich_item(
            "plain text flavour",
            RichData {
                rtf: Some(r"{\rtf1\ansi\uc1\u38169?\u35823?} detail".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "错误 detail"),
            _ => panic!("expected RTF preview"),
        }
    }

    #[test]
    fn rtf_code_is_displayed_literally() {
        let code = "<imgbtn pos=\"0,0\" name=\"btn_max\" skin=\"_skin.sys.btn.maximize\" animate=\"1\" />\n<imgbtn pos=\"0,0\" name=\"btn_restore\" show=\"0\" />";
        for text in [
            code,
            "# Heading\n**bold** _italic_ [link](https://example.com)",
        ] {
            for html in [None, Some("<html><body></body></html>".to_string())] {
                let item = rich_item(
                    text,
                    RichData {
                        html,
                        rtf: Some(clippi_core::core::rtf_text::plain_text_to_rtf(text)),
                        ..Default::default()
                    },
                );
                match rich_preview(&item) {
                    RichPreview::Plain(preview) => assert_eq!(preview, text),
                    _ => panic!("decoded RTF must render as literal text"),
                }
            }
        }
    }
    /// An RTF payload with no readable content keeps the captured plain text.
    #[test]
    fn rtf_without_text_falls_back_to_full_text() {
        let item = rich_item(
            "fallback text",
            RichData {
                rtf: Some("{\\rtf1\\ansi\\b\\i\\ul}".to_string()),
                ..Default::default()
            },
        );

        match rich_preview(&item) {
            RichPreview::Plain(text) => assert_eq!(text, "fallback text"),
            _ => panic!("expected plain text fallback"),
        }
    }
}

/// 内容类型对应的产品图标名（见 `ui/assets.rs` 的登记表）。
fn type_icon(item: &ClipboardItem, kind: DisplayKind, has_qr: bool) -> &'static str {
    // Use meta-type specific icons for email and phone
    if item.meta_type == "email" {
        return "MailIcon";
    }
    if item.meta_type == "phone" {
        return "PhoneIcon";
    }
    if has_qr {
        return "QrCodeIcon";
    }
    match kind {
        DisplayKind::PlainText => "TextIcon",
        DisplayKind::Html | DisplayKind::Markdown | DisplayKind::Rtf => "RichTextIcon",
        DisplayKind::Image => "ImageIcon",
        DisplayKind::File => "FilesIcon",
        DisplayKind::Link => "LinkIcon",
        DisplayKind::Path => "PathIcon",
        DisplayKind::Color => "ColorIcon",
        DisplayKind::Email => "MailIcon",
        DisplayKind::Phone => "PhoneIcon",
        DisplayKind::Secret => "SecretIcon",
    }
}

/// Get a content type display label.
fn type_label(
    item: &ClipboardItem,
    kind: DisplayKind,
    has_qr: bool,
    file_data: Option<&FileData>,
) -> String {
    // QR code is a special sub-type detected from rich_data, not the main kind
    if has_qr {
        return I18nKey::CardTypeQr.text().into();
    }

    match kind {
        DisplayKind::Html => I18nKey::CardTypeHtml.text().into(),
        DisplayKind::Markdown => I18nKey::CardTypeMd.text().into(),
        DisplayKind::Rtf => I18nKey::CardTypeRtf.text().into(),
        DisplayKind::Email => I18nKey::CardTypeEmail.text().into(),
        DisplayKind::Phone => I18nKey::CardTypePhone.text().into(),
        DisplayKind::Link => I18nKey::CardTypeUrl.text().into(),
        DisplayKind::Path => I18nKey::CardTypePath.text().into(),
        DisplayKind::Color => I18nKey::CardTypeColor.text().into(),
        DisplayKind::Secret => I18nKey::CardTypeSecret.text().into(),
        DisplayKind::File => {
            let parsed;
            let fd = match file_data {
                Some(fd) => fd,
                None => {
                    parsed = FileData::from_json(&item.file_data);
                    &parsed
                }
            };
            let is_dir = fd.files.first().is_some_and(|f| f.is_dir);
            if fd.files.len() == 1 && is_dir {
                I18nKey::CardTypeFolder.text().into()
            } else {
                I18nKey::CardTypeFile.text().into()
            }
        }
        DisplayKind::Image => I18nKey::CardTypeImage.text().into(),
        DisplayKind::PlainText => I18nKey::CardTypeText.text().into(),
    }
}

/// Per-item derivations shared by every helper in the card render path.
///
/// A card used to re-deserialize `rich_data` (and `file_data`) once per helper
/// that needed the parsed payload. The facts are built once per content
/// revision and reused across frames; the rich preview is parsed lazily on the
/// first card that needs it.
struct CardFacts {
    rich: RichData,
    kind: DisplayKind,
    has_qr: bool,
    file_data: Option<FileData>,
    /// Icon/thumbnail paths resolved once per facts revision instead of
    /// `stat`-ing every file on every frame. The cache is cleared when the
    /// list items are replaced and when a background asset-ready flag fires
    /// (favicon / file icon / thumbnail), so newly published files show up.
    source_icon_path: OnceCell<Option<std::path::PathBuf>>,
    link_favicon_path: Option<std::path::PathBuf>,
    file_icon_paths: Vec<Option<std::path::PathBuf>>,
    image_preview_path: Option<std::path::PathBuf>,
    /// Pre-formatted animation ids: building them in render allocated a new
    /// `String`/`SharedString` per card per frame (toolbar reveal every card,
    /// transfer/upload spinners on transfer cards).
    toolbar_transition_id: SharedString,
    download_spinner_id: SharedString,
    upload_spinner_id: SharedString,
    /// File name shown by the image placeholder; deriving it from
    /// `image_path`/`full_text` on every frame copied the whole path.
    image_name: SharedString,
    preview: OnceCell<RichPreview>,
}

impl CardFacts {
    fn new(item: &ClipboardItem) -> Self {
        let rich = RichData::from_json(&item.rich_data);
        let kind = item.display_kind_with_rich(&rich);
        let has_qr = item.content_type == ContentType::Image && rich.qr_text.is_some();
        let file_data = (item.content_type == ContentType::File || item.meta_type == "transfer")
            .then(|| FileData::from_json(&item.file_data));
        let link_favicon_path = if kind == DisplayKind::Link {
            let domain = url_domain(&item.full_text);
            if domain.is_empty() {
                None
            } else {
                clippi_core::services::favicon::favicon_cache_path(&domain)
                    .map(std::path::PathBuf::from)
            }
        } else {
            None
        };
        let file_icon_paths = if item.content_type == ContentType::File {
            file_data
                .as_ref()
                .map(|data| {
                    data.files
                        .iter()
                        .map(|file| cached_file_icon_path(&file.path, file.is_dir))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let image_preview_path =
            if item.content_type == ContentType::Image && rich.remote_host.is_none() {
                image_preview_path(item)
            } else {
                None
            };
        Self {
            rich,
            kind,
            has_qr,
            file_data,
            source_icon_path: OnceCell::new(),
            link_favicon_path,
            file_icon_paths,
            image_preview_path,
            toolbar_transition_id: format!("card-toolbar-{}", item.id).into(),
            download_spinner_id: format!("transfer-download-spinner-{}", item.id).into(),
            upload_spinner_id: format!("transfer-upload-spinner-{}", item.id).into(),
            image_name: image_display_name(item).into(),
            preview: OnceCell::new(),
        }
    }
}

/// Cheap fingerprint for a payload string: its length plus at most three
/// 64-byte samples. A card's payload can be megabytes of HTML; hashing all of
/// it on every frame made frame cost grow with clipboard payload size.
fn sampled_fingerprint(text: &str) -> u64 {
    const SAMPLE: usize = 64;
    let bytes = text.as_bytes();
    let mut hasher = DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    if bytes.len() <= SAMPLE * 3 {
        bytes.hash(&mut hasher);
    } else {
        bytes[..SAMPLE].hash(&mut hasher);
        let mid = bytes.len() / 2;
        bytes[mid - SAMPLE / 2..mid + SAMPLE / 2].hash(&mut hasher);
        bytes[bytes.len() - SAMPLE..].hash(&mut hasher);
    }
    hasher.finish()
}

/// Identity of one cached card derivation. `updated_at` and usage counts are
/// left out on purpose: using an entry bumps them without changing content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CardFactsKey {
    id: i64,
    content_hash: u64,
    content_kind: u8,
    payload: u64,
    asset_epoch: u64,
}

fn content_kind(content_type: ContentType) -> u8 {
    match content_type {
        ContentType::PlainText => 0,
        ContentType::RichText => 1,
        ContentType::Image => 2,
        ContentType::File => 3,
    }
}

fn card_facts_key(item: &ClipboardItem, asset_epoch: u64) -> CardFactsKey {
    let mut payload = DefaultHasher::new();
    item.meta_type.hash(&mut payload);
    item.image_path.hash(&mut payload);
    sampled_fingerprint(&item.full_text).hash(&mut payload);
    sampled_fingerprint(&item.rich_data).hash(&mut payload);
    sampled_fingerprint(&item.file_data).hash(&mut payload);
    CardFactsKey {
        id: item.id,
        content_hash: item.content_hash,
        content_kind: content_kind(item.content_type),
        payload: payload.finish(),
        asset_epoch,
    }
}

/// A page of rows plus the largest window should keep every visible card's
/// facts resident without thrashing. Bound memory when pages turn over.
const CARD_FACTS_CACHE_CAPACITY: usize = 512;

/// Background resource revisions (favicon / file icon / thumbnail). A change
/// makes old facts unreachable without wiping the cache on ordinary list
/// refreshes, which used to force every unchanged card to reparse its payload.
static ASSET_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Cache telemetry for the opt-in frame trace and tests.
static CARD_FACTS_HITS: AtomicU64 = AtomicU64::new(0);
static CARD_FACTS_MISSES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static CARD_FACTS_CACHE: RefCell<HashMap<CardFactsKey, Rc<CardFacts>>> =
        RefCell::new(HashMap::new());
}

/// Drop every cached card derivation. Called when the list is released (window
/// hidden) so clipboard payloads are not retained off-screen.
pub(crate) fn clear_card_facts_cache() {
    CARD_FACTS_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// A background asset became available: bump the epoch and drop stale entries.
pub(crate) fn invalidate_card_facts_cache() {
    ASSET_EPOCH.fetch_add(1, Ordering::AcqRel);
    clear_card_facts_cache();
}

/// `(hits, misses)` accumulated since the last call.
pub(crate) fn take_card_facts_counters() -> (u64, u64) {
    (
        CARD_FACTS_HITS.swap(0, Ordering::Relaxed),
        CARD_FACTS_MISSES.swap(0, Ordering::Relaxed),
    )
}

/// Background file-icon work finished; the window manager poll loop turns
/// this into a repaint + cache refresh so the icon appears without a reload.
static ICON_CACHE_READY: AtomicBool = AtomicBool::new(false);

pub(crate) fn take_icon_cache_ready() -> bool {
    ICON_CACHE_READY.swap(false, Ordering::AcqRel)
}

fn cached_card_facts(item: &ClipboardItem) -> Rc<CardFacts> {
    let key = card_facts_key(item, ASSET_EPOCH.load(Ordering::Acquire));
    if let Some(hit) = CARD_FACTS_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        CARD_FACTS_HITS.fetch_add(1, Ordering::Relaxed);
        return hit;
    }
    CARD_FACTS_MISSES.fetch_add(1, Ordering::Relaxed);
    let facts = Rc::new(CardFacts::new(item));
    CARD_FACTS_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= CARD_FACTS_CACHE_CAPACITY {
            let epoch = key.asset_epoch;
            cache.retain(|cached, _| cached.asset_epoch == epoch);
            if cache.len() >= CARD_FACTS_CACHE_CAPACITY {
                cache.clear();
            }
        }
        cache.insert(key, facts.clone());
    });
    facts
}

#[cfg(test)]
mod card_facts_tests {
    use super::{
        cached_card_facts, card_facts_key, invalidate_card_facts_cache, sampled_fingerprint,
        ASSET_EPOCH,
    };
    use clippi_core::core::types::{ClipboardItem, ContentType, DisplayKind, RichData};
    use std::rc::Rc;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;

    /// The cache and its asset epoch are process-global; serialize the tests
    /// so an epoch bump in one case cannot invalidate another case mid-check.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn serialize() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn rich_item(id: i64, html: &str) -> ClipboardItem {
        let rich = RichData {
            html: Some(html.to_string()),
            ..Default::default()
        };
        ClipboardItem::new_text(id, "fallback", ContentType::RichText, None, Some(&rich))
    }

    #[test]
    fn cached_facts_reuse_content_and_refresh_when_content_changes() {
        let _guard = serialize();
        let mut item = rich_item(91_001, "<p>alpha</p>");
        let first = cached_card_facts(&item);
        assert_eq!(first.kind, DisplayKind::Html);

        // A usage touch bumps updated_at without changing anything the card
        // derives from the payload, so the cached facts stay valid.
        item.updated_at += chrono::Duration::seconds(30);
        let same_content = cached_card_facts(&item);
        assert!(
            Rc::ptr_eq(&first, &same_content),
            "touch-only updates must reuse parsed facts"
        );

        // Rewritten content must not reuse the old parse.
        item.rich_data = RichData {
            html: Some("<p>beta</p>".to_string()),
            ..Default::default()
        }
        .to_json();
        item.full_text = "beta".to_string();
        let changed = cached_card_facts(&item);
        assert!(!Rc::ptr_eq(&first, &changed));
        assert_eq!(changed.kind, DisplayKind::Html);
    }

    #[test]
    fn asset_epoch_change_invalidates_cached_paths() {
        let _guard = serialize();
        let item = rich_item(91_002, "<p>asset</p>");
        let before = cached_card_facts(&item);
        let epoch = ASSET_EPOCH.load(Ordering::Acquire);
        invalidate_card_facts_cache();
        let after = cached_card_facts(&item);
        assert!(
            !Rc::ptr_eq(&before, &after),
            "an asset-ready event must force icon/thumbnail paths to re-resolve"
        );
        assert!(ASSET_EPOCH.load(Ordering::Acquire) > epoch);
    }

    #[test]
    fn facts_key_is_bounded_and_content_sensitive() {
        let _guard = serialize();
        let mut item = rich_item(91_003, &"a".repeat(1_800_000));
        let epoch = ASSET_EPOCH.load(Ordering::Acquire);
        let key = card_facts_key(&item, epoch);
        item.updated_at += chrono::Duration::seconds(10);
        assert_eq!(key, card_facts_key(&item, epoch));

        // Same-length edit in the middle: the sampled fingerprint still sees
        // it, so stale facts are never served after a rewrite.
        let mut edited = rich_item(
            91_003,
            &format!("{}b{}", "a".repeat(899_999), "a".repeat(900_000)),
        );
        edited.updated_at = item.updated_at;
        assert_ne!(key, card_facts_key(&edited, epoch));
        assert_ne!(key, card_facts_key(&item, epoch + 1));
    }

    #[test]
    fn sampled_fingerprint_reads_only_edges_of_large_payloads() {
        let _guard = serialize();
        let large = "x".repeat(1_800_000);
        let small = "x".repeat(1_000);
        assert_ne!(sampled_fingerprint(&large), sampled_fingerprint(&small));
        assert_eq!(sampled_fingerprint(&large), sampled_fingerprint(&large));
    }

    /// Local microbenchmark (ignored by CI): compare the old per-render
    /// full-payload key hash with the bounded key on a 1.8 MB rich payload.
    #[test]
    #[ignore = "local microbenchmark; run with --ignored --nocapture"]
    fn facts_key_avoids_hashing_large_payloads() {
        use super::card_facts_key as new_key;
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        use std::time::Instant;

        let _guard = serialize();
        let item = rich_item(91_010, &format!("<p>{}</p>", "x".repeat(1_800_000)));
        let epoch = ASSET_EPOCH.load(Ordering::Acquire);
        let old = |item: &ClipboardItem| {
            let mut hasher = DefaultHasher::new();
            item.id.hash(&mut hasher);
            item.content_hash.hash(&mut hasher);
            item.meta_type.hash(&mut hasher);
            item.full_text.hash(&mut hasher);
            item.rich_data.hash(&mut hasher);
            item.file_data.hash(&mut hasher);
            item.image_path.hash(&mut hasher);
            hasher.finish()
        };
        let iterations = 200;
        let start = Instant::now();
        let mut sink = 0u64;
        for _ in 0..iterations {
            sink = sink.wrapping_add(old(&item));
        }
        let old_elapsed = start.elapsed();
        let start = Instant::now();
        for _ in 0..iterations {
            sink = sink.wrapping_add(new_key(&item, epoch).payload);
        }
        let new_elapsed = start.elapsed();
        assert!(sink != 0);
        let ratio = old_elapsed.as_secs_f64() / new_elapsed.as_secs_f64().max(1e-9);
        eprintln!(
            "old={old_elapsed:?} new={new_elapsed:?} speedup={ratio:.1}x ({iterations} iterations, 1.8 MB payload)"
        );
        assert!(new_elapsed < old_elapsed);
    }
}

/// Label shown on foreign-platform path items (e.g. "Mac" on Windows).
#[cfg(target_os = "windows")]
fn foreign_path_label() -> String {
    "Mac".to_string()
}
#[cfg(target_os = "macos")]
fn foreign_path_label() -> String {
    "Windows".to_string()
}
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn foreign_path_label() -> String {
    I18nKey::CardCrossPlatform.text().to_string()
}

fn color_from_hex(hex: &str, fallback: Rgba) -> Rgba {
    parse_hex_color(hex)
        .map(|(r, g, b)| rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32))
        .unwrap_or(fallback)
}

/// Split a filename into stem and extension using OS path parsing.
/// Handles multi-dot names correctly: "archive.tar.gz" → ("archive.tar", ".gz")
fn split_name_ext(filename: &str) -> (String, String) {
    use std::path::Path;
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let ext_with_dot = if ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ext)
    };
    (stem.to_string(), ext_with_dot)
}

/// Ceiling of `remaining` measured in whole days, used by the transfer
/// remaining-time pill. Computed on milliseconds so sub-hour remainders can
/// never collapse a day boundary: 24h + 1s → 2 days, 48h + 30m → 3 days.
fn remaining_days_ceil(remaining: chrono::Duration) -> u32 {
    ((remaining.num_milliseconds() + 86_399_999) / 86_400_000) as u32
}

/// One highlight segment of a file name: `(text, highlighted)`.
type NameSegment = (String, bool);

/// Split a file name's keyword matches across the stem/extension byte
/// boundary, so each part can keep its own base color while the highlight
/// ranges are computed against the *full* name — the same string the list
/// filter matches. Returns `(stem_segments, extension_segments)`.
fn file_name_segments(
    name: &str,
    stem_len: usize,
    terms: &[String],
) -> (Vec<NameSegment>, Vec<NameSegment>) {
    let mut stem: Vec<NameSegment> = Vec::new();
    let mut ext: Vec<NameSegment> = Vec::new();
    let mut cursor = 0usize;
    for (start, end) in clippi_core::core::search::match_ranges(name, terms) {
        // Plain gap before this match, split at the boundary.
        let gap_stem_end = start.min(stem_len);
        if gap_stem_end > cursor {
            stem.push((name[cursor..gap_stem_end].to_string(), false));
        }
        if start > stem_len {
            let gap_ext_start = stem_len.max(cursor);
            if gap_ext_start < start {
                ext.push((name[gap_ext_start..start].to_string(), false));
            }
        }
        // The highlighted range itself, split at the boundary.
        if start < stem_len {
            stem.push((name[start..end.min(stem_len)].to_string(), true));
        }
        if end > stem_len {
            ext.push((name[stem_len.max(start)..end].to_string(), true));
        }
        cursor = end;
    }
    // Trailing plain text.
    if cursor < stem_len {
        stem.push((name[cursor..stem_len].to_string(), false));
    }
    if name.len() > stem_len && cursor < name.len() {
        ext.push((name[stem_len.max(cursor)..name.len()].to_string(), false));
    }
    if stem.is_empty() {
        stem.push((name[..stem_len.min(name.len())].to_string(), false));
    }
    (stem, ext)
}

/// Render a file name (stem + extension) with keyword highlights computed
/// against the full name, then split at the stem/extension boundary so each
/// part keeps its base color. Segments render inside a horizontal flex row to
/// guarantee a single line; falls back to plain text when no terms match.
fn file_name_highlighted(
    name: &str,
    stem_len: usize,
    stem_color: Rgba,
    ext_color: Rgba,
    terms: &[String],
    highlight_bg: Rgba,
    highlight_text: Rgba,
) -> (AnyElement, AnyElement) {
    let (stem, ext) = file_name_segments(name, stem_len, terms);
    let render = |segments: Vec<NameSegment>, color: Rgba, nowrap: bool| -> AnyElement {
        let mut el = div().flex().flex_row().text_size(sc(10.)).text_color(color);
        if nowrap {
            el = el.whitespace_nowrap().overflow_hidden();
        }
        el.children(segments.into_iter().map(|(text, highlighted)| {
            let mut segment_el = div().child(text);
            if highlighted {
                segment_el = segment_el.text_color(highlight_text).text_bg(highlight_bg);
            }
            segment_el
        }))
        .into_any_element()
    };
    (
        render(stem, stem_color, true),
        render(ext, ext_color, false),
    )
}

fn swatch_color(text: &str, fallback: Rgba) -> Rgba {
    detect_color(text)
        .map(|color| rgb(((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32))
        .unwrap_or(fallback)
}

fn source_icon_path(item: &ClipboardItem) -> Option<std::path::PathBuf> {
    clippi_core::core::paths::cache_app_icon(&item.source_app_name, &item.source_app_icon)
}

/// Thumbnail path for an image item, falling back to async thumbnail
/// generation (returns `None` until the thumbnail is ready).
///
/// Shared by the main list and Quick Paste so both views use the same
/// 310px thumbnail strategy instead of loading full-size originals.
pub(crate) fn image_preview_path(item: &ClipboardItem) -> Option<std::path::PathBuf> {
    if let Some(thumb) = clippi_core::platform::clipboard::image_thumbnail_path(item.content_hash) {
        return Some(thumb);
    }
    if !item.image_path.is_empty() {
        clippi_core::platform::clipboard::ensure_thumbnail_for_image(
            &item.image_path,
            item.content_hash,
        );
    }
    None
}

fn image_display_name(item: &ClipboardItem) -> String {
    std::path::Path::new(&item.image_path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .or_else(|| {
            std::path::Path::new(&item.full_text)
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
        })
        .unwrap_or(clippi_core::core::i18n_keys::I18nKey::FilterImageLabel.text())
        .to_string()
}

fn render_path_like_preview(
    name: String,
    full_path: String,
    label_color: Rgba,
    subtitle_color: Rgba,
    search_terms: &[String],
    highlight_bg: Rgba,
    highlight_text: Rgba,
) -> Div {
    let preview = div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(sc(4.))
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .text_size(sc(13.))
                .line_height(sc(16.))
                .font_weight(FontWeight::BOLD)
                .text_color(label_color)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(search_highlight::render_highlighted_inline(
                    name,
                    search_terms,
                    label_color,
                    highlight_bg,
                    highlight_text,
                    13.0,
                    Some(FontWeight::BOLD),
                )),
        );

    if full_path.is_empty() {
        preview
    } else {
        preview.child(
            div()
                .w_full()
                .text_size(sc(12.))
                .line_height(sc(14.))
                .text_color(subtitle_color)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(search_highlight::render_highlighted_auxiliary_inline(
                    full_path,
                    search_terms,
                    subtitle_color,
                    highlight_bg,
                    highlight_text,
                    11.0,
                )),
        )
    }
}

fn image_path_is_cache_path(image_path: &str) -> bool {
    !image_path.is_empty()
        && std::path::Path::new(image_path).starts_with(clippi_core::core::paths::images_dir())
}

/// Missing images imported from sync have no local source-app metadata and may
/// still be downloaded by a later sync pass. A locally captured image keeps
/// its source metadata, so a missing managed cache file is genuinely stale.
fn image_is_waiting_for_sync(item: &ClipboardItem) -> bool {
    image_path_is_cache_path(&item.image_path)
        && item.source_app_name.is_empty()
        && item.source_app_icon.is_empty()
}

/// Get a cached file system icon for a given file path.
/// Icons are cached by extension (or "folder" for dirs) in `images_dir()/file_icons/`.
/// Check if a favicon is cached for a URL's domain.
/// Only checks the local cache — no network fetch during rendering.
/// Format a file size in bytes to a human-readable string.
pub(crate) fn format_file_size(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Display label for non-default paste formats attached to a custom hotkey.
/// Uses `DefaultHasher` with fixed keys — deterministic within the same
/// binary, sufficient for a persistent on-disk cache.
fn parse_hotkey_paste_format(format: &str) -> Option<HotkeyPasteFormat> {
    if format.is_empty() {
        return Some(HotkeyPasteFormat::Default);
    }
    serde_json::from_str(format).ok().or(match format {
        "Default" => Some(HotkeyPasteFormat::Default),
        "PlainText" => Some(HotkeyPasteFormat::PlainText),
        "ImageBitmap" => Some(HotkeyPasteFormat::ImageBitmap),
        "ImagePath" => Some(HotkeyPasteFormat::ImagePath),
        "OcrText" => Some(HotkeyPasteFormat::OcrText),
        "FilePath" => Some(HotkeyPasteFormat::FilePath),
        "Rgb" => Some(HotkeyPasteFormat::Rgb),
        "Hex" => Some(HotkeyPasteFormat::Hex),
        _ => None,
    })
}

fn hotkey_paste_format_label(format: HotkeyPasteFormat) -> SharedString {
    match format {
        HotkeyPasteFormat::Default => I18nKey::HotkeyFormatDefault.text().into(),
        HotkeyPasteFormat::PlainText => I18nKey::HotkeyFormatPlainText.text().into(),
        HotkeyPasteFormat::ImageBitmap => I18nKey::HotkeyFormatBitmap.text().into(),
        HotkeyPasteFormat::ImagePath => I18nKey::HotkeyFormatImagePath.text().into(),
        HotkeyPasteFormat::OcrText => I18nKey::HotkeyFormatOcr.text().into(),
        HotkeyPasteFormat::FilePath => I18nKey::HotkeyFormatFilePath.text().into(),
        HotkeyPasteFormat::Rgb => I18nKey::HotkeyFormatRgb.text().into(),
        HotkeyPasteFormat::Hex => I18nKey::HotkeyFormatHex.text().into(),
    }
}

fn hotkey_paste_formats_for_item(item: &ClipboardItem) -> Vec<HotkeyPasteFormat> {
    let mut formats = vec![HotkeyPasteFormat::Default];

    match item.content_type {
        ContentType::Image => {
            formats.push(HotkeyPasteFormat::ImageBitmap);
            formats.push(HotkeyPasteFormat::ImagePath);
            if !item.image_path.is_empty() {
                formats.push(HotkeyPasteFormat::OcrText);
            }
        }
        ContentType::File => {
            formats.push(HotkeyPasteFormat::FilePath);
        }
        ContentType::PlainText | ContentType::RichText => {
            if item.meta_type == "color" {
                formats.push(HotkeyPasteFormat::Rgb);
                formats.push(HotkeyPasteFormat::Hex);
            } else if matches!(
                item.display_kind(),
                DisplayKind::Html | DisplayKind::Markdown | DisplayKind::Rtf
            ) {
                formats.push(HotkeyPasteFormat::PlainText);
            }
        }
    }

    formats
}

fn normalized_hotkey_paste_format(format: &str, item: &ClipboardItem) -> HotkeyPasteFormat {
    let selected = parse_hotkey_paste_format(format).unwrap_or_default();
    if hotkey_paste_formats_for_item(item).contains(&selected) {
        selected
    } else {
        HotkeyPasteFormat::Default
    }
}

/// Produce a stable hex hash of a file path for per-file icon cache keys.
fn hash_file_path(path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(crate) fn cached_file_icon_path(file_path: &str, is_dir: bool) -> Option<std::path::PathBuf> {
    use std::path::Path;

    // Determine the cache key.
    let ext_lower = Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_else(|| "file".to_string());

    // Per-file cache for extensions that carry unique embedded icons.
    // Do not probe source path existence here: copied paths can point to
    // network/removable volumes, and synchronous metadata checks in render
    // can stall the UI. The background job falls back to a generic icon if
    // the actual file icon cannot be read.
    let (cache_key, use_actual_icon) =
        if clippi_core::platform::source::extension_has_embedded_icon(&ext_lower) {
            let path_hash = hash_file_path(file_path);
            (format!("{ext_lower}_{path_hash}"), true)
        } else if is_dir {
            ("folder".to_string(), false)
        } else {
            (ext_lower, false)
        };

    // File icon directory is pre-created at startup — no fs ops in render.
    let icon_path = clippi_core::core::paths::images_dir()
        .join("file_icons")
        .join(format!("{cache_key}.png"));

    if !icon_path.exists() {
        let job_key = format!("file:{cache_key}");
        if !try_start_icon_cache_job(&job_key) {
            return None;
        }
        // Cache miss: heavy Win32 SHGetFileInfoW → spawn to background,
        // skip icon this frame. Next render hits the cache.
        let fp = file_path.to_string();
        let p = icon_path.clone();
        let finish_key = job_key.clone();
        std::thread::spawn(move || {
            // Prefer the actual embedded icon when the file type warrants
            // per-file caching; fall back to the extension-based icon if
            // the file was deleted between the exists() check and now.
            let icon_base64 = if use_actual_icon {
                clippi_core::platform::source::get_actual_file_icon_base64(&fp)
                    .or_else(|| clippi_core::platform::source::get_file_icon_base64(&fp, is_dir))
            } else {
                clippi_core::platform::source::get_file_icon_base64(&fp, is_dir)
            };

            if let Some(icon_base64) = icon_base64 {
                if let Ok(png) = base64::engine::general_purpose::STANDARD.decode(&icon_base64) {
                    let _ = std::fs::write(&p, png);
                }
            }
            finish_icon_cache_job(&finish_key);
            ICON_CACHE_READY.store(true, Ordering::Release);
        });
        return None;
    }
    Some(icon_path)
}

enum RichPreview {
    StyledHtml {
        lines: Vec<Vec<StyledHtmlSpan>>,
        visible_text: String,
    },
    Html(String),
    Markdown(String),
    Plain(String),
}

fn build_rich_preview(item: &ClipboardItem, kind: DisplayKind, rich: &RichData) -> RichPreview {
    match kind {
        DisplayKind::Html => {
            let raw_html = rich.html.clone().unwrap_or_else(|| item.full_text.clone());
            // The full entry parses the *raw* document (including `<head>` /
            // `<style>`); normalization is used only for `visible_text` and
            // the `TextView::html` fallback.
            let normalized = rich_preview::normalize_clipboard_html_for_render(&raw_html);
            let visible_text = html_text::visible_text(&normalized);
            // Defensive fallback chain (HTML → RTF → plain text): when the HTML
            // fragment carries no visible text (empty fragment, metadata-only
            // body, unparseable markup), try the same item's RTF payload before
            // giving up on the reliable plain-text copy.
            if visible_text.is_empty() {
                return rtf_fallback_preview(rich, item);
            }
            if let Some(lines) = rich_preview::parse_styled_html_lines_full(&raw_html) {
                return RichPreview::StyledHtml {
                    lines,
                    visible_text,
                };
            }
            RichPreview::Html(rich_preview::strip_html_links(&normalized))
        }
        DisplayKind::Markdown => {
            RichPreview::Markdown(rich_preview::strip_markdown_links(&item.full_text))
        }
        DisplayKind::Rtf => rtf_fallback_preview(rich, item),
        _ => RichPreview::Plain(item.full_text.clone()),
    }
}

/// Uncached preview used by tests; card rendering goes through [`CardFacts`].
#[cfg(test)]
fn rich_preview(item: &ClipboardItem) -> RichPreview {
    let rich = RichData::from_json(&item.rich_data);
    let kind = item.display_kind_with_rich(&rich);
    build_rich_preview(item, kind, &rich)
}

/// Preview for a rich item whose formatted payload carries no renderable HTML:
/// decode the RTF payload, falling back to the captured plain text when the RTF
/// is absent or carries no readable content.
///
/// RTF is the richer representation, so it wins for an RTF entry (symmetrically
/// with HTML); the plain text (`CF_UNICODETEXT`) is authoritative only when the
/// decoder has nothing to work with. Decoding must resolve the document's code
/// page — see `core::rtf_text` and issue #114.
fn rtf_fallback_preview(rich: &RichData, item: &ClipboardItem) -> RichPreview {
    if let Some(rtf) = rich.rtf.as_deref().filter(|rtf| !rtf.trim().is_empty()) {
        let plain = rtf_text::rtf_to_plain_text(rtf);
        if !plain.is_empty() {
            // Decoding removes RTF formatting; the result is literal text.
            // Markdown would interpret code such as <imgbtn ... /> as HTML
            // and hide it (issue #120).
            return RichPreview::Plain(plain);
        }
    }
    RichPreview::Plain(item.full_text.clone())
}

/// 纯文本内容预览使用的文本：关闭内容样式还原后卡片上显示的字符串。
///
/// HTML 取可见文本（原始标记对用户不可读）；链接与隐私类型沿用设置里的
/// 遮罩规则，关掉样式不代表把敏感内容明文铺到卡片上；其余类型直接使用
/// 条目原文。
fn plain_preview_text(
    item: &ClipboardItem,
    kind: DisplayKind,
    rich: &RichData,
    privacy_types: &[String],
) -> String {
    match kind {
        DisplayKind::Html => {
            let raw_html = rich.html.clone().unwrap_or_else(|| item.full_text.clone());
            let normalized = rich_preview::normalize_clipboard_html_for_render(&raw_html);
            let visible_text = html_text::visible_text(&normalized);
            if visible_text.is_empty() {
                item.full_text.clone()
            } else {
                visible_text
            }
        }
        DisplayKind::Link => clippi_core::core::secret::sensitive_preview_to_text_with_types(
            &item.full_text,
            "link",
            privacy_types,
        ),
        DisplayKind::Email | DisplayKind::Phone | DisplayKind::Secret => {
            clippi_core::core::secret::sensitive_preview_to_text_with_types(
                &item.full_text,
                &item.meta_type,
                privacy_types,
            )
        }
        _ => item.full_text.clone(),
    }
}

#[cfg(test)]
mod plain_preview_tests {
    use super::plain_preview_text;
    use clippi_core::core::settings::default_privacy_types;
    use clippi_core::core::types::{ClipboardItem, ContentType, RichData};

    fn make_item(text: &str, content_type: ContentType, meta_type: &str) -> ClipboardItem {
        let mut item = ClipboardItem::new_text(1, text, content_type, None, None);
        item.meta_type = meta_type.to_string();
        item
    }

    fn preview_text(item: &ClipboardItem) -> String {
        let rich = RichData::from_json(&item.rich_data);
        let kind = item.display_kind_with_rich(&rich);
        plain_preview_text(item, kind, &rich, &default_privacy_types())
    }

    #[test]
    fn html_items_show_visible_text_without_markup() {
        let rich = RichData {
            html: Some("<p>Hello <b>world</b></p>".to_string()),
            ..RichData::default()
        };
        let item =
            ClipboardItem::new_text(1, "Hello world", ContentType::RichText, None, Some(&rich));
        let text = preview_text(&item);
        assert!(text.contains("Hello world"), "{text}");
        assert!(!text.contains('<'), "{text}");
    }

    #[test]
    fn plain_text_items_keep_the_raw_text() {
        let raw = "  line one\n\tline two  ";
        let item = make_item(raw, ContentType::PlainText, "");
        assert_eq!(preview_text(&item), raw);
    }

    #[test]
    fn markdown_items_keep_markup_verbatim() {
        let raw = "# Title\n**bold** and [link](https://example.com)";
        let item = make_item(raw, ContentType::PlainText, "markdown");
        assert_eq!(preview_text(&item), raw);
    }

    #[test]
    fn sensitive_items_stay_masked() {
        let raw = "password: super-secret-value";
        let item = make_item(raw, ContentType::PlainText, "secret");
        let text = preview_text(&item);
        assert_ne!(text, raw);
        assert!(!text.contains("super-secret-value"), "{text}");
    }
}

fn card_content_matches_search(
    item: &ClipboardItem,
    kind: DisplayKind,
    rich: &RichData,
    terms: &[String],
) -> bool {
    if terms.is_empty() {
        return false;
    }

    let full_text_matches = if matches!(kind, DisplayKind::Html) {
        clippi_core::core::search::contains_match(&html_text::visible_text(&item.full_text), terms)
    } else {
        clippi_core::core::search::contains_match(&item.full_text, terms)
    };
    if full_text_matches {
        return true;
    }

    if let Some(html) = rich.html.as_deref() {
        let html = rich_preview::normalize_clipboard_html_for_render(html);
        if clippi_core::core::search::contains_match(&html_text::visible_text(&html), terms) {
            return true;
        }
    }

    let rich_text_matches = [
        rich.rtf.as_deref(),
        rich.ocr_text.as_deref(),
        rich.qr_text.as_deref(),
        rich.page_title.as_deref(),
    ]
    .into_iter()
    .flatten()
    .any(|text| clippi_core::core::search::contains_match(text, terms));
    rich_text_matches
}

/// Compute estimated card height for the virtual list, in real (zoomed) pixels.
/// The body returns design-unit buckets (68/96/128) for the *content* area;
/// the header row is added on top so the preview keeps its original height.
/// Multiplying by the live scale keeps the row budget proportional to the
/// uniformly-zoomed card contents, so larger fonts never clip.
pub fn estimate_card_height(item: &ClipboardItem, card_height_mode: &str) -> f32 {
    (base_card_height(item, card_height_mode) + CARD_HEADER_HEIGHT + CARD_HEADER_GAP) * scale()
}

fn base_card_height(item: &ClipboardItem, card_height_mode: &str) -> f32 {
    if card_height_mode == "auto" && !item.note.is_empty() {
        return 68.0;
    }
    if card_height_mode == "low" {
        return 68.0;
    }
    if card_height_mode == "high" {
        return 128.0;
    }
    if card_height_mode != "auto" {
        return 96.0;
    }
    let uses_compact_remote_preview = RichData::from_json(&item.rich_data).remote_host.is_some()
        && match item.content_type {
            ContentType::Image => true,
            ContentType::File => FileData::from_json(&item.file_data).files.len() == 1,
            _ => false,
        };
    if uses_compact_remote_preview {
        return 68.0;
    }
    match item.content_type {
        ContentType::Image => {
            if item.image_width > 0 && item.image_height > 0 {
                let ratio = item.image_height as f32 / item.image_width as f32 * 100.0;
                if ratio <= 50.0 {
                    68.0
                } else if ratio <= 80.0 {
                    96.0
                } else {
                    128.0
                }
            } else {
                96.0
            }
        }
        ContentType::File => {
            let count = item.full_text.lines().count().max(1);
            if count <= 2 {
                68.0
            } else if count <= 3 {
                96.0
            } else {
                128.0
            }
        }
        _ => {
            // Semantic single-value text cards are compact; check via display_kind.
            if matches!(
                item.display_kind(),
                DisplayKind::Email
                    | DisplayKind::Phone
                    | DisplayKind::Secret
                    | DisplayKind::Link
                    | DisplayKind::Path
            ) {
                return 68.0;
            }
            let len = item.full_text.chars().count();
            if len <= 150 {
                68.0
            } else if len <= 300 {
                96.0
            } else {
                128.0
            }
        }
    }
}

#[derive(IntoElement)]
pub struct ClipboardCard {
    item: Rc<ClipboardItem>,
    selected: bool,
    index: usize,
    selection_order: usize,
    on_click: Option<CardClickHandler>,
    is_hovered: bool,
    /// 本卡片的「更多」菜单正开着：此时鼠标不在卡片上，工具条仍要保持展开。
    toolbar_pinned: bool,
    toolbar_bounds: Option<ToolbarBounds>,
    selected_count: usize,
    can_merge_selection: bool,
    on_toolbar_action: Option<CardActionHandler>,
    /// 三点按钮：交给列表在点击位置弹出备注/标签菜单。
    on_toolbar_more: Option<CardMoreHandler>,
    on_double_click: Option<CardDoubleClickHandler>,
    /// 中键：交给列表执行配置的动作（无动作时不会挂这个回调）。
    on_middle_click: Option<CardMiddleClickHandler>,
    /// 按住左键移动：把指针位置交给列表判断是否开始拖出。
    on_drag_out: Option<CardDragHandler>,
    /// Whether this card is in note-editing mode (shows inline editor).
    editing: bool,
    /// Shared InputState from ClipboardListView (only Some when editing is true).
    note_input: Option<Entity<InputState>>,
    /// Called when note editing is committed (Enter / confirm button).
    on_commit_note: Option<CardWindowHandler>,
    /// Whether this card is in hotkey-recording mode.
    recording_hotkey: bool,
    /// Called when hotkey recording is committed.
    on_commit_hotkey: Option<CardWindowHandler>,
    /// Called when hotkey recording is cancelled.
    on_cancel_hotkey: Option<CardWindowHandler>,
    /// Paste format selected during recording.
    hotkey_paste_format: String,
    /// Called when the hotkey paste format is changed while recording.
    on_hotkey_format_change: Option<CardFormatHandler>,
    show_source_app: bool,
    detect_links: bool,
    show_original_on_hover: bool,
    privacy_types: Vec<String>,
    /// When true and a link item has a cached page title, show the title
    /// instead of the URL path in the card content area.
    show_page_title: bool,
    /// 纯文本内容预览：内容区不做富文本 / 链接 / 颜色等样式还原，
    /// 直接显示可读文本（图片、文件、颜色仍保留各自的类型预览）。
    plain_content_preview: bool,
    /// Whether the source file is queued for or currently being uploaded.
    source_is_uploading: bool,
    image_cache: Option<Entity<RetainAllImageCache>>,
    search_terms: Vec<String>,
}

impl ClipboardCard {
    pub fn new(item: Rc<ClipboardItem>, selected: bool, index: usize) -> Self {
        Self {
            item,
            selected,
            index,
            selection_order: 0,
            on_click: None,
            is_hovered: false,
            toolbar_pinned: false,
            toolbar_bounds: None,
            selected_count: 0,
            can_merge_selection: false,
            on_toolbar_action: None,
            on_toolbar_more: None,
            on_double_click: None,
            on_middle_click: None,
            on_drag_out: None,
            editing: false,
            note_input: None,
            on_commit_note: None,
            recording_hotkey: false,
            on_commit_hotkey: None,
            on_cancel_hotkey: None,
            hotkey_paste_format: String::new(),
            on_hotkey_format_change: None,
            show_source_app: false,
            detect_links: false,
            show_original_on_hover: false,
            privacy_types: clippi_core::core::settings::default_privacy_types(),
            show_page_title: false,
            plain_content_preview: false,
            source_is_uploading: false,
            image_cache: None,
            search_terms: Vec::new(),
        }
    }

    pub fn on_click(mut self, handler: CardClickHandler) -> Self {
        self.on_click = Some(handler);
        self
    }

    /// Share the measured toolbar hit area with the list's pointer resolver.
    pub fn toolbar_bounds(mut self, bounds: ToolbarBounds) -> Self {
        self.toolbar_bounds = Some(bounds);
        self
    }

    /// Set pointer hover independently of keyboard/multi-selection.
    pub fn hovered(mut self, hovered: bool) -> Self {
        self.is_hovered = hovered;
        self
    }

    pub fn selected_count(mut self, count: usize) -> Self {
        self.selected_count = count;
        self
    }

    pub fn can_merge_selection(mut self, value: bool) -> Self {
        self.can_merge_selection = value;
        self
    }

    /// Set the 1-based selection order for the badge (0 = hidden).
    pub fn selection_order(mut self, order: usize) -> Self {
        self.selection_order = order;
        self
    }

    pub fn on_toolbar_action(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toolbar_action = Some(Rc::new(handler));
        self
    }

    /// 本卡的「更多」菜单开着时保持工具条展开（菜单期间鼠标已不在卡上）。
    pub fn toolbar_pinned(mut self, pinned: bool) -> Self {
        self.toolbar_pinned = pinned;
        self
    }

    /// 弹出菜单按钮被点击：参数是按钮名（`more` / `clean`）与点击位置。
    pub fn on_toolbar_more(
        mut self,
        handler: impl Fn(&'static str, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toolbar_more = Some(Rc::new(handler));
        self
    }

    /// 中键动作（复制或粘贴）。只在「中键」配置了动作时才由列表挂上。
    pub fn on_middle_click(mut self, handler: CardMiddleClickHandler) -> Self {
        self.on_middle_click = Some(handler);
        self
    }

    /// 按住左键移动：由列表决定何时真正开始拖出。
    pub fn on_drag_out(mut self, handler: CardDragHandler) -> Self {
        self.on_drag_out = Some(handler);
        self
    }

    pub fn on_double_click(mut self, handler: CardDoubleClickHandler) -> Self {
        self.on_double_click = Some(handler);
        self
    }

    /// Set whether this card is in note-editing mode.
    pub fn editing(mut self, editing: bool) -> Self {
        self.editing = editing;
        self
    }

    /// Set the shared InputState for inline note editing.
    pub fn note_input(mut self, input: Entity<InputState>) -> Self {
        self.note_input = Some(input);
        self
    }

    /// Called when note is committed (Enter / confirm button).
    pub fn on_commit_note(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_commit_note = Some(Rc::new(handler));
        self
    }

    pub fn recording_hotkey(mut self, recording: bool) -> Self {
        self.recording_hotkey = recording;
        self
    }

    pub fn hotkey_paste_format(mut self, format: String) -> Self {
        self.hotkey_paste_format = format;
        self
    }

    pub fn on_hotkey_format_change(
        mut self,
        handler: impl Fn(HotkeyPasteFormat, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hotkey_format_change = Some(Rc::new(handler));
        self
    }

    pub fn on_commit_hotkey(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_commit_hotkey = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel_hotkey(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel_hotkey = Some(Rc::new(handler));
        self
    }

    pub fn detect_links(mut self, value: bool) -> Self {
        self.detect_links = value;
        self
    }

    pub fn show_source_app(mut self, value: bool) -> Self {
        self.show_source_app = value;
        self
    }

    pub fn privacy_types(mut self, types: Vec<String>) -> Self {
        self.privacy_types = types;
        self
    }

    pub fn show_original_on_hover(mut self, value: bool) -> Self {
        self.show_original_on_hover = value;
        self
    }

    pub fn show_page_title(mut self, value: bool) -> Self {
        self.show_page_title = value;
        self
    }

    pub fn plain_content_preview(mut self, value: bool) -> Self {
        self.plain_content_preview = value;
        self
    }

    pub fn source_is_uploading(mut self, value: bool) -> Self {
        self.source_is_uploading = value;
        self
    }

    pub fn image_cache(mut self, cache: Entity<RetainAllImageCache>) -> Self {
        self.image_cache = Some(cache);
        self
    }

    pub fn search_terms(mut self, terms: Vec<String>) -> Self {
        self.search_terms = terms;
        self
    }
}

impl RenderOnce for ClipboardCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        crate::ui::frame_trace::record_card_render();
        let Self {
            item,
            selected,
            index,
            selection_order,
            on_click,
            is_hovered,
            toolbar_pinned,
            toolbar_bounds,
            selected_count,
            can_merge_selection,
            on_toolbar_action,
            on_toolbar_more,
            on_double_click,
            on_middle_click,
            on_drag_out,
            editing,
            note_input,
            on_commit_note,
            show_source_app,
            detect_links,
            show_original_on_hover,
            privacy_types,
            show_page_title,
            plain_content_preview,
            source_is_uploading,
            image_cache,
            search_terms,
            recording_hotkey,
            on_commit_hotkey: _on_commit_hotkey,
            on_cancel_hotkey: _on_cancel_hotkey,
            hotkey_paste_format,
            on_hotkey_format_change,
        } = self;

        // 取色统一走 `Palette`；卡片内部大量辅助函数与 `TextView` 样式仍以
        // `Rgba` 为接口，这里转一次，下游保持原样。
        let p = Palette::current(cx);
        let surface: Rgba = p.layer.into();
        let accent: Rgba = p.accent.into();
        let on_accent: Rgba = p.on_accent.into();
        let ok: Rgba = p.ok.into();
        let fav_color: Rgba = p.fav.into();
        let tag_bg: Rgba = p.tag_bg.into();
        let text_1: Rgba = p.ink.into();
        let text_2: Rgba = p.ink_2.into();
        let text_3: Rgba = p.ink_3.into();
        let danger: Rgba = p.danger.into();
        let path_warn: Rgba = p.warn.into();
        let pin: Rgba = p.pin.into();
        let media_scrim: Rgba = p.media_scrim.into();
        let media_scrim_hover: Rgba = p.media_scrim_hover.into();
        let is_dark = p.dark;
        let pill_bg: Rgba = p.card_layer_strong.into();
        let pill_border: Rgba = p.stroke_strong.into();
        let color_border: Rgba = p.stroke_strong.into();
        let subtle_row_bg: Rgba = p.card_control.into();
        let hover_bg: Rgba = p.hover.into();
        let highlight_bg: Rgba = p.highlight().into();
        let highlight_text: Rgba = p.on_highlight().into();
        let time_str = format_card_time(&item.updated_at);
        let is_fav = item.is_favorite;
        // 置顶是列表里最容易被忽略的状态：卡片上常驻「图钉 + 左侧色条」，
        // 不能只靠悬停工具条里那颗会变色的按钮表达。
        let item_pinned = item.pinned;
        let content_type = item.content_type;
        let note = item.note.clone();
        let full_text = &item.full_text; // borrowed — only cloned in the branches that own it
        let img_w = item.image_width;
        let img_h = item.image_height;
        let facts = cached_card_facts(&item);
        let rich_data = &facts.rich;
        let kind = facts.kind;
        let has_qr = facts.has_qr;
        let remote_host = rich_data.remote_host.clone();
        let preview_img_path = facts.image_preview_path.clone();
        let image_name = facts.image_name.clone();
        let meta_type = item.meta_type.clone();
        // --- Unified cached item validity ---
        // The card and cleanup share the same item classifier. Path probes are
        // cached so rendering never blocks; an unfinished probe is Unknown and
        // therefore never receives the stale label. The borrowed entry point
        // avoids cloning five Strings per card per frame.
        let is_native_path =
            meta_type == "path" && clippi_core::core::types::path_is_native(&item.full_text);
        let item_status = clippi_core::core::cache_cleanup::classify_item_status_for_item(
            &item,
            image_is_waiting_for_sync(&item),
            |path| {
                clippi_core::services::file_status::cached_path_status(path).unwrap_or(
                    clippi_core::core::types::PathStatus::Unknown {
                        reason: clippi_core::core::types::PathStatusReason::ProbeTimeout,
                    },
                )
            },
        );
        let item_is_stale = matches!(
            item_status,
            clippi_core::core::cache_cleanup::ItemStatus::DefinitelyMissing
        );
        let path_missing = meta_type == "path" && item_is_stale;
        let image_missing = content_type == ContentType::Image
            && matches!(
                clippi_core::services::file_status::cached_path_status(&item.image_path),
                Some(clippi_core::core::types::PathStatus::DefinitelyMissing)
            );
        let tags = item.tags.clone();
        let empty_file_data = FileData::default();
        let transfer_file_data = facts.file_data.as_ref().unwrap_or(&empty_file_data);
        let transfer_is_cloud = meta_type == "transfer"
            && transfer_file_data.is_transfer()
            && transfer_file_data
                .files
                .first()
                .is_none_or(|file| file.path.is_empty());
        // Transfer entries never become a stale source: a missing local copy is
        // re-downloadable from the backend, and the dedicated cloud/local pill
        // reflects the resolved status. Only ordinary clipboard sources keep
        // the stale marker (preview + size label).
        let source_file_missing = content_type == ContentType::File && item_is_stale;
        let remote_path_preview = match content_type {
            ContentType::Image if remote_host.is_some() => {
                Some((image_name.as_ref().to_owned(), item.image_path.clone()))
            }
            ContentType::File if remote_host.is_some() => transfer_file_data
                .files
                .first()
                .filter(|_| transfer_file_data.files.len() == 1)
                .map(|file| (file.name.clone(), file.path.clone())),
            _ => None,
        };
        let source_is_uploaded = content_type == ContentType::File
            && !transfer_file_data.transfer
            && !transfer_file_data.remote_hash.is_empty();
        let icon = type_icon(&item, kind, has_qr);
        let show_source = show_source_app && !item.source_app_name.is_empty();
        let label = type_label(&item, kind, has_qr, facts.file_data.as_ref());
        let source_icon_path = if show_source {
            facts
                .source_icon_path
                .get_or_init(|| source_icon_path(&item))
                .clone()
        } else {
            None
        };
        let color_swatch = swatch_color(full_text, accent);

        // 卡片不用阴影：靠 1 px 描边 + `layer` 面与窗口底做亮度差分层
        // （Argus 的 Fluent 分层）。强调色的面不铺在卡片本体上，而是作为
        // 叠层淡入，选中与悬停共用同一套过渡。
        let card_face: Rgba = surface;
        // 选中与悬停是两套独立状态：选中驱动强调描边 + 12% 面色；悬停只叠
        // 6% 面色、不动描边。共用一套 `lit` 时悬停卡片和选中卡片看起来一样，
        // 用户无法确认回车/删除会作用到哪一条。
        let selected_t = gpui_kit::base::motion::transition(
            (
                ElementId::NamedInteger("card-selected".into(), item.id.max(0) as u64),
                "t",
            ),
            if selected { 1.0_f32 } else { 0.0 },
            motion::transition(cx),
            window,
            cx,
        );
        let hover_t = gpui_kit::base::motion::transition(
            (
                ElementId::NamedInteger("card-hover".into(), item.id.max(0) as u64),
                "t",
            ),
            if is_hovered { 1.0_f32 } else { 0.0 },
            motion::transition(cx),
            window,
            cx,
        );
        let chrome = card_chrome(selected_t, hover_t);
        let hover_face: Rgba = motion::mix_rgba(surface, accent, chrome.face_ratio);

        let base = div()
            .relative()
            .w_full()
            .h_full()
            .overflow_hidden()
            .capture_any_mouse_up(|_ev, _window, cx| {
                cx.stop_propagation();
            })
            .bg(card_face)
            .border(sc(1.))
            .border_color(motion::mix(
                p.stroke,
                p.accent.opacity(0.55),
                chrome.border_progress,
            ))
            .rounded(Radius::Card.scaled())
            .flex()
            .flex_col()
            .p(sc(8.))
            .gap(sc(CARD_HEADER_GAP))
            .when(chrome.face_ratio > 0.001, |card| {
                card.child(
                    // 强调色面只铺一层，不改变卡片自身的透明面。
                    div().absolute().inset_0().bg(hover_face),
                )
            });

        // --- Wire click handler ---
        let base = if let Some(handler) = on_click {
            let double_click_handler = on_double_click.clone();
            base.cursor(CursorStyle::PointingHand).on_mouse_down(
                MouseButton::Left,
                move |ev, window, cx| {
                    if ev.click_count == 2 {
                        // --- Double-click → paste (modifiers passed for arbitration) ---
                        if let Some(ref dbl_handler) = double_click_handler {
                            dbl_handler(index, ev.modifiers, window, cx);
                        }
                    } else {
                        // --- Single click → select ---
                        handler(index, ev.modifiers, ev.position, window, cx);
                    }
                },
            )
        } else {
            base
        };

        // --- 中键动作（不影响选中，也不参与左键手势判定） ---
        let base = if let Some(middle_handler) = on_middle_click {
            base.on_mouse_down(MouseButton::Middle, move |_ev, window, cx| {
                cx.stop_propagation();
                middle_handler(index, window, cx);
            })
        } else {
            base
        };

        // --- 按住左键拖出：位置与判定都交给列表，卡片只负责转发 ---
        let base = if let Some(drag_handler) = on_drag_out {
            base.on_mouse_move(move |ev, window, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    drag_handler(index, ev.position, window, cx);
                }
            })
        } else {
            base
        };

        // --- 顶部信息行图标 ---
        // 优先级与旧版左侧图标列一致：文件用系统文件图标、链接用 favicon，
        // 其余优先来源应用图标；设置关闭时退回类型图标。
        let icon_kind = kind;
        let single_file_icon =
            if content_type == ContentType::File && transfer_file_data.files.len() == 1 {
                facts.file_icon_paths.first().cloned().flatten()
            } else {
                None
            };
        let link_favicon = if icon_kind == DisplayKind::Link {
            facts.link_favicon_path.clone()
        } else {
            None
        };
        let header_icon_path = match icon_kind {
            // 颜色条目优先展示颜色本身，色块比来源图标更有信息量。
            DisplayKind::Color => None,
            DisplayKind::File if !transfer_is_cloud && remote_host.is_none() => {
                single_file_icon.or(source_icon_path.clone())
            }
            DisplayKind::Link => link_favicon.or(source_icon_path.clone()),
            _ => source_icon_path.clone(),
        };
        let header_icon: AnyElement = if let Some(path) = header_icon_path {
            gpui::img(path)
                .when_some(image_cache.clone(), |img, cache| img.image_cache(&cache))
                .w(sc(CARD_HEADER_ICON_SIZE))
                .h(sc(CARD_HEADER_ICON_SIZE))
                .rounded(sc(4.))
                .into_any_element()
        } else if icon_kind == DisplayKind::Color {
            div()
                .w(sc(CARD_HEADER_ICON_SIZE))
                .h(sc(CARD_HEADER_ICON_SIZE))
                .rounded(sc(4.))
                .bg(color_swatch)
                .border(sc(1.))
                .border_color(color_border)
                .into_any_element()
        } else {
            widgets::icon(
                if transfer_is_cloud { "CloudIcon" } else { icon },
                sc(14.),
                Hsla::from(text_2),
            )
            .into_any_element()
        };

        let note_matches = !search_terms.is_empty()
            && clippi_core::core::search::contains_match(&note, &search_terms);
        let content_matches = card_content_matches_search(&item, kind, rich_data, &search_terms);
        let show_note_preview = !(note.is_empty()
            || show_original_on_hover && is_hovered
            || (!search_terms.is_empty() && content_matches && !note_matches));

        // --- Right: content area ---
        let content = if recording_hotkey {
            // --- Inline hotkey recording UI ---
            let record_text = I18nKey::LatestHotkeyRecording.text();
            let selected_format = normalized_hotkey_paste_format(&hotkey_paste_format, &item);
            let format_options = hotkey_paste_formats_for_item(&item);
            let format_handler = on_hotkey_format_change.clone();

            div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_center()
                .gap(sc(6.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(sc(4.))
                        .child(widgets::icon("KeyboardIcon", sc(14.), Hsla::from(accent)))
                        .child(
                            div()
                                .text_size(sc(12.))
                                .text_color(accent)
                                .child(record_text),
                        ),
                )
                .when(format_options.len() > 1, |el| {
                    el.child(
                        div()
                            .h(sc(18.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(sc(4.))
                            .children(format_options.into_iter().map(|format| {
                                let selected = format == selected_format;
                                let handler = format_handler.clone();
                                div()
                                    .h(sc(18.))
                                    .rounded(Radius::Pill.scaled())
                                    .bg(if selected { accent } else { pill_bg })
                                    .border(sc(1.))
                                    .border_color(if selected { accent } else { pill_border })
                                    .px(sc(6.))
                                    .flex()
                                    .items_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |style| {
                                        if selected {
                                            style
                                        } else {
                                            style.border_color(accent)
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_ev, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(ref handler) = handler {
                                            handler(format, window, cx);
                                        }
                                    })
                                    .child(
                                        div()
                                            .text_size(sc(10.))
                                            .text_color(if selected { on_accent } else { text_2 })
                                            .child(hotkey_paste_format_label(format)),
                                    )
                            })),
                    )
                })
        } else if editing {
            // --- Inline note editor ---
            let commit = on_commit_note.clone();
            let note_input_ref = note_input.clone();

            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(sc(2.))
                .child(
                    // --- Single-line text input ---
                    div().w_full().h(sc(24.)).child({
                        let input_entity =
                            note_input_ref.expect("note_input must be set when editing");
                        Input::new(&input_entity)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .w_full()
                            .h_full()
                            .text_size(sc(12.))
                    }),
                )
                .child(
                    // --- Confirm button (checkmark icon CheckIcon) ---
                    div().flex().flex_row().justify_end().child(
                        div()
                            .relative()
                            .w(sc(20.))
                            .h(sc(20.))
                            .rounded(Radius::Md.scaled())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |style| style.bg(hover_bg))
                            .on_mouse_down(MouseButton::Left, {
                                let commit = commit.clone();
                                move |_ev, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(ref handler) = commit {
                                        handler(window, cx);
                                    }
                                }
                            })
                            .child(widgets::icon_moving(
                                format!("card-note-commit:{}", item.id),
                                "CheckIcon",
                                sc(12.),
                                Hsla::from(accent),
                            ))
                            .child(widgets::icon_probe(
                                format!("card-note-commit:{}", item.id),
                                CursorStyle::PointingHand,
                            )),
                    ),
                )
                .on_key_down({
                    let commit = commit.clone();
                    move |ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key.as_str() == "enter" {
                            if let Some(ref handler) = commit {
                                handler(window, cx);
                            }
                            cx.stop_propagation();
                        }
                    }
                })
        } else if show_note_preview {
            // Note present, not hovering → display note text (single line, card at min height)
            div().flex_1().flex().items_center().child(
                div()
                    .w_full()
                    .text_size(sc(12.))
                    .text_color(text_2)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(search_highlight::render_highlighted_inline(
                        note,
                        &search_terms,
                        text_2,
                        highlight_bg,
                        highlight_text,
                        12.0,
                        None,
                    )),
            )
        } else {
            // No note, or note present + hovering with show_original → render full content.
            // In auto mode, cards with notes are clamped to 68px by
            // estimate_card_height. The base div clips oversized content.
            let content_kind = kind;
            // 纯文本内容预览：内容区不做富文本 / 链接 / 颜色等样式还原，
            // 只显示可读文本。图片、文件、颜色属于类型预览而非文本样式，
            // 保持各自的原样渲染。
            let plain_preview_active = plain_content_preview
                && !matches!(
                    content_kind,
                    DisplayKind::Image | DisplayKind::File | DisplayKind::Color
                );
            // Link and Path rendering (now sub-types of PlainText via meta_type)
            // must be checked before the catch-all PlainText arm below.
            if plain_preview_active {
                let text = plain_preview_text(&item, kind, rich_data, &privacy_types);
                let content_box = div()
                    .flex_1()
                    .w_full()
                    .text_size(sc(12.))
                    .text_color(text_1)
                    .line_height(sc(18.))
                    .overflow_hidden();
                if search_terms.is_empty() {
                    content_box.child(text.chars().take(300).collect::<String>())
                } else {
                    content_box.child(search_highlight::render_highlighted_block(
                        text,
                        &search_terms,
                        text_1,
                        highlight_bg,
                        highlight_text,
                        12.0,
                        18.0,
                    ))
                }
            } else if let Some((name, path)) = remote_path_preview.clone() {
                render_path_like_preview(
                    name,
                    path,
                    text_1,
                    text_3,
                    &search_terms,
                    highlight_bg,
                    highlight_text,
                )
            } else if matches!(content_kind, DisplayKind::Link | DisplayKind::Path) {
                if matches!(content_kind, DisplayKind::Link) {
                    let domain = url_domain(full_text);
                    let masked_url =
                        clippi_core::core::secret::sensitive_preview_to_text_with_types(
                            full_text,
                            "link",
                            &privacy_types,
                        );
                    let path = url_path(&masked_url);

                    // When page-title fetching is enabled and a title is cached,
                    // simplify the domain to just the site name and show the
                    // title separated by a dash.  Otherwise show the raw URL path
                    // (which naturally starts with '/', no separator needed).
                    let (label, subtitle, show_sep) = if show_page_title {
                        match &rich_data.page_title {
                            Some(title) => (
                                url_site_name(full_text),
                                title.clone(),
                                true, // "Site - Title"
                            ),
                            None => (domain, path, false), // fallback
                        }
                    } else {
                        (domain, path, false)
                    };

                    // URL: bold domain/site-name + dimmed subtitle (title or path)
                    div()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .child(
                            div()
                                .text_size(sc(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_1)
                                .child(search_highlight::render_highlighted_inline(
                                    label,
                                    &search_terms,
                                    text_1,
                                    highlight_bg,
                                    highlight_text,
                                    13.0,
                                    Some(FontWeight::BOLD),
                                )),
                        )
                        .when(show_sep, |this| {
                            this.child(
                                div()
                                    .text_size(sc(13.))
                                    .text_color(text_3)
                                    .mx(sc(2.))
                                    .child(" - "),
                            )
                        })
                        .child(div().text_size(sc(13.)).text_color(text_3).child(
                            search_highlight::render_highlighted_auxiliary_inline(
                                subtitle,
                                &search_terms,
                                text_3,
                                highlight_bg,
                                highlight_text,
                                13.0,
                            ),
                        ))
                } else {
                    // File system path: bold last component + dimmed full path.
                    // Non-existent paths get a red tint + reduced opacity
                    // (UNC network paths skip the existence check).
                    let path_foreign = !is_native_path;
                    let path_invalid = !path_foreign && path_missing;
                    let label_color = if path_invalid {
                        danger
                    } else if path_foreign {
                        path_warn
                    } else {
                        text_1
                    };
                    let path_text = item.full_text.trim_end_matches(['\\', '/']).to_string();
                    let leaf = path_text
                        .rfind(['\\', '/'])
                        .filter(|pos| pos + 1 < path_text.len())
                        .map(|pos| path_text[pos + 1..].to_string())
                        .unwrap_or_else(|| path_text.clone());
                    render_path_like_preview(
                        leaf,
                        item.full_text.clone(),
                        label_color,
                        text_3,
                        &search_terms,
                        highlight_bg,
                        highlight_text,
                    )
                }
            } else if matches!(
                content_kind,
                DisplayKind::Email | DisplayKind::Phone | DisplayKind::Secret,
            ) {
                let parts = clippi_core::core::secret::sensitive_preview_parts_with_types(
                    full_text,
                    &meta_type,
                    &privacy_types,
                );
                div().flex_1().flex().items_center().child(
                    SensitiveText::new(parts)
                        .search_terms(search_terms.clone())
                        .text_color(text_1)
                        .mask_color(text_3)
                        .highlight_bg(highlight_bg)
                        .highlight_text(highlight_text)
                        .font_size(13.0)
                        .font_weight(FontWeight::BOLD),
                )
            } else if matches!(content_kind, DisplayKind::Color) {
                div().flex_1().flex().items_center().child(
                    div()
                        .text_size(sc(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text_1)
                        .overflow_hidden()
                        .child(search_highlight::render_highlighted_inline(
                            item.full_text.clone(),
                            &search_terms,
                            text_1,
                            highlight_bg,
                            highlight_text,
                            12.0,
                            Some(FontWeight::BOLD),
                        )),
                )
            } else {
                match content_type {
                    ContentType::Image => {
                        let img_stale = item_is_stale;
                        // Show previews only when the full image exists locally. Synced images
                        // regenerate thumbnails after the blob is downloaded.
                        if let Some(preview_img_path) =
                            preview_img_path.clone().filter(|_| !image_missing)
                        {
                            let object_fit = if has_qr {
                                ObjectFit::Contain
                            } else {
                                ObjectFit::Cover
                            };
                            div()
                                .relative()
                                .flex_1()
                                .w_full()
                                .rounded(sc(8.))
                                .overflow_hidden()
                                .bg(tag_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    gpui::img(preview_img_path)
                                        .when_some(image_cache.clone(), |img, cache| {
                                            img.image_cache(&cache)
                                        })
                                        .w_full()
                                        .h_full()
                                        .rounded(sc(8.))
                                        .object_fit(object_fit),
                                )
                                .child(
                                    // --- Rounded border overlay — masks sharp image corners ---
                                    // --- since GPUI overflow_hidden does not clip img elements ---
                                    // --- Negative inset makes the overlay extend outward so the ---
                                    // --- border (which draws inward) covers the image corners.  ---
                                    // --- 外半径 = 图像半径（8）+ 外扩（2），两者都在档位上。      ---
                                    div()
                                        .absolute()
                                        .inset(sc(-2.))
                                        .rounded(Radius::Card.scaled())
                                        .border(sc(4.))
                                        .border_color(surface),
                                )
                        } else if image_missing || preview_img_path.is_none() {
                            let (placeholder_color, placeholder_icon) = if img_stale {
                                (danger, "BrokenImageIcon")
                            } else {
                                (text_3, "ImageIcon")
                            };
                            div()
                                .flex_1()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(sc(40.))
                                        .rounded(sc(8.))
                                        .bg(subtle_row_bg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(widgets::icon(
                                            placeholder_icon,
                                            sc(24.),
                                            Hsla::from(placeholder_color),
                                        )),
                                )
                        } else {
                            div().flex_1().flex().items_center().justify_center().child(
                                div()
                                    .w_full()
                                    .mb(sc(6.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(sc(2.))
                                    .child(
                                        div()
                                            .h(sc(24.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(widgets::icon(
                                                "ImageIcon",
                                                sc(22.),
                                                Hsla::from(text_2),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(sc(15.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .max_w_full()
                                                    .text_size(sc(12.))
                                                    .line_height(sc(14.))
                                                    .text_color(text_3)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(image_name),
                                            ),
                                    ),
                            )
                        }
                    }
                    ContentType::PlainText | ContentType::RichText => {
                        let content_box = div()
                            .flex_1()
                            .w_full()
                            .text_size(sc(12.))
                            .text_color(text_1)
                            .line_height(sc(18.))
                            .overflow_hidden();

                        let style = TextViewStyle::default()
                            .paragraph_gap(rems(0.25))
                            .heading_font_size(|_level, base| base);
                        let preview = facts
                            .preview
                            .get_or_init(|| build_rich_preview(&item, kind, &facts.rich));
                        match preview {
                            RichPreview::Html(html) => {
                                if search_terms.is_empty() {
                                    content_box.child(
                                        TextView::html(
                                            ("clipboard-card-html", item.content_hash),
                                            html.clone(),
                                        )
                                        .style(style)
                                        .selectable(false),
                                    )
                                } else {
                                    let visible_text = html_text::visible_text(html);
                                    content_box.child(search_highlight::render_highlighted_block(
                                        visible_text,
                                        &search_terms,
                                        text_1,
                                        highlight_bg,
                                        highlight_text,
                                        12.0,
                                        18.0,
                                    ))
                                }
                            }
                            RichPreview::Markdown(markdown) => {
                                if search_terms.is_empty() {
                                    content_box.child(
                                        TextView::markdown(
                                            ("clipboard-card-markdown", item.content_hash),
                                            markdown.clone(),
                                        )
                                        .style(style)
                                        .selectable(false),
                                    )
                                } else {
                                    content_box.child(search_highlight::render_highlighted_block(
                                        markdown.clone(),
                                        &search_terms,
                                        text_1,
                                        highlight_bg,
                                        highlight_text,
                                        12.0,
                                        18.0,
                                    ))
                                }
                            }
                            RichPreview::StyledHtml {
                                lines,
                                visible_text,
                            } => {
                                if search_terms.is_empty() {
                                    content_box.child(rich_preview::render_styled_html_lines(
                                        lines, text_1, surface,
                                    ))
                                } else {
                                    let lines = rich_preview::focus_styled_html_lines(
                                        lines.clone(),
                                        &search_terms,
                                    );
                                    let lines = rich_preview::highlight_styled_html_lines(
                                        lines,
                                        &search_terms,
                                        highlight_bg,
                                        highlight_text,
                                    );
                                    if rich_preview::has_highlighted_span(&lines, highlight_bg) {
                                        content_box.child(rich_preview::render_styled_html_lines(
                                            &lines, text_1, surface,
                                        ))
                                    } else {
                                        content_box.child(
                                            search_highlight::render_highlighted_block(
                                                visible_text.clone(),
                                                &search_terms,
                                                text_1,
                                                highlight_bg,
                                                highlight_text,
                                                12.0,
                                                18.0,
                                            ),
                                        )
                                    }
                                }
                            }
                            RichPreview::Plain(preview) => {
                                if search_terms.is_empty() {
                                    content_box.child(preview.chars().take(300).collect::<String>())
                                } else {
                                    content_box.child(search_highlight::render_highlighted_block(
                                        preview.clone(),
                                        &search_terms,
                                        text_1,
                                        highlight_bg,
                                        highlight_text,
                                        12.0,
                                        18.0,
                                    ))
                                }
                            }
                        }
                    }
                    ContentType::File => {
                        let files: &[FileInfo] = &transfer_file_data.files;
                        let multi = files.len() > 1;
                        if source_file_missing {
                            let fi = &files[0];
                            let stem_len = if fi.is_dir {
                                fi.name.len()
                            } else {
                                split_name_ext(&fi.name).0.len()
                            };
                            let (stem_el, ext_el) = file_name_highlighted(
                                &fi.name,
                                stem_len,
                                danger,
                                danger,
                                &search_terms,
                                highlight_bg,
                                highlight_text,
                            );
                            let bad_icon = if fi.is_dir {
                                "PathIcon"
                            } else {
                                "FileImageIcon"
                            };
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(sc(4.))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .rounded(sc(4.))
                                        .bg(subtle_row_bg)
                                        .px(sc(6.))
                                        .py(sc(4.))
                                        .flex()
                                        .flex_row()
                                        .gap(sc(4.))
                                        .items_center()
                                        .overflow_hidden()
                                        .child(widgets::icon(bad_icon, sc(12.), Hsla::from(danger)))
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .flex_row()
                                                .gap(sc(0.))
                                                .overflow_hidden()
                                                .child(stem_el)
                                                .child(ext_el),
                                        ),
                                )
                        } else {
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(sc(4.))
                                .overflow_hidden()
                                .children(files.iter().take(4).enumerate().map(
                                    |(file_index, fi)| {
                                        let stem_len = if fi.is_dir {
                                            fi.name.len()
                                        } else {
                                            split_name_ext(&fi.name).0.len()
                                        };
                                        let (stem_el, ext_el) = file_name_highlighted(
                                            &fi.name,
                                            stem_len,
                                            text_1,
                                            text_2,
                                            &search_terms,
                                            highlight_bg,
                                            highlight_text,
                                        );
                                        let cached_icon = if remote_host.is_some() {
                                            None
                                        } else {
                                            facts.file_icon_paths.get(file_index).cloned().flatten()
                                        };
                                        let fallback_icon = if fi.is_dir {
                                            "PathIcon"
                                        } else {
                                            "FileImageIcon"
                                        };
                                        let row = div()
                                            .rounded(sc(4.))
                                            .bg(subtle_row_bg)
                                            .px(sc(6.))
                                            .py(sc(4.))
                                            .flex()
                                            .flex_row()
                                            .gap(sc(4.))
                                            .items_center()
                                            .overflow_hidden();
                                        let row = if multi {
                                            row.child(
                                                div()
                                                    .w(sc(14.))
                                                    .h(sc(14.))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(if let Some(path) = cached_icon {
                                                        gpui::img(path)
                                                            .when_some(
                                                                image_cache.clone(),
                                                                |img, cache| {
                                                                    img.image_cache(&cache)
                                                                },
                                                            )
                                                            .w(sc(14.))
                                                            .h(sc(14.))
                                                            .rounded(Radius::Sm.scaled())
                                                            .into_any_element()
                                                    } else {
                                                        widgets::icon(
                                                            fallback_icon,
                                                            sc(12.),
                                                            Hsla::from(text_3),
                                                        )
                                                        .into_any_element()
                                                    }),
                                            )
                                        } else {
                                            row
                                        };
                                        row.child(
                                            div()
                                                .flex_1()
                                                .flex()
                                                .flex_row()
                                                .gap(sc(0.))
                                                .overflow_hidden()
                                                .child(stem_el)
                                                .child(ext_el),
                                        )
                                    },
                                ))
                        }
                    } // else: multi-file or normal single file
                }
            } // closes if-else block
        };

        // --- Size label for types that have measurable content ---
        let mut size_label_danger = false;
        let mut size_label_warn = false;
        let size_label: Option<String> = match content_type {
            ContentType::PlainText | ContentType::RichText => {
                // Path items show the drive label (or "已失效" / platform label).
                if item.meta_type == "path" {
                    // Check foreign platform first — a Mac path on Windows
                    // will never exist here regardless of what's on disk.
                    if !is_native_path {
                        size_label_warn = true;
                        Some(foreign_path_label())
                    } else if path_missing {
                        size_label_danger = true;
                        Some(I18nKey::CardStaleFile.text().to_string())
                    } else {
                        rich_data.drive_label.clone()
                    }
                // Link items show the protocol instead of character count.
                } else if item.meta_type == "link" {
                    if item.full_text.starts_with("https://") {
                        Some("HTTPS".to_string())
                    } else if item.full_text.starts_with("http://") {
                        Some("HTTP".to_string())
                    } else {
                        None
                    }
                } else {
                    let count = item.size.max(0) as u64;
                    if count > 0 {
                        Some(I18nKey::CardChars.fmt(&[&count.to_string()]))
                    } else {
                        None
                    }
                }
            }
            ContentType::Image => {
                if let Some(host) = remote_host.clone() {
                    Some(host)
                } else {
                    let img_not_loaded = image_missing && image_is_waiting_for_sync(&item);
                    if img_not_loaded {
                        Some(I18nKey::CardImageNotLoaded.text().to_string())
                    } else if item_is_stale {
                        size_label_danger = true;
                        Some(I18nKey::CardStaleFile.text().to_string())
                    } else if img_w > 0 && img_h > 0 {
                        Some(format!("{}×{}", img_w, img_h))
                    } else {
                        None
                    }
                }
            }
            ContentType::File => {
                let fd: FileData = serde_json::from_str(&item.file_data).unwrap_or_default();
                let count = fd.files.len();
                if let Some(host) = remote_host.clone() {
                    Some(host)
                } else if source_file_missing {
                    size_label_danger = true;
                    Some(I18nKey::CardStaleFile.text().to_string())
                } else if count > 1 {
                    Some(I18nKey::CardFilesCount.fmt(&[&count.to_string()]))
                } else if item.size > 0 {
                    Some(format_file_size(item.size))
                } else {
                    None
                }
            }
        };

        // --- Bottom info row: tags → size label → time ---
        // Detect transfer items and filter out status tags (handled separately)
        let is_transfer_status = |uid: &str| {
            matches!(
                uid,
                TRANSFER_STATUS_LOCAL_UID
                    | TRANSFER_STATUS_CLOUD_UID
                    | TRANSFER_STATUS_DOWNLOADING_UID
                    | TRANSFER_STATUS_PINNED_UID
                    | TRANSFER_STATUS_RETENTION_UID
            )
        };
        let is_transfer =
            item.meta_type == "transfer" && tags.iter().any(|tag| is_transfer_status(&tag.uid));
        let is_pinned = is_transfer && tags.iter().any(|tag| tag.uid == TRANSFER_STATUS_PINNED_UID);
        let transfer_is_local =
            is_transfer && tags.iter().any(|tag| tag.uid == TRANSFER_STATUS_LOCAL_UID);
        let transfer_is_downloading = is_transfer
            && tags
                .iter()
                .any(|tag| tag.uid == TRANSFER_STATUS_DOWNLOADING_UID);
        // --- Time pill: transfer entries show lifecycle state instead of ---
        // --- the ordinary relative time. Pinned wins; otherwise the retention ---
        // --- timestamp carried by the virtual retention tag drives the label. ---
        let (time_str, time_pill_color) = if is_transfer {
            let retention = tags
                .iter()
                .find(|tag| tag.uid == TRANSFER_STATUS_RETENTION_UID)
                .and_then(|tag| {
                    chrono::DateTime::parse_from_rfc3339(&tag.updated_at)
                        .ok()
                        .map(|parsed| parsed.with_timezone(&chrono::Utc))
                });
            if is_pinned {
                (
                    I18nKey::TransferKeepForever.text().to_string(),
                    p.pin.into(),
                )
            } else {
                match retention {
                    // Empty/unparseable retention timestamp: global retention off.
                    None => (I18nKey::TransferKeepForever.text().to_string(), text_2),
                    Some(expires) => {
                        let now = chrono::Utc::now();
                        if expires <= now {
                            (I18nKey::TransferPendingCleanup.text().to_string(), danger)
                        } else {
                            let remaining = expires - now;
                            if remaining <= chrono::Duration::hours(24) {
                                (I18nKey::TransferRemainingDays.fmt(&["1"]), danger)
                            } else {
                                let days = remaining_days_ceil(remaining);
                                (
                                    I18nKey::TransferRemainingDays.fmt(&[&days.to_string()]),
                                    text_2,
                                )
                            }
                        }
                    }
                }
            }
        } else {
            // 顶部信息行的时间按三级文字处理，压在卡片面上比正文更轻。
            (time_str, text_3)
        };
        let display_tags: Vec<_> = if is_transfer {
            tags.iter()
                .filter(|tag| !is_transfer_status(&tag.uid))
                .cloned()
                .collect()
        } else {
            tags.clone()
        };
        let tag_widths = display_tags
            .iter()
            .map(|tag| info_pill_width(&tag.name, INFO_PILL_PADDING_X, window))
            .collect::<Vec<_>>();
        let show_link_pill =
            detect_links && super::hover_toolbar::item_has_extractable_links(&item);
        let mut fixed_widths = Vec::with_capacity(6);
        if show_link_pill {
            fixed_widths.push(18.);
        }
        // Hotkey pill (if item has a custom hotkey)
        let hotkey_pill = if !item.custom_hotkey.is_empty() {
            Some(clippi_core::platform::hotkey::hotkey_display(
                &item.custom_hotkey,
            ))
        } else {
            None
        };
        if let Some(ref hk) = hotkey_pill {
            fixed_widths.push(hotkey_pill_width(hk, window));
        }
        // Transfer status pill (for transfer station items)
        let transfer_pill: Option<(String, TransferPillKind)> = if is_transfer {
            if transfer_is_downloading {
                Some((
                    I18nKey::TransferDownloading.text().to_string(),
                    TransferPillKind::Downloading,
                ))
            } else if transfer_is_local {
                Some((
                    I18nKey::TransferLocal.text().to_string(),
                    TransferPillKind::Local,
                ))
            } else {
                Some((
                    I18nKey::TransferCloud.text().to_string(),
                    TransferPillKind::Cloud,
                ))
            }
        } else {
            None
        };
        if let Some((label, _)) = transfer_pill.as_ref() {
            fixed_widths.push(info_pill_width(
                label,
                INFO_PILL_PADDING_X + 16., // extra space for icon
                window,
            ));
        }
        if source_is_uploading || source_is_uploaded {
            fixed_widths.push(18.);
        }
        if let Some(label) = size_label.as_deref() {
            fixed_widths.push(info_pill_width(label, INFO_PILL_PADDING_X, window));
        }
        fixed_widths.push(info_pill_width(&time_str, TIME_PILL_PADDING_X, window));
        let visible_tag_count = visible_tag_count(
            &tag_widths,
            &fixed_widths,
            info_row_available_width(window),
            |hidden_count| {
                info_pill_width(&format!("+{hidden_count}"), INFO_PILL_PADDING_X, window)
            },
        );
        let hidden_tag_count = display_tags.len() - visible_tag_count;

        let bottom_info = div()
            .absolute()
            .right(sc(10.))
            .bottom(sc(6.))
            .h(sc(18.))
            .flex()
            .flex_row()
            .gap(sc(4.))
            .items_center()
            .when(hidden_tag_count > 0, |el| {
                el.child(
                    div()
                        .h(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(pill_border)
                        .px(sc(4.))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .text_size(sc(10.))
                                .text_color(text_2)
                                .child(format!("+{hidden_tag_count}")),
                        ),
                )
            })
            .children(display_tags.iter().take(visible_tag_count).map(|tag| {
                let tag_color = color_from_hex(&tag.color, text_2);
                div()
                    .h(sc(18.))
                    .rounded(Radius::Pill.scaled())
                    .bg(pill_bg)
                    .shadow(vec![BoxShadow {
                        color: if is_dark {
                            media_scrim
                        } else {
                            media_scrim_hover
                        }
                        .into(),
                        offset: point(sc(0.), sc(1.)),
                        inset: false,
                        blur_radius: sc(2.),
                        spread_radius: sc(0.),
                    }])
                    .border(sc(1.))
                    .border_color(tag_color)
                    .px(sc(4.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(sc(10.))
                            .text_color(tag_color)
                            .child(tag.name.clone()),
                    )
            }))
            .when(show_link_pill, |el| {
                el.child(
                    div()
                        .size(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(pill_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(widgets::icon("LinkIcon", sc(10.), Hsla::from(accent))),
                )
            })
            .when_some(hotkey_pill, |el, hk| {
                el.child(
                    div()
                        .h(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(accent)
                        .px(sc(4.))
                        .flex()
                        .items_center()
                        .gap(sc(HOTKEY_PILL_ICON_GAP))
                        .child(widgets::icon("KeyboardIcon", sc(9.), Hsla::from(accent)))
                        .child(div().text_size(sc(10.)).text_color(accent).child(hk)),
                )
            })
            .when_some(transfer_pill, |el, (label, kind)| {
                let pill_text_color = match kind {
                    TransferPillKind::Local => ok,
                    TransferPillKind::Cloud | TransferPillKind::Downloading => pin,
                };
                let animation_id: SharedString = facts.download_spinner_id.clone();
                el.child(
                    div()
                        .h(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(pill_border)
                        .px(sc(4.))
                        .flex()
                        .items_center()
                        .gap(sc(2.))
                        .child(if matches!(kind, TransferPillKind::Downloading) {
                            activity_spinner(animation_id, pill_text_color, 12.)
                        } else {
                            widgets::icon(
                                match kind {
                                    TransferPillKind::Cloud | TransferPillKind::Local => {
                                        "CloudIcon"
                                    }
                                    TransferPillKind::Downloading => unreachable!(),
                                },
                                sc(9.),
                                Hsla::from(pill_text_color),
                            )
                            .into_any_element()
                        })
                        .child(
                            div()
                                .text_size(sc(10.))
                                .text_color(pill_text_color)
                                .child(label),
                        ),
                )
            })
            .when(source_is_uploading || source_is_uploaded, |el| {
                let uploading_spinner_id: SharedString = facts.upload_spinner_id.clone();
                el.child(
                    div()
                        .size(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(pill_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(pin)
                        .child(if source_is_uploading {
                            activity_spinner(uploading_spinner_id, pin, 14.)
                        } else {
                            widgets::icon("CloudIcon", sc(10.), Hsla::from(pin)).into_any_element()
                        }),
                )
            })
            .when_some(size_label, |el, label| {
                let pill_text_color = if size_label_danger {
                    danger
                } else if size_label_warn {
                    path_warn
                } else {
                    text_2
                };
                el.child(
                    div()
                        .h(sc(18.))
                        .rounded(Radius::Pill.scaled())
                        .bg(pill_bg)
                        .shadow(vec![BoxShadow {
                            color: if is_dark {
                                media_scrim
                            } else {
                                media_scrim_hover
                            }
                            .into(),
                            offset: point(sc(0.), sc(1.)),
                            inset: false,
                            blur_radius: sc(2.),
                            spread_radius: sc(0.),
                        }])
                        .border(sc(1.))
                        .border_color(pill_border)
                        .px(sc(4.))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .text_size(sc(10.))
                                .text_color(pill_text_color)
                                .child(label),
                        ),
                )
            });

        // --- 顶部信息行：图标 | 类型 | 时间 ---
        // 悬浮时操作图标从右侧滑出，时间同步左移同样的距离，两者始终相邻，
        // 备注/标签收进三点菜单。
        let toolbar_visible = (is_hovered || toolbar_pinned)
            && !editing
            && !recording_hotkey
            && item.meta_type != "pending-image";
        let reveal = keyed_transition(
            window,
            cx,
            facts.toolbar_transition_id.clone(),
            motion::fast(),
            0.0_f32,
            motion::ease_out,
            if toolbar_visible { 1.0 } else { 0.0 },
        );
        let mut toolbar = None;
        let mut slide = 0.0;
        if reveal > 0.001 {
            let mut toolbar_props = HoverToolbarProps::from_item(&item, selected_count, selected)
                .can_merge_selection(can_merge_selection);
            toolbar_props.has_links &= detect_links;
            let buttons = buttons_for(&toolbar_props, &p);
            let exposed_width = toolbar_width(&buttons) * reveal;
            slide = exposed_width + reveal * CARD_HEADER_GAP;
            toolbar = Some((toolbar_props, buttons, exposed_width));
        }
        let mut header = div()
            .relative()
            .w_full()
            .h(sc(CARD_HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(sc(6.))
            .child(header_icon)
            .child(
                div()
                    .flex_1()
                    .min_w(sc(0.))
                    .text_size(sc(11.))
                    .text_color(text_2)
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(sc(4.))
                    // 时间让出滑出的操作条：位移与滑出进度同一个值。
                    .when(slide > 0.0, |el| el.mr(sc(slide)))
                    // 置顶标记：常驻，不随悬停出现或消失；用主题色，避免再引入
                    // 一个只在这处出现的紫色。
                    .when(item_pinned, |el| {
                        el.child(widgets::icon("PinIcon", sc(10.), Hsla::from(accent)))
                    })
                    .child(
                        div()
                            .text_size(sc(10.))
                            .text_color(time_pill_color)
                            .child(time_str),
                    ),
            );
        if let Some((toolbar_props, buttons, exposed_width)) = toolbar {
            // 菜单锚定在「更多」按钮左下方：按钮这一帧的几何由工具条自己回报。
            let more_index = buttons.iter().position(|button| button.action() == "more");
            let clean_index = buttons.iter().position(|button| button.action() == "clean");
            let anchor_tracker = toolbar_bounds.clone();
            header = header.child(
                div()
                    .absolute()
                    .right(sc(0.))
                    .top(sc(0.))
                    .h(sc(CARD_HEADER_HEIGHT))
                    .w(sc(exposed_width))
                    .overflow_hidden()
                    .child(
                        div().absolute().right(sc(0.)).top(sc(0.)).child(
                            HoverToolbar::new(toolbar_props)
                                .buttons(buttons)
                                // 本卡的弹出菜单开着时（`toolbar_pinned` 正是这个
                                // 状态）不要再显示按钮 tooltip：它从按钮下方弹出，
                                // 会正好压住菜单第一项。
                                .suppress_tooltip(toolbar_pinned)
                                .when_some(toolbar_bounds, |toolbar, tracker| {
                                    toolbar.track_bounds(item.id, tracker)
                                })
                                .on_more(move |kind, position, window, cx| {
                                    let index = match kind {
                                        "clean" => clean_index,
                                        _ => more_index,
                                    };
                                    let anchor = match (
                                        index,
                                        anchor_tracker.as_ref().and_then(|tracker| tracker.get()),
                                    ) {
                                        (Some(index), Some((_, bounds))) => {
                                            button_anchor(bounds, index)
                                        }
                                        _ => position,
                                    };
                                    if let Some(ref handler) = on_toolbar_more {
                                        handler(kind, anchor, window, cx);
                                    }
                                })
                                .on_action(move |action, window, cx| {
                                    if let Some(ref handler) = on_toolbar_action {
                                        handler(action, window, cx);
                                    }
                                }),
                        ),
                    ),
            );
        }

        // --- Assemble card ---
        let card = base.child(header).child(content);
        // --- Hide bottom tags/time row during inline editing/recording. ---
        let card = if !editing && !recording_hotkey {
            card.child(bottom_info)
        } else {
            card
        };

        // --- 左边缘状态条（3px，随卡片高度缩放） ---
        // 置顶优先于收藏：两者同时存在时，左条只表达「在最前面」这个更强的事实。
        // 剪贴板条目的置顶用主题色（与卡片选中、图钉按钮同一色）；中转站的
        // 「永久保留」仍是它自己的紫色，属于另一套语义。
        let edge_bar = |color: Rgba| {
            div()
                .absolute()
                .left(sc(0.))
                .top(sc(4.))
                .bottom(sc(4.))
                .w(sc(3.))
                .rounded(Radius::Pill.scaled())
                .bg(color)
        };
        let card = if item_pinned {
            card.child(edge_bar(accent))
        } else if is_pinned {
            card.child(edge_bar(p.pin.into()))
        } else if is_fav {
            card.child(edge_bar(fav_color))
        } else {
            card
        };

        // Selection badge — small circle centered at card top-left corner (0,0).
        // --- Only shown when multi-selecting (>1). ---
        let card = if selected && selected_count > 1 {
            card.child(
                div()
                    .absolute()
                    .left(sc(0.))
                    .top(sc(0.))
                    .w(sc(16.))
                    .h(sc(16.))
                    .rounded_full()
                    .bg(accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(sc(10.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(on_accent)
                            .child(format!("{}", selection_order)),
                    ),
            )
        } else {
            card
        };

        card
    }
}

/// Chrome derived from the two independent card states.
///
/// Selection must stay visible while the pointer is elsewhere, so it drives
/// the accent border; hover only adds a faint face tint. Sharing one value for
/// both made a hovered card indistinguishable from a selected one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardChrome {
    face_ratio: f32,
    border_progress: f32,
}

fn card_chrome(selected_t: f32, hover_t: f32) -> CardChrome {
    let selected = selected_t.clamp(0., 1.);
    let hover = hover_t.clamp(0., 1.);
    CardChrome {
        face_ratio: 0.12 * selected + 0.06 * hover,
        border_progress: selected,
    }
}

#[cfg(test)]
mod card_chrome_tests {
    use super::card_chrome;

    #[test]
    fn selected_and_hovered_cards_render_differently() {
        let selected = card_chrome(1., 0.);
        let hovered = card_chrome(0., 1.);
        let both = card_chrome(1., 1.);
        assert!((selected.face_ratio - 0.12).abs() < 1e-6);
        assert!((hovered.face_ratio - 0.06).abs() < 1e-6);
        assert_eq!(hovered.border_progress, 0.);
        assert!((selected.border_progress - 1.).abs() < 1e-6);
        assert!((both.face_ratio - 0.18).abs() < 1e-6);
    }
}
