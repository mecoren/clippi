//! 同步后端新增/编辑浮层：类型选择、本地文件夹/WebDAV 表单、测试连接与保存。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::services::backends::local_folder::detect_presets;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

#[derive(Clone, Copy)]
enum BackendField {
    Name,
    Folder,
    Url,
    WebdavPath,
    Username,
    Password,
}

fn form_input(
    p: Palette,
    s: f32,
    id: &str,
    placeholder: String,
    field: BackendField,
    value: Signal<String>,
    masked: bool,
) -> impl IntoElement {
    view()
        .w_full()
        .h(px(28.0 * s))
        .flex_row()
        .items_center()
        .px(px(space::SM * s))
        .rounded(px(radius::MD * s))
        .bg(p.hover)
        .border_1()
        .border_color(p.stroke)
        .child(
            input()
                .test_id(id)
                .value(move || value.get())
                .on_change(move |text: &str| {
                    value.set(text.to_owned());
                    let text = text.to_owned();
                    store::update_backend_form(move |form| match field {
                        BackendField::Name => form.name = text.to_owned(),
                        BackendField::Folder => form.folder_path = text.to_owned(),
                        BackendField::Url => form.root_url = text.to_owned(),
                        BackendField::WebdavPath => form.webdav_path = text.to_owned(),
                        BackendField::Username => form.username = text.to_owned(),
                        BackendField::Password => form.password = text.to_owned(),
                    });
                })
                .masked(masked)
                .placeholder(placeholder)
                .placeholder_color(p.ink_3)
                .text_size(px(12.0 * s))
                .text_color(p.ink)
                .flex_1()
                .min_w(px(0.0)),
        )
}

fn field_label(p: Palette, s: f32, key: I18nKey) -> impl IntoElement {
    text(key.text()).text_size(px(10.5 * s)).text_color(p.ink_2)
}

pub fn overlay(p: Palette, s: f32) -> AnyElement {
    let Some(editor) = store::read(|rt| rt.backend_editor.clone()) else {
        return view().into_element();
    };
    let form = store::backend_form();
    let editing = editor.edit_id.is_some();
    let backend_type = editor.backend_type.clone();
    let select_step = backend_type.is_empty();
    let title = if editing {
        I18nKey::BackendEditTitle.text().to_owned()
    } else if select_step {
        I18nKey::BackendAddTitle.text().to_owned()
    } else if backend_type == "webdav" {
        I18nKey::BackendWebdav.text().to_owned()
    } else {
        I18nKey::BackendLocalFolder.text().to_owned()
    };
    let mut panel = view()
        .w(relative(0.92))
        .max_w(px(380.0 * s))
        .max_h(relative(0.88))
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .p(px(space::MD * s))
        .rounded(px(radius::LG * s))
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .test_id("backend-editor")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .child(
                    text(title)
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(ui::icon_button(
                    p,
                    s,
                    "✕",
                    "backend-close",
                    false,
                    store::close_backend_editor,
                )),
        )
        .child(ui::hairline(&p));
    if select_step {
        panel = panel
            .child(
                text(I18nKey::BackendSelectType.text())
                    .text_size(px(11.0 * s))
                    .text_color(p.ink_3),
            )
            .child(
                view()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(space::SM * s))
                    .child(
                        view()
                            .w_full()
                            .p(px(space::MD * s))
                            .rounded(px(radius::MD * s))
                            .bg(p.hover)
                            .border_1()
                            .border_color(p.stroke)
                            .test_id("backend-type-local")
                            .on_press(|| store::choose_backend_type("local_folder"))
                            .child(
                                text(I18nKey::BackendLocalFolder.text())
                                    .text_size(px(12.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink),
                            )
                            .child(
                                text(I18nKey::BackendLocalDesc.text())
                                    .text_size(px(10.5 * s))
                                    .text_color(p.ink_3),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .p(px(space::MD * s))
                            .rounded(px(radius::MD * s))
                            .bg(p.hover)
                            .border_1()
                            .border_color(p.stroke)
                            .test_id("backend-type-webdav")
                            .on_press(|| store::choose_backend_type("webdav"))
                            .child(
                                text(I18nKey::BackendWebdav.text())
                                    .text_size(px(12.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink),
                            )
                            .child(
                                text(I18nKey::BackendWebdavDesc.text())
                                    .text_size(px(10.5 * s))
                                    .text_color(p.ink_3),
                            ),
                    ),
            );
    } else {
        let name = signal(form.name.clone());
        let folder = signal(form.folder_path.clone());
        let root_url = signal(form.root_url.clone());
        let webdav_path = signal(form.webdav_path.clone());
        let username = signal(form.username.clone());
        let password = signal(form.password.clone());
        let body = if backend_type == "webdav" {
            view()
                .flex()
                .flex_col()
                .gap(px(6.0 * s))
                .child(field_label(p, s, I18nKey::BackendPhName))
                .child(form_input(
                    p,
                    s,
                    "backend-name-input",
                    I18nKey::BackendPhName.text().to_owned(),
                    BackendField::Name,
                    name,
                    false,
                ))
                .child(field_label(p, s, I18nKey::BackendServerUrl))
                .child(form_input(
                    p,
                    s,
                    "backend-url-input",
                    I18nKey::BackendPhUrl.text().to_owned(),
                    BackendField::Url,
                    root_url,
                    false,
                ))
                .child(field_label(p, s, I18nKey::BackendWebdavPath))
                .child(form_input(
                    p,
                    s,
                    "backend-path-input",
                    I18nKey::BackendPhWebdavPath.text().to_owned(),
                    BackendField::WebdavPath,
                    webdav_path,
                    false,
                ))
                .child(field_label(p, s, I18nKey::BackendUsername))
                .child(form_input(
                    p,
                    s,
                    "backend-user-input",
                    I18nKey::BackendPhUser.text().to_owned(),
                    BackendField::Username,
                    username,
                    false,
                ))
                .child(field_label(p, s, I18nKey::BackendPassword))
                .child(form_input(
                    p,
                    s,
                    "backend-pass-input",
                    I18nKey::BackendPhPass.text().to_owned(),
                    BackendField::Password,
                    password,
                    true,
                ))
        } else {
            let presets = detect_presets();
            let mut preset_chips: Vec<AnyElement> = Vec::new();
            for (label, path) in presets {
                let path_for_click = path.clone();
                preset_chips.push(
                    ui::chip(p, s, label.to_owned(), false, move || {
                        folder.set(path_for_click.clone());
                        store::update_backend_form(|form| {
                            form.folder_path = path_for_click.clone();
                        });
                    })
                    .into_element(),
                );
            }
            view()
                .flex()
                .flex_col()
                .gap(px(6.0 * s))
                .child(field_label(p, s, I18nKey::BackendPhName))
                .child(form_input(
                    p,
                    s,
                    "backend-name-input",
                    I18nKey::BackendPhName.text().to_owned(),
                    BackendField::Name,
                    name,
                    false,
                ))
                .child(field_label(p, s, I18nKey::BackendFolder))
                .child(form_input(
                    p,
                    s,
                    "backend-folder-input",
                    I18nKey::BackendPhFolder.text().to_owned(),
                    BackendField::Folder,
                    folder,
                    false,
                ))
                .when(!preset_chips.is_empty(), |col| {
                    col.child(
                        view()
                            .flex_col()
                            .gap(px(4.0 * s))
                            .child(
                                text(I18nKey::BackendQuickAdd.text())
                                    .text_size(px(10.5 * s))
                                    .text_color(p.ink_3),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(4.0 * s))
                                    .children(preset_chips),
                            ),
                    )
                })
        };
        let test_label = if editor.test_pending {
            I18nKey::BackendTesting.text().to_owned()
        } else if matches!(editor.test_result, Some(Ok(()))) {
            I18nKey::BackendTestSuccess.text().to_owned()
        } else if editor.test_result.is_some() {
            I18nKey::BackendTestFailed.text().to_owned()
        } else {
            I18nKey::BackendTest.text().to_owned()
        };
        let test_color = if matches!(editor.test_result, Some(Ok(()))) {
            p.ok
        } else if editor.test_result.is_some() {
            p.danger
        } else {
            p.ink_2
        };
        panel = panel
            .child(scroll().flex_1().min_h(px(0.0)).w_full().child(body))
            .child(ui::hairline(&p))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(space::SM * s))
                    .child(
                        text(test_label)
                            .text_size(px(11.0 * s))
                            .text_color(test_color)
                            .px(px(6.0 * s))
                            .py(px(3.0 * s))
                            .rounded(px(radius::SM * s))
                            .bg(p.hover)
                            .test_id("backend-test")
                            .when(!editor.test_pending, |el| {
                                el.on_press(store::test_backend_connection)
                            }),
                    )
                    .child(view().flex_1())
                    .child(ui::chip_with_id(
                        p,
                        s,
                        "backend-cancel",
                        I18nKey::BtnCancel.text().to_owned(),
                        false,
                        store::close_backend_editor,
                    ))
                    .child(ui::chip_with_id(
                        p,
                        s,
                        "backend-save",
                        I18nKey::BackendSave.text().to_owned(),
                        true,
                        store::save_backend_from_form,
                    )),
            );
    }
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(panel)
        .into_element()
}
