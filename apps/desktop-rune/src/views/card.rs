//! 列表卡片：头部（类型图标 + 类型名 + 置顶 / 时间）、内容（按类型渲染）、备注与标签胶囊、左侧色条。
//!
//! 全部内容种类：文本 / 富文本 / 图片 / 文件 / 链接 / 路径 / 邮箱 / 电话 / 密钥 / 颜色 / 二维码 / 待写入图片。

use std::path::Path;

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{
    ClipboardItem, ContentType, DisplayKind, FileData, format_card_time, path_is_native, url_path,
    url_site_name,
};
use rune::{Color, El, Icon, SurfaceFit, Tx, el, row, text, text_input};

use crate::actions::{self, Action};
use crate::state::{
    State, apply_card_click, hover_select, is_pending_image, open_card_menu, rich_of,
};
use crate::theme::{Palette, Typography, mix, radius};
use crate::ui::{self, icons};

/// 卡片水平内边距。
const CARD_PX: f32 = 10.0;
/// 卡片垂直内边距。
const CARD_PY: f32 = 8.0;
/// 卡片缩略图高度。
const THUMB_HEIGHT: f32 = 120.0;
/// 文件行最多展示条数。
const MAX_FILE_ROWS: usize = 4;
/// 文本预览最多字符数（gpui 壳 `PLAIN_PREVIEW_CHARS` 同档）。
const PREVIEW_CHARS: usize = 300;

/// 列表虚拟化的行高估计（按卡片高度设置与字号缩放）。
pub fn estimated_row_height(mode: &str, scale: f32) -> f32 {
    let base = match mode {
        "low" => 76.0,
        "high" => 168.0,
        _ => 104.0,
    };
    base * scale.clamp(0.9, 1.3)
}

/// 文本预览行数上限（按卡片高度设置）。
fn preview_lines(mode: &str) -> usize {
    match mode {
        "low" => 2,
        "high" => 8,
        _ => 3,
    }
}

/// 头部类型图标与名称（对齐 gpui 壳 `type_label` 的命名）。
fn type_badge(item: &ClipboardItem) -> (&'static Icon, &'static str) {
    match item.display_kind() {
        DisplayKind::Html => (&icons::FILE_TEXT, "HTML"),
        DisplayKind::Markdown => (&icons::FILE_TEXT, "MD"),
        DisplayKind::Rtf => (&icons::FILE_TEXT, "RTF"),
        DisplayKind::Email => (&icons::MAIL, "Email"),
        DisplayKind::Phone => (&icons::PHONE, "Phone"),
        DisplayKind::Link => (&icons::LINK, "URL"),
        DisplayKind::Path => (&icons::FOLDER, "Path"),
        DisplayKind::Color => (&icons::PALETTE, "Color"),
        DisplayKind::Secret => (&icons::KEY_ROUND, "Key"),
        DisplayKind::File => (&icons::FILES, "File"),
        DisplayKind::Image => (&icons::IMAGE, "Image"),
        DisplayKind::PlainText => (&icons::TYPE, "Text"),
    }
}

pub fn view(s: &State, index: usize) -> El {
    let item = &s.app.items[index];
    let p = &s.theme.palette;
    let t = &s.theme.typography;
    let selected = s.is_selected(item.id);
    let hovered = s.ui.hovered_id == Some(item.id);

    let mut card = rune::col()
        .key(format!("card-{}", item.id))
        .w_full()
        .px(CARD_PX)
        .py(CARD_PY)
        .gap(4.0)
        .radius(radius::CARD)
        .fill(card_fill(p, selected, hovered))
        .border(1.0, card_border(p, selected))
        .child(header(s, p, t, item))
        .child(content(s, p, t, item));

    if !item.note.is_empty() || !item.tags.is_empty() {
        card = card.child(pills(p, t, item));
    }
    if let Some(bar) = edge_bar(p, item) {
        card = card.child(bar);
    }

    let id = item.id;
    card = card
        .on_hover_change(move |s: &mut State, hovered: bool, _tx: &mut Tx| {
            if hovered {
                s.hover_item(Some(id));
                hover_select(s, id);
            } else if s.ui.hovered_id == Some(id) {
                s.hover_item(None);
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            apply_card_click(s, id, crate::actions::CardModifier::None, tx);
        })
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            crate::state::apply_card_double_click(s, id, tx);
        })
        .on_middle_press(move |s: &mut State, tx: &mut Tx| {
            crate::state::apply_card_middle_click(s, id, tx);
        })
        .on_secondary_press(
            move |s: &mut State, press: rune::PointerPress, _tx: &mut Tx| {
                open_card_menu(s, id, press.x, press.y);
            },
        );
    // 主修饰键 / Shift 单击：走同一点击矩阵（不同平台的主修饰位各注册一份）。
    for mods in crate::state::PRIMARY_CLICK_MODS {
        card = card.on_press_with(mods, move |s: &mut State, tx: &mut Tx| {
            apply_card_click(s, id, crate::actions::CardModifier::Primary, tx);
        });
    }
    card.on_press_with(
        crate::state::SHIFT_CLICK_MODS,
        move |s: &mut State, tx: &mut Tx| {
            apply_card_click(s, id, crate::actions::CardModifier::Shift, tx);
        },
    )
}

fn card_fill(p: &Palette, selected: bool, hovered: bool) -> Color {
    if selected {
        p.on_card(p.accent_soft())
    } else if hovered {
        p.on_card(p.hover)
    } else {
        p.card()
    }
}

fn card_border(p: &Palette, selected: bool) -> Color {
    if selected {
        mix(p.hairline, p.accent, 0.55)
    } else {
        p.hairline
    }
}

/// 左侧 3px 色条：置顶（强调色）> 收藏（收藏色）。
fn edge_bar(p: &Palette, item: &ClipboardItem) -> Option<El> {
    let color = if item.pinned {
        p.accent
    } else if item.is_favorite {
        p.fav
    } else {
        return None;
    };
    Some(
        el().key("card-edge")
            .pin(Some(0.0), Some(4.0), None, Some(4.0))
            .w(3.0)
            .radius(radius::PILL)
            .fill(color),
    )
}

fn header(s: &State, p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let (icon, label) = type_badge(item);
    let time_source = if s.app.settings.sort_by_created {
        &item.created_at
    } else {
        &item.updated_at
    };
    let mut head = row().key("card-head").w_full().h(20.0).gap(6.0).center_y();
    if s.ui.selected_ids.len() > 1
        && let Some(position) = s.selection_position(item.id)
    {
        head = head.child(
            el().key("card-order")
                .size(16.0, 16.0)
                .radius(radius::PILL)
                .fill(p.accent)
                .center()
                .child(
                    text(position.to_string())
                        .font(t.caption)
                        .color(p.on_accent),
                ),
        );
    }
    head = head
        .child(ui::glyph(icon, 14.0, p.titanium))
        .child(text(label).font(t.caption).color(p.titanium))
        .child(el().grow(1.0));
    if s.ui.hovered_id == Some(item.id) && s.ui.panel.is_none() {
        head = head.child(hover_toolbar(s, p, t, item));
    }
    if item.is_favorite {
        head = head.child(ui::glyph(&icons::STAR_FILLED, 12.0, p.fav));
    }
    if item.pinned {
        head = head.child(ui::glyph(&icons::PIN, 12.0, p.accent));
    }
    head.child(
        text(format_card_time(time_source))
            .font(t.caption)
            .color(p.titanium_2),
    )
}

/// 悬停工具条：单条 / 批量（多选且悬停项已选时）。
fn hover_toolbar(s: &State, p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let batch = s.ui.selected_ids.len() > 1 && s.is_selected(item.id);
    let buttons = if batch {
        actions::batch_toolbar(s, s.ui.selected_ids.len())
    } else {
        actions::single_toolbar(s, item)
    };
    let id = Some(item.id);
    let _ = t;
    let mut bar = row().key("card-toolbar").gap(2.0).center_y();
    for (index, (action, icon, tooltip, danger)) in buttons.into_iter().enumerate() {
        let target = if matches!(
            action,
            Action::BatchPaste
                | Action::MergeSelected
                | Action::BatchTag
                | Action::BatchPin
                | Action::BatchFav
                | Action::BatchDelete
        ) {
            None
        } else {
            id
        };
        let color = if danger { p.ember } else { p.titanium };
        bar = bar.child(
            el().key(format!("toolbar-{index}"))
                .role("button")
                .label(tooltip.clone())
                .help(tooltip)
                .focusable(true)
                .size(20.0, 20.0)
                .radius(radius::SM)
                .center()
                .hover_fill(p.on_card(p.press))
                .press_fill(p.press)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if action == Action::Preview {
                        // 「更多」钮：打开卡片菜单而不是直接预览
                        if let Some(item) = s.app.items.iter().find(|i| Some(i.id) == target) {
                            let entries = actions::card_more_menu(item);
                            s.ui.panel = Some(crate::state::Panel::Menu {
                                items: entries,
                                x: 0.0,
                                y: 96.0,
                                target,
                            });
                        }
                        return;
                    }
                    actions::dispatch(s, action, target, tx);
                })
                .child(ui::glyph(icon, 13.0, color)),
        );
    }
    bar
}

fn content(s: &State, p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    if let Some(crate::state::Panel::NoteEdit { id, .. }) = s.ui.panel.as_ref()
        && *id == item.id
    {
        return note_editor(s, p, t);
    }
    if is_pending_image(item) {
        return image_placeholder(p, t, I18nKey::ListNoItems.text());
    }
    match item.content_type {
        ContentType::Image => image_content(s, p, item),
        ContentType::File => files_content(p, t, item),
        ContentType::PlainText | ContentType::RichText => text_content(s, p, t, item),
    }
}

/// 内联备注编辑：输入框（Enter 提交）+ 对勾按钮。
fn note_editor(s: &State, p: &Palette, t: &Typography) -> El {
    let Some(crate::state::Panel::NoteEdit { text, .. }) = s.ui.panel.as_ref() else {
        return el();
    };
    let input = text_input(text, t.body)
        .key("note-input")
        .role("textbox")
        .label(I18nKey::ListNotePlaceholder.text().to_owned())
        .placeholder(I18nKey::ListNotePlaceholder.text(), p.titanium_2)
        .color(p.ink)
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .on_edit(|s: &mut State| match s.ui.panel.as_mut() {
            Some(crate::state::Panel::NoteEdit { text, .. }) => text.as_mut(),
            _ => unreachable!("note editor is only built for an open note edit"),
        })
        .on_submit(|s: &mut State, _tx: &mut Tx| s.commit_note_edit());
    row()
        .key("note-editor")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .radius(radius::SM)
                .fill(p.control)
                .border(1.0, p.hairline)
                .child(input),
        )
        .child(ui::glyph_button(
            p,
            "note-confirm",
            &icons::CHECK,
            I18nKey::DialogConfirm.text(),
            |s: &mut State, _tx: &mut rune::Tx| {
                s.commit_note_edit();
            },
        ))
}

fn preview_text(item: &ClipboardItem) -> String {
    item.full_text.chars().take(PREVIEW_CHARS).collect()
}

fn text_content(s: &State, p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let lines = preview_lines(&s.app.settings.card_height_mode);
    match item.display_kind() {
        DisplayKind::Link => {
            let site = url_site_name(&item.full_text);
            let path = url_path(&item.full_text);
            let title = rich_of(item).page_title.unwrap_or_default();
            let trailing = if title.is_empty() { path } else { title };
            row()
                .key("card-link")
                .w_full()
                .gap(0.0)
                .center_y()
                .child(text(site).font(t.body_medium).color(p.ink))
                .child(
                    text(format!(" - {trailing}"))
                        .font(t.body)
                        .color(p.titanium)
                        .truncate(),
                )
        }
        DisplayKind::Path => {
            let full = item.full_text.trim();
            let leaf = Path::new(full)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| full.to_owned());
            let mut line = row()
                .key("card-path")
                .w_full()
                .gap(6.0)
                .center_y()
                .child(text(leaf).font(t.body_medium).color(p.ink).truncate());
            if !path_is_native(full) {
                line = line.child(ui::meta_pill(p, t, "Foreign", p.warn));
            }
            line.child(
                text(full.to_owned())
                    .font(t.caption)
                    .color(p.titanium_2)
                    .truncate()
                    .grow(1.0),
            )
        }
        DisplayKind::Email | DisplayKind::Phone | DisplayKind::Secret => {
            // 隐私类型在预览里脱敏（复制 / 粘贴仍取原文）。
            let masked = clippi_core::core::secret::sensitive_preview_to_text_with_types(
                &item.full_text,
                &item.meta_type,
                &s.app.settings.privacy_protection_types,
            );
            text(masked)
                .key("card-sensitive")
                .font(t.body_medium)
                .color(p.ink)
                .truncate()
        }
        DisplayKind::Color => text(item.full_text.clone())
            .key("card-color")
            .font(t.body_medium)
            .color(p.ink),
        _ => text(preview_text(item))
            .key("card-text")
            .font(t.body)
            .color(p.ink)
            .wrap()
            .max_lines(lines),
    }
}

fn image_content(s: &State, p: &Palette, item: &ClipboardItem) -> El {
    let Some(image) = s.thumb(item.id) else {
        return image_placeholder(p, &s.theme.typography, "");
    };
    // 二维码图片用 Contain（完整可扫），其余裁切铺满。
    let fit = if rich_of(item).qr_text.is_some() {
        SurfaceFit::Fit
    } else {
        SurfaceFit::Fill
    };
    el().key("card-image")
        .w_full()
        .h(THUMB_HEIGHT)
        .radius(radius::MD)
        .clip_rounded(radius::MD)
        .pixels_fit(image.pixels(), fit)
}

fn image_placeholder(p: &Palette, t: &Typography, caption: &str) -> El {
    row()
        .key("card-image-placeholder")
        .w_full()
        .h(44.0)
        .gap(6.0)
        .center()
        .radius(radius::MD)
        .fill(p.tile)
        .child(ui::glyph(&icons::IMAGE, 16.0, p.titanium_2))
        .child(text(caption.to_owned()).font(t.caption).color(p.titanium_2))
}

fn files_content(p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let data = FileData::from_json(&item.file_data);
    let mut list = rune::col().key("card-files").w_full().gap(2.0);
    if data.files.is_empty() {
        return text(item.full_text.clone())
            .key("card-files-text")
            .font(t.body)
            .color(p.ink)
            .truncate();
    }
    for file in data.files.iter().take(MAX_FILE_ROWS) {
        let icon = if file.is_dir {
            &icons::FOLDER
        } else {
            &icons::FILE_TEXT
        };
        list = list.child(
            row()
                .key(format!("card-file-{}", file.name))
                .w_full()
                .h(20.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(p.tile)
                .px(6.0)
                .child(ui::glyph(icon, 12.0, p.titanium))
                .child(text(file.name.clone()).font(t.body).color(p.ink).truncate()),
        );
    }
    let hidden = data.files.len().saturating_sub(MAX_FILE_ROWS);
    if hidden > 0 {
        list = list.child(
            text(format!("+{hidden}"))
                .font(t.caption)
                .color(p.titanium_2),
        );
    }
    list
}

fn pills(p: &Palette, t: &Typography, item: &ClipboardItem) -> El {
    let mut row = row().key("card-pills").w_full().h(18.0).gap(4.0).center_y();
    for tag in item.tags.iter().take(2) {
        row = row.child(ui::meta_pill(p, t, tag.name.clone(), p.titanium));
    }
    let hidden_tags = item.tags.len().saturating_sub(2);
    if hidden_tags > 0 {
        row = row.child(ui::meta_pill(p, t, format!("+{hidden_tags}"), p.titanium_2));
    }
    if !item.note.is_empty() {
        row = row.child(
            text(item.note.clone())
                .font(t.caption)
                .color(p.titanium)
                .truncate()
                .grow(1.0),
        );
    }
    row
}
