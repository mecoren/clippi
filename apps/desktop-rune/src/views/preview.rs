//! 预览浮层（主窗口内全屏遮罩 + 卡片）：文本 / 富文本 / Markdown / 图片缩放 / 文件列表。
//!
//! 由 `ui.preview_id` 驱动（Ctrl+P、右键「预览」、卡片菜单打开）；Esc / 关闭按钮 / 点遮罩收起。
//! 独立预览窗口与悬停浮窗未做（见 feature-parity A10–A12）。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{
    ClipboardItem, ContentType, DisplayKind, FileData, format_card_time,
};
use rune::{El, SurfaceFit, Tx, col, el, row, text};

use crate::actions;
use crate::state::State;
use crate::theme::{self, Palette, Typography, radius};
use crate::ui::{self, icons};

const MAX_FILE_ROWS: usize = 64;
const MAX_PREVIEW_CHARS: usize = 200_000;

/// 当前预览的条目 id 对应的条目（在已加载列表里查找）。
fn preview_item(s: &State) -> Option<&ClipboardItem> {
    let id = s.ui.preview_id?;
    s.app.items.iter().find(|item| item.id == id)
}

/// 预览浮层（没有打开的预览时返回 `None`）。
pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> Option<El> {
    let item = preview_item(s)?;
    let (icon, kind_label) = type_badge(item);
    let width = (window_width - 24.0).max(280.0);
    let height = 420.0_f32.min(480.0);

    let header = row()
        .key("preview-header")
        .w_full()
        .h(32.0)
        .gap(6.0)
        .center_y()
        .child(ui::glyph(icon, 15.0, p.titanium))
        .child(text(kind_label).font(t.caption).color(p.titanium))
        .child(el().grow(1.0))
        .child(
            el().key("preview-copy")
                .role("button")
                .label(I18nKey::PreviewCopy.text().to_owned())
                .focusable(true)
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(radius::PILL)
                .fill(p.accent_soft())
                .on_press(move |s: &mut State, _tx: &mut Tx| {
                    if let Some(id) = s.ui.preview_id {
                        let plain = s.app.settings.copy_as_plain_text;
                        s.app.copy_item(id, plain);
                        s.show_toast(I18nKey::PreviewCopied.text().to_owned(), false);
                    }
                })
                .child(
                    text(I18nKey::PreviewCopy.text().to_owned())
                        .font(t.caption)
                        .color(p.accent),
                ),
        )
        .child(ui::glyph_button(
            p,
            "preview-close",
            &icons::X,
            I18nKey::PreviewTitle.text(),
            |s: &mut State, _tx: &mut Tx| s.ui.preview_id = None,
        ));

    let meta = row()
        .key("preview-meta")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(format_card_time(&item.created_at))
                .font(t.caption)
                .color(p.titanium_2),
        );
    let mut meta = meta;
    if !item.note.is_empty() {
        meta = meta.child(
            text(item.note.clone())
                .font(t.caption)
                .color(p.titanium)
                .truncate(),
        );
    }

    let body = match item.content_type {
        ContentType::Image => image_body(s, p, t, item),
        ContentType::File => files_body(p, t, item),
        _ => text_body(p, t, item),
    };

    let mut footer = row()
        .key("preview-footer")
        .w_full()
        .h(28.0)
        .gap(6.0)
        .center_y();
    if let Some((label, action)) = actions::single_open_action(item) {
        let id = item.id;
        footer = footer.child(
            el().key("preview-open")
                .role("button")
                .label(label.to_owned())
                .focusable(true)
                .h(24.0)
                .px(10.0)
                .center_y()
                .radius(radius::PILL)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    actions::dispatch(s, action, Some(id), tx);
                })
                .child(text(label.to_owned()).font(t.caption).color(p.ink)),
        );
    }
    footer = footer.child(el().grow(1.0));

    let card = col()
        .key("preview-panel")
        .absolute(12.0, 40.0)
        .w(width)
        .h(height)
        .padding(12.0)
        .gap(6.0)
        .radius(radius::CARD)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline)
        .child(header)
        .child(meta)
        .child(body)
        .child(footer);

    Some(
        el().key("preview-layer")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(
                el().key("preview-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(p.scrim)
                    .on_press(|s: &mut State, _tx: &mut Tx| s.ui.preview_id = None),
            )
            .child(card),
    )
}

fn type_badge(item: &ClipboardItem) -> (&'static rune::Icon, &'static str) {
    match item.display_kind() {
        DisplayKind::Html => (&icons::FILE_TEXT, "HTML"),
        DisplayKind::Markdown => (&icons::FILE_TEXT, "MD"),
        DisplayKind::Rtf => (&icons::FILE_TEXT, "RTF"),
        DisplayKind::Email => (&icons::MAIL, "Email"),
        DisplayKind::Phone => (&icons::PHONE, "Phone"),
        DisplayKind::Link => (&icons::LINK, "URL"),
        DisplayKind::Path => (&icons::FOLDER, "Path"),
        DisplayKind::Color => (&icons::PALETTE, "Color"),
        DisplayKind::Image => (&icons::IMAGE, "Image"),
        DisplayKind::File => (&icons::FILES, "File"),
        _ => (&icons::FILE_TEXT, "Text"),
    }
}

fn text_body(p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let mut content = match item.display_kind() {
        DisplayKind::Html => clippi_core::core::html_text::visible_text(&item.full_text),
        DisplayKind::Rtf => clippi_core::core::rtf_text::rtf_to_plain_text(&item.full_text),
        _ => item.full_text.clone(),
    };
    let mut too_large = false;
    if content.chars().count() > MAX_PREVIEW_CHARS {
        content = content.chars().take(MAX_PREVIEW_CHARS).collect();
        too_large = true;
    }
    if content.trim().is_empty() && item.full_text.trim().is_empty() {
        return col().key("preview-body").w_full().grow(1.0).center().child(
            text(I18nKey::PreviewEmpty.text().to_owned())
                .font(t.body)
                .color(p.titanium_2),
        );
    }
    let mut body = col().key("preview-text").w_full().gap(6.0);
    if too_large {
        body = body.child(
            text(I18nKey::PreviewTooLarge.text().to_owned())
                .font(t.caption)
                .color(p.warn),
        );
    }
    body = body.child(text(content).font(t.body).color(p.ink).wrap());
    col()
        .key("preview-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .scroll_edge_fade(10.0)
        .child(body)
}

fn image_body(s: &State, p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let zoom = s.ui.preview_zoom.clamp(0.25, 8.0);
    let controls = row()
        .key("preview-zoom-controls")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            el().key("preview-zoom-out")
                .role("button")
                .label("-")
                .focusable(true)
                .size(22.0, 22.0)
                .radius(radius::SM)
                .center()
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .on_press(|s: &mut State, _tx: &mut Tx| {
                    s.ui.preview_zoom = (s.ui.preview_zoom / 1.25).clamp(0.25, 8.0);
                })
                .child(text("-").font(t.body_medium).color(p.ink)),
        )
        .child(
            text(I18nKey::PreviewZoom.fmt(&[&((zoom * 100.0).round() as u32).to_string()]))
                .font(t.caption)
                .color(p.titanium),
        )
        .child(
            el().key("preview-zoom-in")
                .role("button")
                .label("+")
                .focusable(true)
                .size(22.0, 22.0)
                .radius(radius::SM)
                .center()
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .on_press(|s: &mut State, _tx: &mut Tx| {
                    s.ui.preview_zoom = (s.ui.preview_zoom * 1.25).clamp(0.25, 8.0);
                })
                .child(text("+").font(t.body_medium).color(p.ink)),
        )
        .child(
            el().key("preview-zoom-reset")
                .role("button")
                .label("100%")
                .focusable(true)
                .h(22.0)
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .on_press(|s: &mut State, _tx: &mut Tx| s.ui.preview_zoom = 1.0)
                .child(text("100%").font(t.caption).color(p.titanium)),
        );

    let content = if let Some(image) = s.thumb(item.id) {
        col()
            .key("preview-image-wrap")
            .w_full()
            .items_center()
            .px(4.0)
            .py(8.0)
            .child(
                el().key("preview-image")
                    .w(260.0 * zoom)
                    .h(180.0 * zoom)
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            )
    } else {
        let missing =
            if item.image_path.is_empty() || !std::path::Path::new(&item.image_path).exists() {
                I18nKey::PreviewImageMissing.text()
            } else {
                I18nKey::PreviewLoading.text()
            };
        col()
            .key("preview-image-loading")
            .w_full()
            .grow(1.0)
            .center()
            .child(text(missing.to_owned()).font(t.body).color(p.titanium_2))
    };

    let dims = if item.image_width > 0 && item.image_height > 0 {
        format!("{} × {}", item.image_width, item.image_height)
    } else {
        I18nKey::PreviewUnknownSize.text().to_owned()
    };

    col()
        .key("preview-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(controls)
        .child(text(dims).font(t.caption).color(p.titanium_2))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec::default())
                .child(content),
        )
}

fn files_body(p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let data = FileData::from_json(&item.file_data);
    let total = data.files.len();
    let mut list = col().key("preview-files").w_full().gap(4.0);
    for file in data.files.iter().take(MAX_FILE_ROWS) {
        let exists = !file.path.is_empty() && std::path::Path::new(&file.path).exists();
        list = list.child(
            row()
                .key(format!("preview-file-{}", file.name))
                .w_full()
                .px(8.0)
                .py(4.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(p.tile)
                .child(ui::glyph(
                    if file.is_dir {
                        &icons::FOLDER
                    } else {
                        &icons::FILE_TEXT
                    },
                    13.0,
                    if exists { p.titanium } else { p.ember },
                ))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(file.name.clone()).font(t.body).color(p.ink).truncate())
                        .child(
                            text(if exists {
                                file.path.clone()
                            } else {
                                format!("{} · {}", file.path, I18nKey::PreviewFileMissing.text())
                            })
                            .font(t.caption)
                            .color(if exists { p.titanium_2 } else { p.ember })
                            .truncate(),
                        ),
                ),
        );
    }
    if total > MAX_FILE_ROWS {
        list = list.child(
            text(
                I18nKey::PreviewFilesTruncated
                    .fmt(&[&MAX_FILE_ROWS.to_string(), &total.to_string()]),
            )
            .font(t.caption)
            .color(p.titanium_2),
        );
    }
    col()
        .key("preview-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .scroll_edge_fade(10.0)
        .child(list)
}
