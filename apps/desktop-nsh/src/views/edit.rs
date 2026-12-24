//! 编辑面板：新建条目 / 编辑现有条目，类型选择、编辑工具与保存取消。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{radius, space};
use crate::ui;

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

pub fn screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let editor = store::read(|rt| rt.editor.clone());
    let Some(editor) = editor else {
        return view()
            .flex_1()
            .items_center()
            .justify_center()
            .child(ui::action_button(
                p,
                s,
                I18nKey::SettingsBack.text(),
                false,
                false,
                true,
                store::editor_cancel,
            ))
            .into_element();
    };
    let is_new = editor.id.is_none();
    let title = if is_new {
        I18nKey::EditPanelTitleNew.text()
    } else {
        I18nKey::EditPanelTitle.text()
    };
    // 页面内输入用局部信号：数据刷新（列表/标题栏）不会重建这个输入框。
    let text_value = signal(editor.text.clone());
    let kind_value = signal(editor.kind.clone());
    view()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .px(px(space::MD * s))
                .h(px(44.0 * s))
                .border_b_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .child(
                    text("←")
                        .text_size(px(15.0 * s))
                        .text_color(p.ink_2)
                        .px(px(6.0 * s))
                        .py(px(4.0 * s))
                        .rounded(px(radius::SM * s))
                        .hover(move |style| style.bg(p.hover))
                        .on_press(store::editor_cancel),
                )
                .child(
                    text(title)
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(ui::action_button(
                    p,
                    s,
                    I18nKey::EditSave.text(),
                    true,
                    false,
                    true,
                    move || {
                        store::editor_save_with(
                            text_value.get_untracked(),
                            kind_value.get_untracked(),
                        );
                    },
                )),
        )
        .child(
            scroll().flex_1().min_h(px(0.0)).w_full().child(
                view()
                    .flex()
                    .flex_col()
                    .gap(px(space::MD * s))
                    .p(px(space::MD * s))
                    .child(dynamic(move || {
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0 * s))
                            .children(EDITOR_TYPES.into_iter().map(|(key, label)| {
                                let active = kind_value.get() == key;
                                ui::chip(p, s, label.text().to_owned(), active, move || {
                                    kind_value.set(key.to_owned());
                                    store::editor_set_kind(key);
                                })
                                .into_element()
                            }))
                    }))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0 * s))
                            .child(
                                text(I18nKey::EditTypeText.text())
                                    .text_size(px(10.5 * s))
                                    .text_color(p.ink_3),
                            )
                            .children(
                                [
                                    ("trim", I18nKey::EditTooltipTrim),
                                    ("url_decode", I18nKey::EditTooltipUrlDecode),
                                    ("base64_decode", I18nKey::EditTooltipBase64Decode),
                                    ("json_pretty", I18nKey::EditTooltipJsonFormat),
                                ]
                                .into_iter()
                                .map(|(tool, label)| {
                                    ui::chip(p, s, label.text().to_owned(), false, move || {
                                        let changed = store::editor_tool_text(
                                            tool,
                                            &text_value.get_untracked(),
                                        );
                                        text_value.set(changed.clone());
                                        store::editor_set_text(changed);
                                    })
                                    .into_element()
                                }),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .h(px(300.0 * s))
                            .rounded(px(radius::MD * s))
                            .bg(p.layer)
                            .border_1()
                            .border_color(p.stroke)
                            .p(px(space::SM * s))
                            .child(
                                input()
                                    .value(move || text_value.get())
                                    .on_change(move |value: &str| {
                                        text_value.set(value.to_owned());
                                        store::editor_set_text(value.to_owned());
                                    })
                                    .multiline(true)
                                    .placeholder(I18nKey::EditContentPlaceholder.text().to_owned())
                                    .placeholder_color(p.ink_3)
                                    .text_size(px(12.5 * s))
                                    .text_color(p.ink)
                                    .w_full()
                                    .h_full(),
                            ),
                    )
                    .child(
                        text(move || format!("{} chars", text_value.get().chars().count()))
                            .text_size(px(10.5 * s))
                            .text_color(p.ink_3),
                    ),
            ),
        )
        .into_element()
}
