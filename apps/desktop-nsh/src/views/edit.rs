//! 编辑面板：新建 / 编辑条目，类型选择、编辑工具、查找替换、分屏预览与外部编辑器。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::editor::{self, MdLineKind};
use crate::store;
use crate::theme::{Palette, radius, space};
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
    let existing_id = editor.id;
    let title = if is_new {
        I18nKey::EditPanelTitleNew.text()
    } else {
        I18nKey::EditPanelTitle.text()
    };
    let (initial_find, initial_replace) = store::editor_find_state();
    // 页面内输入用局部信号：数据刷新不会重建输入框。
    let text_value = signal(editor.text.clone());
    let kind_value = signal(editor.kind.clone());
    let find_query = signal(initial_find);
    let replace_query = signal(initial_replace);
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
                .when_some(existing_id, |row, _| {
                    row.child(dynamic(move || {
                        if kind_value.get() == "secret" {
                            return view().into_element();
                        }
                        ui::chip_with_id(
                            p,
                            s,
                            "edit-open-external",
                            I18nKey::CtxOpenText.text().to_owned(),
                            false,
                            move || {
                                store::editor_open_external(
                                    text_value.get_untracked(),
                                    kind_value.get_untracked(),
                                );
                            },
                        )
                        .into_element()
                    }))
                })
                .child(dynamic(move || {
                    let active = store::read(|rt| rt.editor_find_open);
                    ui::chip_with_id(
                        p,
                        s,
                        "edit-find-toggle",
                        I18nKey::EditTooltipFindReplace.text().to_owned(),
                        active,
                        store::editor_toggle_find,
                    )
                    .into_element()
                }))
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
        .child(dynamic(move || {
            if !store::read(|rt| rt.editor_find_open) {
                return view().into_element();
            }
            find_bar(p, s, text_value, find_query, replace_query).into_element()
        }))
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
                                ui::chip_with_id(
                                    p,
                                    s,
                                    &format!("edit-type-{key}"),
                                    label.text().to_owned(),
                                    active,
                                    move || {
                                        let current = text_value.get_untracked();
                                        let switched = store::editor_switch_kind(key, &current);
                                        kind_value.set(key.to_owned());
                                        if let Some(value) = switched {
                                            text_value.set(value);
                                        }
                                    },
                                )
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
                            )
                            .child(ui::chip_with_id(
                                p,
                                s,
                                "edit-extract-links",
                                I18nKey::ExtractLinks.text().to_owned(),
                                false,
                                move || {
                                    let text = text_value.get_untracked();
                                    let kind = kind_value.get_untracked();
                                    let html = (kind == "html").then_some(text.as_str());
                                    let links = clippi_core::core::links::extract_content(
                                        if html.is_some() { "" } else { &text },
                                        html,
                                    );
                                    if links.is_empty() {
                                        store::show_toast_info(I18nKey::ToastNoLinks.text());
                                        return;
                                    }
                                    let joined = links.join("\n");
                                    text_value.set(joined.clone());
                                    kind_value.set("plain_text".to_owned());
                                    store::editor_apply_content_and_kind(joined, "plain_text");
                                },
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0 * s))
                            .child(
                                text(if kind_value.get() == "html" {
                                    I18nKey::EditTypeHtml.text()
                                } else if kind_value.get() == "markdown" {
                                    I18nKey::EditTypeMarkdown.text()
                                } else {
                                    I18nKey::EditTypeText.text()
                                })
                                .text_size(px(10.5 * s))
                                .text_color(p.ink_3),
                            )
                            .when_some(editor.html_cache.clone(), |row, cache| {
                                row.child(
                                    text(format!("HTML · {}", cache.plain.chars().count()))
                                        .text_size(px(10.0 * s))
                                        .text_color(p.accent),
                                )
                            }),
                    )
                    .child(
                        view()
                            .w_full()
                            .h(move || {
                                if editor::is_rich_editor_type(&kind_value.get()) {
                                    px(210.0 * s)
                                } else {
                                    px(320.0 * s)
                                }
                            })
                            .rounded(px(radius::MD * s))
                            .bg(p.layer)
                            .border_1()
                            .border_color(p.stroke)
                            .p(px(space::SM * s))
                            .child(
                                input()
                                    .test_id("edit-content")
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
                    .child(dynamic(move || {
                        if !editor::is_rich_editor_type(&kind_value.get()) {
                            return view().into_element();
                        }
                        let kind = kind_value.get();
                        let source = text_value.get();
                        let preview = preview_body(p, s, &kind, &source);
                        view()
                            .flex()
                            .flex_col()
                            .gap(px(6.0 * s))
                            .child(
                                view()
                                    .w_full()
                                    .h(px(4.0 * s))
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        view()
                                            .w(px(32.0 * s))
                                            .h(px(3.0 * s))
                                            .rounded(px(radius::SM * s))
                                            .bg(p.stroke),
                                    ),
                            )
                            .child(
                                view()
                                    .w_full()
                                    .rounded(px(radius::MD * s))
                                    .bg(p.flyout)
                                    .border_1()
                                    .border_color(p.stroke)
                                    .p(px(space::SM * s))
                                    .child(scroll().max_h(px(240.0 * s)).w_full().child(preview)),
                            )
                            .into_element()
                    }))
                    .child(
                        text(move || {
                            I18nKey::EditCharCount.fmt(&[&text_value
                                .get()
                                .chars()
                                .count()
                                .to_string()])
                        })
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3),
                    ),
            ),
        )
        .into_element()
}

fn find_bar(
    p: Palette,
    s: f32,
    text_value: Signal<String>,
    find_query: Signal<String>,
    replace_query: Signal<String>,
) -> impl IntoElement {
    let replace_all = move || {
        let text = text_value.get_untracked();
        let query = find_query.get_untracked();
        let replacement = replace_query.get_untracked();
        if let Some(updated) = store::editor_replace_all(&text, &query, &replacement) {
            text_value.set(updated);
        }
    };
    view()
        .flex_none()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .px(px(space::MD * s))
        .py(px(space::SM * s))
        .bg(p.layer)
        .border_b_1()
        .border_color(p.stroke)
        .child(find_field(
            p,
            s,
            input()
                .test_id("edit-find-query")
                .value(move || find_query.get())
                .on_change(move |value: &str| {
                    find_query.set(value.to_owned());
                    store::set_editor_find_state(value.to_owned(), replace_query.get_untracked());
                })
                .on_submit(move |_: &str| replace_all())
                .auto_focus(true)
                .placeholder(I18nKey::EditFindPlaceholder.text().to_owned()),
        ))
        .child(find_field(
            p,
            s,
            input()
                .test_id("edit-replace-query")
                .value(move || replace_query.get())
                .on_change(move |value: &str| {
                    replace_query.set(value.to_owned());
                    store::set_editor_find_state(find_query.get_untracked(), value.to_owned());
                })
                .on_submit(move |_: &str| replace_all())
                .placeholder(I18nKey::EditReplacePlaceholder.text().to_owned()),
        ))
        .child(ui::chip_with_id(
            p,
            s,
            "edit-replace-all",
            I18nKey::EditReplaceAll.text().to_owned(),
            true,
            replace_all,
        ))
}

fn find_field(p: Palette, s: f32, field: impl IntoElement) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.0))
        .h(px(28.0 * s))
        .flex_row()
        .items_center()
        .px(px(space::SM * s))
        .rounded(px(radius::MD * s))
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .child(field)
}

pub(crate) fn preview_body(p: Palette, s: f32, kind: &str, source: &str) -> AnyElement {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return view()
            .w_full()
            .items_center()
            .justify_center()
            .py(px(space::LG * s))
            .child(
                text(I18nKey::PreviewEmpty.text())
                    .text_size(px(11.5 * s))
                    .text_color(p.ink_3),
            )
            .into_element();
    }
    if kind == "markdown" {
        let lines = editor::markdown_lines(source);
        let mut column = view().flex().flex_col().gap(px(4.0 * s));
        for line in lines.into_iter().take(240) {
            match line.kind {
                MdLineKind::Blank => {
                    column = column.child(view().h(px(4.0 * s)));
                }
                MdLineKind::Heading(level) => {
                    let size = match level {
                        1 => 17.0,
                        2 => 15.0,
                        3 => 13.5,
                        _ => 12.5,
                    };
                    column = column.child(
                        text(line.text)
                            .text_size(px(size * s))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.ink),
                    );
                }
                MdLineKind::Bullet => {
                    column = column.child(
                        view()
                            .flex_row()
                            .items_start()
                            .gap(px(6.0 * s))
                            .child(text("•").text_size(px(12.5 * s)).text_color(p.accent))
                            .child(
                                text(line.text)
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(12.0 * s))
                                    .text_color(p.ink),
                            ),
                    );
                }
                MdLineKind::Quote => {
                    column = column.child(
                        view()
                            .flex_row()
                            .gap(px(6.0 * s))
                            .child(view().w(px(2.0 * s)).bg(p.accent))
                            .child(
                                text(line.text)
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(12.0 * s))
                                    .text_color(p.ink_2),
                            ),
                    );
                }
                MdLineKind::Code => {
                    column = column.child(
                        text(line.text)
                            .text_size(px(11.0 * s))
                            .text_color(p.ink_2)
                            .px(px(6.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .bg(p.hover),
                    );
                }
                MdLineKind::Text => {
                    column =
                        column.child(text(line.text).text_size(px(12.0 * s)).text_color(p.ink));
                }
            }
        }
        return column.into_element();
    }
    let visible = if kind == "html" {
        editor::html_preview_text(source)
    } else {
        source.to_owned()
    };
    let mut column = view().flex().flex_col().gap(px(4.0 * s));
    for line in visible.lines().take(240) {
        column = column.child(
            text(line.to_owned())
                .text_size(px(12.0 * s))
                .text_color(p.ink),
        );
    }
    column.into_element()
}
