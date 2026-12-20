//! 编辑面板：编辑器 + 类型下拉 + 工具条（提取链接 / URL 解码 / Base64 解码 / 格式化 JSON /
//! 清洗文本 / 查找替换）+ Markdown·HTML 分屏预览 + 取消 / 保存。

use clippi_core::core::edit_tools;
use clippi_core::core::find_replace::replace_all;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::links;
use rune::{El, Tx, col, el, row, text, text_input};

use crate::state::{EditSession, State};
use crate::theme::{Palette, Typography, radius, space};
use crate::ui::{self, icons};

/// 编辑面板的 10 种类型（id 与 gpui 壳 `TYPE_OPTIONS` 一致）。
const EDITOR_TYPES: [(&str, I18nKey); 10] = [
    ("plain_text", I18nKey::EditTypeText),
    ("markdown", I18nKey::EditTypeMarkdown),
    ("html", I18nKey::EditTypeHtml),
    ("rtf", I18nKey::EditTypeRtf),
    ("link", I18nKey::EditTypeUrl),
    ("path", I18nKey::EditTypePath),
    ("color", I18nKey::EditTypeColor),
    ("email", I18nKey::EditTypeEmail),
    ("phone", I18nKey::EditTypePhone),
    ("secret", I18nKey::EditTypeSecret),
];

fn type_label(editor_type: &str) -> &'static str {
    EDITOR_TYPES
        .iter()
        .find(|(id, _)| *id == editor_type)
        .map(|(_, key)| key.text())
        .unwrap_or(I18nKey::EditTypeText.text())
}

pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let Some(edit) = s.ui.edit.as_ref() else {
        return col().key("edit-view").w_full().grow(1.0);
    };
    let title = if edit.is_new {
        I18nKey::EditPanelTitleNew.text()
    } else {
        I18nKey::EditPanelTitle.text()
    };
    let header = row()
        .key("edit-header")
        .w_full()
        .h(36.0)
        .gap(6.0)
        .center_y()
        .child(
            el().key("edit-back")
                .role("button")
                .label(I18nKey::EditTooltipBack.text().to_owned())
                .help(I18nKey::EditTooltipBack.text().to_owned())
                .focusable(true)
                .size(28.0, 28.0)
                .radius(radius::PILL)
                .center()
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .hover_fill(p.glass_hover)
                .on_press(|s: &mut State, _tx: &mut Tx| {
                    let auto = s.app.settings.edit_auto_save;
                    s.close_editor(auto);
                })
                .child(ui::glyph(&icons::ARROW_LEFT, 15.0, p.ink)),
        )
        .child(text(title.to_owned()).font(t.title).color(p.ink).grow(1.0));

    let toolbar = row()
        .key("edit-toolbar")
        .w_full()
        .h(26.0)
        .gap(4.0)
        .center_y()
        .child(type_chip(edit, p, t))
        .child(el().grow(1.0))
        .child(tool(
            p,
            "edit-extract",
            &icons::LINK,
            I18nKey::ExtractLinks.text(),
            extract_links,
        ))
        .child(tool(
            p,
            "edit-find",
            &icons::SEARCH,
            I18nKey::EditTooltipFindReplace.text(),
            |s| {
                if let Some(edit) = s.ui.edit.as_mut() {
                    edit.find_open = !edit.find_open;
                }
            },
        ))
        .child(tool(
            p,
            "edit-url",
            &icons::LINK,
            I18nKey::EditTooltipUrlDecode.text(),
            url_decode,
        ))
        .child(tool(
            p,
            "edit-base64",
            &icons::FILES,
            I18nKey::EditTooltipBase64Decode.text(),
            base64_decode,
        ))
        .child(tool(
            p,
            "edit-json",
            &icons::FILE_TEXT,
            I18nKey::EditTooltipJsonFormat.text(),
            format_json,
        ))
        .child(tool(
            p,
            "edit-trim",
            &icons::ERASER,
            I18nKey::EditTooltipTrim.text(),
            trim_text,
        ));

    let mut body = col().w_full().grow(1.0).min_h(0.0).gap(6.0);
    if edit.find_open {
        body = body.child(find_bar(p, t, edit));
    }

    let editor = text_input(&edit.text, t.body)
        .key("edit-text")
        .role("textbox")
        .label(I18nKey::EditContentPlaceholder.text().to_owned())
        .placeholder(I18nKey::EditContentPlaceholder.text(), p.titanium_2)
        .color(p.ink)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .return_inserts_newline(true)
        .on_edit(|s: &mut State| match s.ui.edit.as_mut() {
            Some(edit) => &mut edit.text,
            None => unreachable!("editor is only built for an open session"),
        });
    let editor_box = col()
        .grow(1.0)
        .min_h(0.0)
        .padding(8.0)
        .radius(radius::CARD)
        .fill(p.control)
        .border(1.0, p.hairline)
        .child(editor);

    let has_preview = matches!(edit.editor_type.as_str(), "markdown" | "html");
    if has_preview {
        let preview = preview_text(edit);
        body = body.child(
            row()
                .key("edit-split")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(6.0)
                .child(editor_box.grow(3.0))
                .child(
                    col()
                        .key("edit-preview")
                        .grow(2.0)
                        .min_h(0.0)
                        .padding(8.0)
                        .radius(radius::CARD)
                        .fill(p.tile)
                        .border(1.0, p.hairline)
                        .child(text(preview).font(t.body).color(p.ink).wrap()),
                ),
        );
    } else {
        body = body.child(editor_box);
    }

    let footer = row()
        .key("edit-footer")
        .w_full()
        .h(32.0)
        .gap(8.0)
        .justify_end()
        .center_y()
        .child(
            el().key("edit-cancel")
                .role("button")
                .label(I18nKey::BtnCancel.text().to_owned())
                .h(28.0)
                .px(14.0)
                .radius(radius::PILL)
                .center()
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .hover_fill(p.glass_hover)
                .on_press(|s: &mut State, _tx: &mut Tx| s.close_editor(false))
                .child(
                    text(I18nKey::BtnCancel.text().to_owned())
                        .font(t.body_medium)
                        .color(p.ink),
                ),
        )
        .child(
            el().key("edit-save")
                .role("button")
                .label(I18nKey::EditSave.text().to_owned())
                .h(28.0)
                .px(14.0)
                .radius(radius::PILL)
                .center()
                .fill(p.primary_glass())
                .on_press(|s: &mut State, _tx: &mut Tx| {
                    s.save_editor();
                })
                .child(
                    text(I18nKey::EditSave.text().to_owned())
                        .font(t.body_medium)
                        .color(p.on_primary_glass()),
                ),
        );

    let mut view = col()
        .key("edit-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::LG)
        .pt(4.0)
        .pb(8.0)
        .gap(6.0)
        .child(header)
        .child(toolbar)
        .child(body)
        .child(footer);

    if edit.type_open {
        let list = dropdown(p, t, window_width);
        view = view
            .child(
                el().key("edit-type-backdrop")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .on_press(|s: &mut State, _tx: &mut Tx| {
                        if let Some(edit) = s.ui.edit.as_mut() {
                            edit.type_open = false;
                        }
                    }),
            )
            .child(list);
    }
    view
}

fn type_chip(edit: &EditSession, p: &Palette, t: &Typography) -> El {
    let label = type_label(&edit.editor_type);
    row()
        .key("edit-type")
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(radius::SM)
        .fill(p.accent_soft())
        .border(1.0, p.hairline)
        .hover_fill(p.accent_soft())
        .on_press(|s: &mut State, _tx: &mut Tx| {
            if let Some(edit) = s.ui.edit.as_mut() {
                edit.type_open = !edit.type_open;
            }
        })
        .child(text(label.to_owned()).font(t.caption).color(p.accent))
        .child(ui::glyph(&icons::CHEVRON_DOWN, 11.0, p.accent))
}

fn dropdown(p: &Palette, t: &Typography, _window_width: f32) -> El {
    let mut list = col()
        .key("edit-type-menu")
        .absolute(12.0, 74.0)
        .w(132.0)
        .padding(4.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(crate::theme::over(p.air, p.flyout))
        .border(1.0, p.hairline);
    for (id, key) in EDITOR_TYPES {
        let label = key.text();
        list = list.child(
            el().key(format!("edit-type-{id}"))
                .role("button")
                .label(label.to_owned())
                .focusable(true)
                .h(26.0)
                .w_full()
                .px(8.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.on_card(p.press))
                .on_press(move |s: &mut State, _tx: &mut Tx| s.set_editor_type(id))
                .child(text(label.to_owned()).font(t.body).color(p.ink)),
        );
    }
    list
}

fn tool(
    p: &Palette,
    key: &'static str,
    icon: &'static rune::Icon,
    name: &str,
    action: fn(&mut State),
) -> El {
    el().key(key)
        .role("button")
        .label(name.to_owned())
        .help(name.to_owned())
        .focusable(true)
        .size(24.0, 24.0)
        .radius(radius::SM)
        .center()
        .fill(p.glass)
        .border(1.0, p.glass_rim)
        .hover_fill(p.glass_hover)
        .on_press(move |s: &mut State, _tx: &mut Tx| action(s))
        .child(ui::glyph(icon, 13.0, p.titanium))
}

fn find_bar(p: &Palette, t: &Typography, edit: &EditSession) -> El {
    let find = text_input(&edit.find, t.body)
        .key("edit-find-input")
        .role("textbox")
        .label(I18nKey::EditFindPlaceholder.text().to_owned())
        .placeholder(I18nKey::EditFindPlaceholder.text(), p.titanium_2)
        .color(p.ink)
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .on_edit(|s: &mut State| match s.ui.edit.as_mut() {
            Some(edit) => &mut edit.find,
            None => unreachable!("find bar is only built for an open session"),
        });
    let replace = text_input(&edit.replace, t.body)
        .key("edit-replace-input")
        .role("textbox")
        .label(I18nKey::EditReplacePlaceholder.text().to_owned())
        .placeholder(I18nKey::EditReplacePlaceholder.text(), p.titanium_2)
        .color(p.ink)
        .grow(1.0)
        .min_w(0.0)
        .h(24.0)
        .on_edit(|s: &mut State| match s.ui.edit.as_mut() {
            Some(edit) => &mut edit.replace,
            None => unreachable!("find bar is only built for an open session"),
        })
        .on_submit(|s: &mut State, _tx: &mut Tx| replace_all_now(s));
    row()
        .key("edit-find-bar")
        .w_full()
        .h(28.0)
        .gap(4.0)
        .center_y()
        .child(field(p, find))
        .child(field(p, replace))
        .child(
            el().key("edit-replace-all")
                .role("button")
                .label(I18nKey::EditReplaceAll.text().to_owned())
                .focusable(true)
                .h(24.0)
                .px(10.0)
                .radius(radius::SM)
                .center()
                .fill(p.accent_soft())
                .on_press(|s: &mut State, _tx: &mut Tx| replace_all_now(s))
                .child(
                    text(I18nKey::EditReplaceAll.text().to_owned())
                        .font(t.caption)
                        .color(p.accent),
                ),
        )
}

fn field(p: &Palette, input: El) -> El {
    row()
        .grow(1.0)
        .min_w(0.0)
        .h(26.0)
        .px(6.0)
        .radius(radius::MD)
        .fill(p.control)
        .border(1.0, p.hairline)
        .child(input)
}

fn with_text(s: &mut State, change: impl FnOnce(&str) -> Option<String>) {
    let Some(edit) = s.ui.edit.as_mut() else {
        return;
    };
    if let Some(next) = change(&edit.text.text) {
        edit.text.replace_text(next);
    }
}

fn extract_links(s: &mut State) {
    let urls =
        s.ui.edit
            .as_ref()
            .map(|edit| links::extract(&edit.text.text))
            .unwrap_or_default();
    if urls.is_empty() {
        s.show_toast(I18nKey::ToastNoLinks.text(), false);
        return;
    }
    if let Some(edit) = s.ui.edit.as_mut() {
        edit.text.replace_text(urls.join("\n"));
        edit.editor_type = "plain_text".to_owned();
    }
}

fn url_decode(s: &mut State) {
    with_text(s, |text| Some(edit_tools::url_decode(text)));
}

fn base64_decode(s: &mut State) {
    with_text(s, |text| Some(edit_tools::decode_base64(text)));
}

fn format_json(s: &mut State) {
    with_text(s, |text| Some(edit_tools::json_format(text)));
}

fn trim_text(s: &mut State) {
    with_text(s, |text| Some(edit_tools::trim_text(text)));
}

fn replace_all_now(s: &mut State) {
    let Some(edit) = s.ui.edit.as_mut() else {
        return;
    };
    let query = edit.find.text.clone();
    if query.is_empty() {
        return;
    }
    let (next, count, _) = replace_all(&edit.text.text, &query, &edit.replace.text);
    if count > 0 {
        edit.text.replace_text(next);
    }
    let message = I18nKey::EditReplaceDone.fmt(&[&count.to_string()]);
    s.show_toast(message, false);
}

fn preview_text(edit: &EditSession) -> String {
    match edit.editor_type.as_str() {
        "html" => clippi_core::core::html_text::visible_text(&edit.text.text),
        _ => edit.text.text.clone(),
    }
}
