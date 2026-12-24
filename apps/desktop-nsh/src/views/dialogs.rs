//! 设置页浮层：隐私保护类型、应用黑名单（剪贴板/快捷键）与系统字体选择。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store::{self, BlacklistKind};
use crate::theme::{Palette, radius, space};
use crate::ui;

pub fn privacy_overlay(p: Palette, s: f32) -> AnyElement {
    if !store::read(|rt| rt.privacy_dialog_open) {
        return view().into_element();
    }
    let rows: Vec<AnyElement> = [
        ("secret", I18nKey::PrivacySecret),
        ("phone", I18nKey::PrivacyPhone),
        ("email", I18nKey::PrivacyEmail),
        ("link", I18nKey::PrivacyLink),
    ]
    .into_iter()
    .map(|(kind, label)| {
        let checked = store::privacy_type_enabled(kind);
        view()
            .w_full()
            .h(px(32.0 * s))
            .flex_row()
            .items_center()
            .gap(px(space::SM * s))
            .px(px(space::SM * s))
            .rounded(px(radius::MD * s))
            .bg(if checked { p.accent_soft } else { p.hover })
            .test_id(&format!("privacy-type-{kind}"))
            .on_press(move || store::toggle_privacy_type(kind))
            .child(
                text(if checked { "✓" } else { "○" })
                    .w(px(16.0 * s))
                    .text_size(px(12.0 * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if checked { p.accent } else { p.ink_3 }),
            )
            .child(
                text(label.text())
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0 * s))
                    .text_color(if checked { p.accent } else { p.ink }),
            )
            .into_element()
    })
    .collect();
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.9))
                .max_w(px(340.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .test_id("privacy-dialog")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(
                            text(I18nKey::PrivacyTypes.text())
                                .text_size(px(13.0 * s))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.ink),
                        )
                        .child(view().flex_1())
                        .child(ui::icon_button(
                            p,
                            s,
                            "✕",
                            "privacy-close",
                            false,
                            store::close_privacy_dialog,
                        )),
                )
                .child(ui::hairline(&p))
                .child(
                    text(I18nKey::PrivacyTypesHint.text())
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3)
                        .number_of_lines(3),
                )
                .child(view().flex().flex_col().gap(px(4.0 * s)).children(rows)),
        )
        .into_element()
}

pub fn blacklist_overlay(p: Palette, s: f32) -> AnyElement {
    let Some(kind) = store::read(|rt| rt.app_list_dialog) else {
        return view().into_element();
    };
    let (title, empty_hint, entries) = match kind {
        BlacklistKind::Clipboard => (
            I18nKey::ClipboardAppBlacklistTitle.text(),
            I18nKey::ClipboardAppBlacklistEmptyHint.text(),
            store::with_settings(|settings| settings.clipboard_app_blacklist.clone()),
        ),
        BlacklistKind::Hotkey => (
            I18nKey::HotkeyBlacklist.text(),
            I18nKey::HotkeyBlacklistEmptyHint.text(),
            store::with_settings(|settings| settings.hotkey_blacklist.clone()),
        ),
    };
    let foreground = store::foreground_app_name();
    let list: AnyElement = if entries.is_empty() {
        view()
            .w_full()
            .items_center()
            .justify_center()
            .py(px(space::LG * s))
            .child(
                text(empty_hint)
                    .text_size(px(11.0 * s))
                    .text_color(p.ink_3)
                    .number_of_lines(2),
            )
            .into_element()
    } else {
        let rows: Vec<AnyElement> = entries
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let remove_name = name.clone();
                view()
                    .w_full()
                    .h(px(30.0 * s))
                    .flex_row()
                    .items_center()
                    .gap(px(space::SM * s))
                    .px(px(space::SM * s))
                    .rounded(px(radius::SM * s))
                    .bg(p.hover)
                    .child(
                        text(name)
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(11.5 * s))
                            .text_color(p.ink)
                            .number_of_lines(1),
                    )
                    .child(
                        text("✕")
                            .text_size(px(11.0 * s))
                            .text_color(p.ink_3)
                            .px(px(5.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .test_id(&format!("blacklist-remove-{index}"))
                            .on_press(move || store::remove_app_from_blacklist(kind, &remove_name)),
                    )
                    .into_element()
            })
            .collect();
        scroll()
            .max_h(px(240.0 * s))
            .w_full()
            .child(view().flex().flex_col().gap(px(4.0 * s)).children(rows))
            .into_element()
    };
    let add_button: AnyElement = if foreground.is_empty() {
        view().into_element()
    } else {
        ui::chip_with_id(
            p,
            s,
            "blacklist-add-current",
            I18nKey::ClipboardAppBlacklistAddLabel.fmt(&[&foreground]),
            false,
            move || store::add_current_app_to_blacklist(kind),
        )
        .into_element()
    };
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.9))
                .max_w(px(340.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .test_id("blacklist-dialog")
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
                            "blacklist-close",
                            false,
                            store::close_blacklist_dialog,
                        )),
                )
                .child(ui::hairline(&p))
                .child(list)
                .child(view().flex_row().justify_end().child(add_button)),
        )
        .into_element()
}

pub fn font_picker_overlay(p: Palette, s: f32) -> AnyElement {
    if !store::read(|rt| rt.font_picker_open) {
        return view().into_element();
    }
    let current = store::with_settings(|settings| settings.font_family.clone());
    let families = store::font_families();
    let query = signal(String::new());
    let current_display = if current.is_empty() {
        I18nKey::FontFamilySystem.text().to_owned()
    } else {
        current.clone()
    };
    let sample_family = if current.is_empty()
        || !clippi_core::platform::system_font::family_is_registered(&current)
    {
        "system-ui".to_owned()
    } else {
        format!("\"{}\", system-ui", current.replace('"', ""))
    };
    let current_for_list = current.clone();
    let list = dynamic(move || {
        let filter = query.get().trim().to_lowercase();
        let mut rows: Vec<AnyElement> = Vec::new();
        if filter.is_empty()
            || I18nKey::FontFamilySystem
                .text()
                .to_lowercase()
                .contains(&filter)
        {
            let active = current_for_list.is_empty();
            rows.push(
                view()
                    .w_full()
                    .h(px(28.0 * s))
                    .flex_row()
                    .items_center()
                    .px(px(space::SM * s))
                    .rounded(px(radius::SM * s))
                    .bg(if active { p.accent_soft } else { p.hover })
                    .test_id("font-option-system")
                    .on_press(|| store::set_font_family(""))
                    .child(
                        text(I18nKey::FontFamilySystem.text())
                            .text_size(px(11.5 * s))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { p.accent } else { p.ink }),
                    )
                    .into_element(),
            );
        }
        let filtered: Vec<(usize, &String)> = families
            .iter()
            .enumerate()
            .filter(|(_, name)| filter.is_empty() || name.to_lowercase().contains(&filter))
            .collect();
        for (index, name) in filtered.into_iter().take(400) {
            let active = current_for_list == *name;
            let picked = name.clone();
            rows.push(
                view()
                    .w_full()
                    .h(px(28.0 * s))
                    .flex_row()
                    .items_center()
                    .gap(px(space::SM * s))
                    .px(px(space::SM * s))
                    .rounded(px(radius::SM * s))
                    .bg(if active { p.accent_soft } else { p.hover })
                    .test_id(&format!("font-option-{index}"))
                    .on_press(move || store::set_font_family(&picked))
                    .child(
                        text(name.clone())
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(11.5 * s))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active { p.accent } else { p.ink })
                            .number_of_lines(1),
                    )
                    .into_element(),
            );
        }
        view()
            .flex()
            .flex_col()
            .gap(px(4.0 * s))
            .children(rows)
            .into_element()
    });
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.92))
                .max_w(px(380.0 * s))
                .max_h(relative(0.86))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .test_id("font-picker")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(
                            text(I18nKey::FontFamilyPicker.text())
                                .text_size(px(13.0 * s))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.ink),
                        )
                        .child(view().flex_1())
                        .child(ui::icon_button(
                            p,
                            s,
                            "✕",
                            "font-picker-close",
                            false,
                            store::close_font_picker,
                        )),
                )
                .child(ui::hairline(&p))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(
                            text(I18nKey::FontFamilySample.text())
                                .font_family(SharedString::from(sample_family))
                                .text_size(px(13.0 * s))
                                .text_color(p.ink),
                        )
                        .child(view().flex_1())
                        .child(
                            text(current_display)
                                .text_size(px(10.5 * s))
                                .text_color(p.ink_3),
                        ),
                )
                .child(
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
                                .test_id("font-picker-search")
                                .value(move || query.get())
                                .on_change(move |value: &str| query.set(value.to_owned()))
                                .auto_focus(true)
                                .placeholder(I18nKey::FontPickerSearch.text().to_owned())
                                .placeholder_color(p.ink_3)
                                .text_size(px(12.0 * s))
                                .text_color(p.ink)
                                .flex_1()
                                .min_w(px(0.0)),
                        ),
                )
                .child(
                    scroll()
                        .flex_1()
                        .min_h(px(120.0 * s))
                        .max_h(px(320.0 * s))
                        .w_full()
                        .child(list),
                ),
        )
        .into_element()
}

pub fn data_dialog_overlay(p: Palette, s: f32) -> AnyElement {
    let Some(dialog) = store::read(|rt| rt.data_dialog.clone()) else {
        return view().into_element();
    };
    let restoring = dialog.kind == store::DataDialogKind::Restore;
    let title = if restoring {
        I18nKey::RestoreContents.text()
    } else {
        I18nKey::BackupContents.text()
    };
    let action_label = if restoring {
        I18nKey::RestoreSelectedAction.text()
    } else {
        I18nKey::BtnLocalBackup.text()
    };
    let row = |label: I18nKey,
               checked: bool,
               available: bool,
               which: u8,
               id: &str,
               p: Palette,
               s: f32| {
        view()
            .w_full()
            .h(px(32.0 * s))
            .flex_row()
            .items_center()
            .gap(px(space::SM * s))
            .px(px(space::SM * s))
            .rounded(px(radius::MD * s))
            .bg(if checked { p.accent_soft } else { p.hover })
            .opacity(if available { 1.0 } else { 0.4 })
            .test_id(id)
            .when(available, |el| {
                el.on_press(move || store::toggle_data_dialog_component(which))
            })
            .child(
                text(if checked { "✓" } else { "○" })
                    .w(px(16.0 * s))
                    .text_size(px(12.0 * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if checked { p.accent } else { p.ink_3 }),
            )
            .child(
                text(label.text())
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0 * s))
                    .text_color(if checked { p.accent } else { p.ink }),
            )
    };
    let confirm_enabled = !dialog.busy && dialog.ready && (dialog.settings || dialog.data);
    let body = if dialog.busy {
        view()
            .w_full()
            .items_center()
            .justify_center()
            .py(px(space::LG * s))
            .child(
                text(I18nKey::LocalBackupBusy.text())
                    .text_size(px(12.0 * s))
                    .text_color(p.ink_2),
            )
            .into_element()
    } else {
        view()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0 * s))
            .child(row(
                I18nKey::BackupSettings,
                dialog.settings,
                dialog.available_settings,
                0,
                "backup-settings",
                p,
                s,
            ))
            .child(row(
                I18nKey::BackupData,
                dialog.data,
                dialog.available_data,
                1,
                "backup-data",
                p,
                s,
            ))
            .into_element()
    };
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.9))
                .max_w(px(340.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .test_id("data-dialog")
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
                            "data-dialog-close",
                            false,
                            store::close_data_dialog,
                        )),
                )
                .child(ui::hairline(&p))
                .child(body)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(space::SM * s))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "data-dialog-cancel",
                            I18nKey::BtnCancel.text().to_owned(),
                            false,
                            store::close_data_dialog,
                        ))
                        .child(
                            view()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .px(px(space::MD * s))
                                .h(px(30.0 * s))
                                .rounded(px(radius::SM * s))
                                .bg(p.accent)
                                .opacity(if confirm_enabled { 1.0 } else { 0.45 })
                                .test_id("data-dialog-confirm")
                                .when(confirm_enabled, |el| {
                                    el.on_press(store::confirm_data_dialog)
                                })
                                .child(
                                    text(action_label)
                                        .text_size(px(12.0 * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.on_accent),
                                ),
                        ),
                ),
        )
        .into_element()
}
