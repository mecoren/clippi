//! 设置页：通用 / 剪贴板 / 快捷键 / 数据 / 同步 / 版本 六个标签。

use clippi_core::core::changelog;
use clippi_core::core::i18n_keys::I18nKey;
use nsh_core::prelude::*;

use crate::store::{self, BlacklistKind, SettingsHotkeyTarget};
use crate::theme::{Palette, radius, space};
use crate::ui;
use clippi_core::platform::hotkey::hotkey_display;

const TABS: [(usize, I18nKey); 6] = [
    (0, I18nKey::TabGeneral),
    (1, I18nKey::TabClipboard),
    (2, I18nKey::TabHotkey),
    (3, I18nKey::TabData),
    (4, I18nKey::TabSync),
    (5, I18nKey::TabVersion),
];

pub fn screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let tab = store::read(|rt| rt.settings_tab);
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
                        .on_press(|| store::set_route(store::Route::Main)),
                )
                .child(
                    text(I18nKey::SettingsTitle.text())
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(
                    text(format!("v{}", env!("CLIPPI_APP_VERSION")))
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3),
                ),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0 * s))
                .px(px(space::MD * s))
                .py(px(space::SM * s))
                .children(TABS.into_iter().map(|(index, label)| {
                    ui::chip(p, s, label.text().to_owned(), tab == index, move || {
                        store::set_settings_tab(index);
                    })
                    .into_element()
                })),
        )
        .child(
            scroll().flex_1().min_h(px(0.0)).w_full().child(
                view()
                    .flex()
                    .flex_col()
                    .gap(px(space::MD * s))
                    .p(px(space::MD * s))
                    .child(match tab {
                        0 => general_tab(p, s).into_element(),
                        1 => clipboard_tab(p, s).into_element(),
                        2 => hotkey_tab(p, s).into_element(),
                        3 => data_tab(p, s).into_element(),
                        4 => sync_tab(p, s).into_element(),
                        _ => version_tab(p, s).into_element(),
                    }),
            ),
        )
}

fn row(
    p: Palette,
    s: f32,
    label: &str,
    desc: Option<&str>,
    control: impl IntoElement,
) -> impl IntoElement {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(space::MD * s))
        .px(px(space::LG * s))
        .py(px(space::MD * s))
        .border_b_1()
        .border_color(p.stroke)
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0 * s))
                .child(
                    text(label.to_owned())
                        .text_size(px(12.5 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .number_of_lines(1),
                )
                .when_some(desc, |col, desc| {
                    col.child(
                        text(desc.to_owned())
                            .text_size(px(10.5 * s))
                            .text_color(p.ink_3)
                            .number_of_lines(2),
                    )
                }),
        )
        .child(view().flex_none().child(control))
}

fn toggle_row(
    p: Palette,
    s: f32,
    label: &str,
    desc: Option<&str>,
    on: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    row(
        p,
        s,
        label,
        desc,
        ui::toggle_chip(
            p,
            s,
            if on {
                I18nKey::ToggleOn.text().to_owned()
            } else {
                I18nKey::ToggleOff.text().to_owned()
            },
            on,
            on_press,
        ),
    )
}

fn group(p: Palette, s: f32, title: impl Into<String>, rows: Vec<AnyElement>) -> impl IntoElement {
    view()
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .child(
            text(title.into())
                .text_size(px(11.0 * s))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink_3),
        )
        .child(
            view()
                .flex()
                .flex_col()
                .rounded(px(radius::LG * s))
                .bg(p.layer)
                .border_1()
                .border_color(p.stroke)
                .overflow_hidden()
                .children(rows),
        )
}

fn general_tab(p: Palette, s: f32) -> impl IntoElement {
    let theme = store::with_settings(|settings| settings.theme.clone());
    let theme_color = store::with_settings(|settings| settings.theme_color.clone());
    let position_mode = store::with_settings(|settings| settings.window_position_mode.clone());
    let language = store::with_settings(|settings| settings.language.clone());
    let scale = store::with_settings(|settings| settings.font_size_scale.unwrap_or(1.0));
    let emoji = store::with_settings(|settings| settings.emoji_panel_enabled);
    let show_source = store::with_settings(|settings| {
        settings.show_source_app && settings.source_app_filter_enabled
    });
    let always_reset = store::with_settings(|settings| settings.always_reset_to_clipboard);
    let auto_hide = store::with_settings(|settings| settings.auto_hide);
    let silent_start = store::with_settings(|settings| settings.silent_start);
    let confirm_delete = store::with_settings(|settings| settings.confirm_delete);
    let auto_start = store::with_settings(|settings| settings.auto_start);
    let hide_taskbar = store::with_settings(|settings| settings.hide_taskbar_icon);
    let block_sys = store::with_settings(|settings| settings.block_system_window_behaviors);
    let font_family = store::with_settings(|settings| settings.font_family.clone());
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(
            p,
            s,
            I18nKey::GroupStartup.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingAutoStart.text(),
                    Some(I18nKey::DescAutoStart.text()),
                    auto_start,
                    move || store::set_auto_start_enabled(!auto_start),
                )
                .into_element(),
                {
                    #[cfg(target_os = "windows")]
                    {
                        let admin = clippi_core::core::settings::admin_paste_mode();
                        toggle_row(
                            p,
                            s,
                            I18nKey::SettingAdminPasteMode.text(),
                            Some(if admin {
                                I18nKey::DescAdminPasteModeOn.text()
                            } else {
                                I18nKey::DescAdminPasteModeOff.text()
                            }),
                            admin,
                            store::toggle_admin_mode,
                        )
                        .into_element()
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        view().into_element()
                    }
                },
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupAppearance.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingTheme.text(),
                    None,
                    view()
                        .flex_row()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::ThemeSystem.text().to_owned(),
                            theme.is_empty() || theme == "system",
                            || store::set_theme("system"),
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::ThemeLight.text().to_owned(),
                            theme == "light",
                            || store::set_theme("light"),
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::ThemeDark.text().to_owned(),
                            theme == "dark",
                            || store::set_theme("dark"),
                        )),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::SettingFontSize.text(),
                    None,
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .child(ui::chip(p, s, "−".to_owned(), false, || {
                            let current = store::with_settings(|settings| {
                                settings.font_size_scale.unwrap_or(1.0)
                            });
                            store::set_font_scale((current - 0.1).clamp(0.85, 1.5));
                        }))
                        .child(
                            text(format!("{:.0}%", scale * 100.0))
                                .text_size(px(11.0 * s))
                                .text_color(p.ink_2),
                        )
                        .child(ui::chip(p, s, "＋".to_owned(), false, || {
                            let current = store::with_settings(|settings| {
                                settings.font_size_scale.unwrap_or(1.0)
                            });
                            store::set_font_scale((current + 0.1).clamp(0.85, 1.5));
                        })),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::SettingThemeColor.text(),
                    Some(I18nKey::DescThemeColor.text()),
                    view()
                        .flex_row()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::ThemeColorDefault.text().to_owned(),
                            theme_color != "system",
                            || {
                                store::save_settings(|settings| {
                                    settings.theme_color = "default".to_owned();
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::ThemeColorSystem.text().to_owned(),
                            theme_color == "system",
                            || {
                                store::save_settings(|settings| {
                                    settings.theme_color = "system".to_owned();
                                });
                            },
                        )),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::SettingFontFamily.text(),
                    Some(I18nKey::DescFontFamily.text()),
                    ui::chip_with_id(
                        p,
                        s,
                        "font-picker-open",
                        if font_family.is_empty() {
                            I18nKey::FontFamilySystem.text().to_owned()
                        } else {
                            font_family.clone()
                        },
                        !font_family.is_empty(),
                        store::toggle_font_picker,
                    ),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupLanguage.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingLanguage.text(),
                    Some(I18nKey::DescLanguage.text()),
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::LangSystem.text().to_owned(),
                            language.is_empty(),
                            || store::set_language(""),
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::LangZh.text().to_owned(),
                            language == "zh_CN",
                            || store::set_language("zh_CN"),
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::LangEn.text().to_owned(),
                            language == "en",
                            || store::set_language("en"),
                        )),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupPosition.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingPosition.text(),
                    Some(I18nKey::DescPosition.text()),
                    view()
                        .flex_row()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::PosCenter.text().to_owned(),
                            position_mode.is_empty() || position_mode == "center",
                            || {
                                store::save_settings(|settings| {
                                    settings.window_position_mode = "center".to_owned();
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::PosFollow.text().to_owned(),
                            position_mode == "follow",
                            || {
                                store::save_settings(|settings| {
                                    settings.window_position_mode = "follow".to_owned();
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::PosRemember.text().to_owned(),
                            position_mode == "remember",
                            || {
                                store::save_settings(|settings| {
                                    settings.window_position_mode = "remember".to_owned();
                                });
                            },
                        )),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupWindow.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingAutoHide.text(),
                    Some(I18nKey::DescAutoHide.text()),
                    auto_hide,
                    move || {
                        store::save_settings(|settings| settings.auto_hide = !auto_hide);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingHideTaskbar.text(),
                    Some(I18nKey::DescHideTaskbar.text()),
                    hide_taskbar,
                    move || {
                        store::save_settings(|settings| {
                            settings.hide_taskbar_icon = !hide_taskbar;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingBlockSysBehavior.text(),
                    Some(I18nKey::DescBlockSysBehavior.text()),
                    block_sys,
                    move || {
                        store::save_settings(|settings| {
                            settings.block_system_window_behaviors = !block_sys;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingSilentStart.text(),
                    None,
                    silent_start,
                    move || {
                        store::save_settings(|settings| settings.silent_start = !silent_start);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingAlwaysResetToClipboard.text(),
                    None,
                    always_reset,
                    move || {
                        store::save_settings(|settings| {
                            settings.always_reset_to_clipboard = !always_reset;
                        });
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::EmojiFeatureGroup.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::EmojiEnable.text(),
                    Some(I18nKey::EmojiEnableDesc.text()),
                    emoji,
                    move || {
                        store::save_settings(|settings| settings.emoji_panel_enabled = !emoji);
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupListDisplay.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingShowSource.text(),
                    None,
                    show_source,
                    move || {
                        store::save_settings(|settings| settings.show_source_app = !show_source);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingConfirmDelete.text(),
                    None,
                    confirm_delete,
                    move || {
                        store::save_settings(|settings| settings.confirm_delete = !confirm_delete);
                    },
                )
                .into_element(),
            ],
        ))
}

fn clipboard_tab(p: Palette, s: f32) -> impl IntoElement {
    let record_images = store::with_settings(|settings| settings.record_images);
    let record_files = store::with_settings(|settings| settings.record_files);
    let ocr = store::with_settings(|settings| settings.ocr_enabled);
    let qr = store::with_settings(|settings| settings.qr_enabled);
    let copy_plain = store::with_settings(|settings| settings.copy_as_plain_text);
    let preview = store::with_settings(|settings| settings.preview_hover_enabled);
    let auto_save = store::with_settings(|settings| settings.edit_auto_save);
    let plain_preview = store::with_settings(|settings| settings.plain_content_preview);
    let sort_created = store::with_settings(|settings| settings.sort_by_created);
    let fav_first = store::with_settings(|settings| settings.search_favorites_first);
    let show_original = store::with_settings(|settings| settings.show_original_on_hover);
    let privacy_count = store::privacy_type_count();
    let clipboard_blacklist_count =
        store::with_settings(|settings| settings.clipboard_app_blacklist.len());
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(
            p,
            s,
            I18nKey::TabClipboard.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingRecordImages.text(),
                    Some(I18nKey::DescRecordImagesOn.text()),
                    record_images,
                    move || {
                        store::save_settings(|settings| settings.record_images = !record_images);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingRecordFiles.text(),
                    Some(I18nKey::DescRecordFilesOn.text()),
                    record_files,
                    move || {
                        store::save_settings(|settings| settings.record_files = !record_files);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingOcr.text(),
                    Some(if ocr {
                        I18nKey::DescOcrOn.text()
                    } else {
                        I18nKey::DescOcrOff.text()
                    }),
                    ocr,
                    move || {
                        store::save_settings(|settings| settings.ocr_enabled = !ocr);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingQr.text(),
                    Some(if qr {
                        I18nKey::DescQrOn.text()
                    } else {
                        I18nKey::DescQrOff.text()
                    }),
                    qr,
                    move || {
                        store::save_settings(|settings| settings.qr_enabled = !qr);
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupListDisplay.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingSortCreated.text(),
                    None,
                    sort_created,
                    move || {
                        store::save_settings(|settings| settings.sort_by_created = !sort_created);
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingSearchFavoritesFirst.text(),
                    None,
                    fav_first,
                    move || {
                        store::save_settings(|settings| {
                            settings.search_favorites_first = !fav_first;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingPlainContent.text(),
                    None,
                    plain_preview,
                    move || {
                        store::save_settings(|settings| {
                            settings.plain_content_preview = !plain_preview;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingShowOriginal.text(),
                    None,
                    show_original,
                    move || {
                        store::save_settings(|settings| {
                            settings.show_original_on_hover = !show_original;
                        });
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupCopyPaste.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingCopyPlain.text(),
                    Some(if copy_plain {
                        I18nKey::DescCopyPlainOn.text()
                    } else {
                        I18nKey::DescCopyPlainOff.text()
                    }),
                    copy_plain,
                    move || {
                        store::save_settings(|settings| {
                            settings.copy_as_plain_text = !copy_plain;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingEditAutoSave.text(),
                    Some(if auto_save {
                        I18nKey::DescEditAutoSaveOn.text()
                    } else {
                        I18nKey::DescEditAutoSaveOff.text()
                    }),
                    auto_save,
                    move || {
                        store::save_settings(|settings| settings.edit_auto_save = !auto_save);
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupPreview.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingPreviewHover.text(),
                    Some(if preview {
                        I18nKey::DescPreviewHoverOn.text()
                    } else {
                        I18nKey::DescPreviewHoverOff.text()
                    }),
                    preview,
                    move || {
                        store::save_settings(|settings| {
                            settings.preview_hover_enabled = !preview;
                        });
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupFiltering.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::PrivacyTypes.text(),
                    Some(&I18nKey::PrivacyTypesDesc.fmt(&[&privacy_count.to_string()])),
                    ui::chip_with_id(
                        p,
                        s,
                        "privacy-types-open",
                        privacy_count.to_string(),
                        store::read(|rt| rt.privacy_dialog_open),
                        store::toggle_privacy_dialog,
                    ),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::ClipboardAppBlacklistTitle.text(),
                    Some(
                        &I18nKey::ClipboardAppBlacklistCount
                            .fmt(&[&clipboard_blacklist_count.to_string()]),
                    ),
                    ui::chip_with_id(
                        p,
                        s,
                        "clipboard-blacklist-open",
                        clipboard_blacklist_count.to_string(),
                        store::read(|rt| rt.app_list_dialog == Some(BlacklistKind::Clipboard)),
                        || store::toggle_blacklist_dialog(BlacklistKind::Clipboard),
                    ),
                )
                .into_element(),
            ],
        ))
}

fn hotkey_tab(p: Palette, s: f32) -> impl IntoElement {
    let (main, quick, plain, quick_enabled, quick_sync, win_v, win_v_quick, hotkey_blacklist_count) =
        store::with_settings(|settings| {
            (
                settings.hotkey.clone(),
                settings.quick_hotkey.clone(),
                settings.paste_plain_hotkey.clone(),
                settings.quick_hotkey_enabled,
                settings.quick_window_sync_filters,
                settings.replace_system_win_v,
                settings.win_v_opens_quick_window,
                settings.hotkey_blacklist.len(),
            )
        });
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(
            p,
            s,
            I18nKey::GroupHotkeys.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::HotkeyTabTitle.text(),
                    Some(I18nKey::HotkeyPressToRecord.text()),
                    hotkey_recording_control(
                        p,
                        s,
                        &main,
                        SettingsHotkeyTarget::Main,
                        I18nKey::HotkeyPressToRecord,
                        "hotkey-record-main",
                    ),
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingQuickWindow.text(),
                    Some(I18nKey::DescQuickWindow.text()),
                    quick_enabled,
                    move || {
                        store::save_settings(|settings| {
                            settings.quick_hotkey_enabled = !quick_enabled;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingQuickSyncFilters.text(),
                    Some(if quick_sync {
                        I18nKey::DescQuickSyncFiltersOn.text()
                    } else {
                        I18nKey::DescQuickSyncFiltersOff.text()
                    }),
                    quick_sync,
                    move || {
                        store::save_settings(|settings| {
                            settings.quick_window_sync_filters = !quick_sync;
                        });
                    },
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::QuickHotkeyLabel.text(),
                    Some(I18nKey::HotkeyPressToRecord.text()),
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .child(hotkey_recording_control(
                            p,
                            s,
                            &quick,
                            SettingsHotkeyTarget::Quick,
                            I18nKey::HotkeyPressToRecord,
                            "hotkey-record-quick",
                        ))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "quick-window-open",
                            I18nKey::QuickOpenNow.text().to_owned(),
                            false,
                            store::quick_toggle,
                        )),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::HotkeyPastePlainLabel.text(),
                    Some(I18nKey::HotkeyPastePlainDesc.text()),
                    hotkey_recording_control(
                        p,
                        s,
                        &plain,
                        SettingsHotkeyTarget::PastePlain,
                        I18nKey::HotkeyPressToRecord,
                        "hotkey-record-plain",
                    ),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupWinVTakeover.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::WinVTakeoverLabel.text(),
                    Some(I18nKey::WinVTakeoverDesc.text()),
                    win_v,
                    move || {
                        store::save_settings(|settings| {
                            settings.replace_system_win_v = !win_v;
                        });
                    },
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::WinVTargetLabel.text(),
                    None,
                    view()
                        .flex_row()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::WinVTargetQuick.text().to_owned(),
                            win_v_quick,
                            || {
                                store::save_settings(|settings| {
                                    settings.win_v_opens_quick_window = true;
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::WinVTargetMain.text().to_owned(),
                            !win_v_quick,
                            || {
                                store::save_settings(|settings| {
                                    settings.win_v_opens_quick_window = false;
                                });
                            },
                        )),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupHotkeyLists.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::HotkeyBlacklist.text(),
                    Some(
                        &I18nKey::ClipboardAppBlacklistCount
                            .fmt(&[&hotkey_blacklist_count.to_string()]),
                    ),
                    ui::chip_with_id(
                        p,
                        s,
                        "hotkey-blacklist-open",
                        hotkey_blacklist_count.to_string(),
                        store::read(|rt| rt.app_list_dialog == Some(BlacklistKind::Hotkey)),
                        || store::toggle_blacklist_dialog(BlacklistKind::Hotkey),
                    ),
                )
                .into_element(),
            ],
        ))
        .child(latest_hotkeys_group(p, s))
}

fn hotkey_recording_control(
    p: Palette,
    s: f32,
    value: &str,
    target: SettingsHotkeyTarget,
    prompt_key: I18nKey,
    record_id: &str,
) -> impl IntoElement {
    let recording = store::read(|rt| {
        rt.settings_hotkey_record
            .clone()
            .filter(|record| record.target == target)
    });
    let mut row = view().flex_row().items_center().gap(px(6.0 * s));
    match recording {
        Some(record) => {
            let pending = record.pending_single.clone();
            let prompt = if let Some(candidate) = &pending {
                format!("{} · {candidate}", I18nKey::HotkeySingleAwaiting.text())
            } else {
                prompt_key.text().to_owned()
            };
            row = row
                .child(
                    text(prompt)
                        .text_size(px(11.0 * s))
                        .text_color(p.warn)
                        .number_of_lines(1),
                )
                .when(pending.is_some(), |row| {
                    row.child(ui::chip(
                        p,
                        s,
                        I18nKey::HotkeyConfirmSingle.text().to_owned(),
                        true,
                        store::confirm_settings_pending_single,
                    ))
                })
                .child(ui::chip(
                    p,
                    s,
                    I18nKey::BtnCancel.text().to_owned(),
                    false,
                    store::cancel_settings_hotkey_record,
                ));
        }
        None => {
            row = row.child(keycap(p, s, value)).child(ui::chip_with_id(
                p,
                s,
                record_id,
                I18nKey::HotkeyRecordingIdle.text().to_owned(),
                false,
                move || store::start_settings_hotkey_record(target),
            ));
        }
    }
    row
}

fn latest_hotkeys_group(p: Palette, s: f32) -> impl IntoElement {
    let latest = store::with_settings(|settings| settings.latest_hotkeys.clone());
    let configured = latest
        .iter()
        .filter(|entry| !entry.hotkey.is_empty())
        .count();
    let title = format!(
        "{} · {}",
        I18nKey::LatestHotkeysTitle.text(),
        I18nKey::LatestHotkeysConfigured.fmt(&[&configured.to_string()])
    );
    let mut rows: Vec<AnyElement> = Vec::new();
    for (slot, entry) in latest.iter().enumerate() {
        let target = SettingsHotkeyTarget::Latest(slot);
        let recording = store::read(|rt| {
            rt.settings_hotkey_record
                .clone()
                .filter(|record| record.target == target)
        });
        let mut control = view().flex_row().items_center().gap(px(6.0 * s));
        match recording {
            Some(record) => {
                let pending = record.pending_single.clone();
                let prompt = if let Some(candidate) = &pending {
                    format!("{} · {candidate}", I18nKey::HotkeySingleAwaiting.text())
                } else {
                    I18nKey::LatestHotkeyRecording.text().to_owned()
                };
                control = control
                    .child(
                        text(prompt)
                            .text_size(px(11.0 * s))
                            .text_color(p.warn)
                            .number_of_lines(1),
                    )
                    .when(pending.is_some(), |row| {
                        row.child(ui::chip(
                            p,
                            s,
                            I18nKey::HotkeyConfirmSingle.text().to_owned(),
                            true,
                            store::confirm_settings_pending_single,
                        ))
                    })
                    .child(ui::chip(
                        p,
                        s,
                        I18nKey::BtnCancel.text().to_owned(),
                        false,
                        store::cancel_settings_hotkey_record,
                    ));
            }
            None => {
                let display = if entry.hotkey.is_empty() {
                    I18nKey::LatestHotkeyClickRecord.text().to_owned()
                } else {
                    hotkey_display(&entry.hotkey)
                };
                control = control.child(ui::chip_with_id(
                    p,
                    s,
                    &format!("latest-hotkey-record-{slot}"),
                    display,
                    !entry.hotkey.is_empty(),
                    move || store::start_settings_hotkey_record(SettingsHotkeyTarget::Latest(slot)),
                ));
                if !entry.hotkey.is_empty() {
                    control = control.child(
                        text("✕")
                            .text_size(px(11.0 * s))
                            .text_color(p.ink_3)
                            .px(px(5.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .test_id(&format!("latest-hotkey-clear-{slot}"))
                            .on_press(move || store::clear_latest_hotkey(slot)),
                    );
                }
            }
        }
        rows.push(row(p, s, &format!("{}", slot + 1), None, control.into_element()).into_element());
    }
    group(p, s, title, rows)
}

fn keycap(p: Palette, s: f32, value: &str) -> impl IntoElement {
    text(if value.is_empty() {
        I18nKey::Unlimited.text().to_owned()
    } else {
        value.to_owned()
    })
    .text_size(px(11.5 * s))
    .text_color(p.ink)
    .px(px(space::SM * s))
    .py(px(4.0 * s))
    .rounded(px(radius::SM * s))
    .bg(p.hover)
    .border_1()
    .border_color(p.stroke)
}

fn data_tab(p: Palette, s: f32) -> impl IntoElement {
    let (db_path, max_items, retention_days, cleanup_interval, sync_enabled, cleanup_stale) =
        store::with_settings(|settings| {
            (
                settings.resolve_db_path().display().to_string(),
                settings.max_items,
                settings.retention_days,
                settings.cleanup_interval.clone(),
                settings.sync_enabled,
                settings.cleanup_stale_items,
            )
        });
    let _ = sync_enabled;
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(
            p,
            s,
            I18nKey::GroupStorage.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingDbPath.text(),
                    Some(db_path.as_str()),
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::CtxOpenFolder.text().to_owned(),
                            false,
                            move || {
                                let path =
                                    store::with_settings(|settings| settings.resolve_db_path());
                                if let Some(parent) = path.parent() {
                                    let _ = clippi_core::platform::open_target::open(
                                        &parent.display().to_string(),
                                    );
                                }
                            },
                        ))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "change-db-path",
                            I18nKey::BtnChange.text().to_owned(),
                            false,
                            store::start_change_db_flow,
                        )),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupLocalBackup.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::GroupLocalBackup.text(),
                    Some(I18nKey::DescLocalBackup.text()),
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0 * s))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "backup-open",
                            I18nKey::BtnLocalBackup.text().to_owned(),
                            true,
                            store::open_backup_dialog,
                        ))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "restore-open",
                            I18nKey::BtnLocalRestore.text().to_owned(),
                            false,
                            store::open_restore_flow,
                        )),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupRetention.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingMaxItems.text(),
                    Some(I18nKey::DescMaxItems.text()),
                    step_control(p, s, max_items.to_string(), "max", |delta: i64| {
                        store::save_settings(|settings| {
                            settings.max_items =
                                (settings.max_items as i64 + delta).clamp(0, 1_000_000) as u32;
                        });
                    }),
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::SettingRetentionDays.text(),
                    Some(I18nKey::DescRetentionDays.text()),
                    step_control(p, s, retention_days.to_string(), "days", |delta: i64| {
                        store::save_settings(|settings| {
                            settings.retention_days =
                                (settings.retention_days as i64 + delta).clamp(0, 36_500) as u32;
                        });
                    }),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupCleanup.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingCleanup.text(),
                    Some(I18nKey::DescCleanup.text()),
                    view()
                        .flex_row()
                        .gap(px(4.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::CleanupIntervalDaily.text().to_owned(),
                            cleanup_interval == "daily",
                            || {
                                store::save_settings(|settings| {
                                    settings.cleanup_interval = "daily".to_owned();
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::CleanupIntervalWeekly.text().to_owned(),
                            cleanup_interval == "weekly",
                            || {
                                store::save_settings(|settings| {
                                    settings.cleanup_interval = "weekly".to_owned();
                                });
                            },
                        ))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::CleanupIntervalNever.text().to_owned(),
                            cleanup_interval == "never" || cleanup_interval.is_empty(),
                            || {
                                store::save_settings(|settings| {
                                    settings.cleanup_interval = "never".to_owned();
                                });
                            },
                        )),
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SettingCleanupStaleItems.text(),
                    Some(I18nKey::DescCleanupStaleItems.text()),
                    cleanup_stale,
                    move || {
                        store::save_settings(|settings| {
                            settings.cleanup_stale_items = !cleanup_stale;
                        });
                    },
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::BtnCleanupNow.text(),
                    None,
                    ui::chip_with_id(
                        p,
                        s,
                        "cleanup-now",
                        I18nKey::BtnCleanupNow.text().to_owned(),
                        true,
                        store::cleanup_now,
                    ),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupDanger.text(),
            vec![
                row(
                    p,
                    s,
                    I18nKey::SettingClearData.text(),
                    Some(I18nKey::DescClearData.text()),
                    ui::action_button(
                        p,
                        s,
                        I18nKey::BtnClearData.text(),
                        false,
                        true,
                        true,
                        store::request_clear_data,
                    ),
                )
                .into_element(),
            ],
        ))
}

fn step_control(
    p: Palette,
    s: f32,
    value: String,
    _key: &'static str,
    on_step: impl Fn(i64) + Copy + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .child(ui::chip(p, s, "−".to_owned(), false, move || {
            on_step(-10)
        }))
        .child(text(value).text_size(px(11.5 * s)).text_color(p.ink))
        .child(ui::chip(p, s, "＋".to_owned(), false, move || on_step(10)))
}

fn sync_tab(p: Palette, s: f32) -> impl IntoElement {
    let auto = store::with_settings(|settings| settings.sync_auto_enabled);
    let enabled = store::with_settings(|settings| settings.sync_enabled);
    let fav = store::with_settings(|settings| settings.sync_favorites_only);
    let images = store::with_settings(|settings| settings.sync_include_images);
    let backends = store::with_settings(|settings| settings.sync_backends.clone());
    let transfer_enabled = store::with_settings(|settings| settings.transfer_station_enabled);
    let transfer_retention = store::with_settings(|settings| settings.transfer_retention_days);
    let transfer_backend = store::with_settings(|settings| settings.transfer_backend_id.clone());
    let config_backends: Vec<(String, String)> = backends
        .iter()
        .filter(|backend| {
            backend.backend_type == "local_folder" || backend.backend_type == "webdav"
        })
        .map(|backend| (backend.id.clone(), backend.name.clone()))
        .collect();
    let config_selected = store::config_sync_selected_backend();
    let config_busy = store::read(|rt| rt.config_sync_busy);
    let config_disabled = config_backends.is_empty() || config_busy;
    let has_enabled_backend = backends.iter().any(|backend| backend.enabled);
    let transfer_selected_id = backends
        .iter()
        .find(|backend| {
            backend.enabled && !transfer_backend.is_empty() && backend.id == transfer_backend
        })
        .or_else(|| backends.iter().find(|backend| backend.enabled))
        .map(|backend| backend.id.clone());
    let statuses = store::with_app(|app| app.sync.backends.clone()).unwrap_or_default();
    let mut backend_rows: Vec<AnyElement> = Vec::new();
    if backends.is_empty() {
        backend_rows.push(
            row(
                p,
                s,
                I18nKey::GroupBackends.text(),
                Some(I18nKey::SyncNeverSynced.text()),
                text("—").text_size(px(11.0 * s)).text_color(p.ink_3),
            )
            .into_element(),
        );
    } else {
        for (index, backend) in backends.iter().enumerate() {
            let status = statuses
                .iter()
                .find(|status| status.config.id == backend.id)
                .cloned();
            let syncing = status.as_ref().is_some_and(|status| status.syncing);
            let status_text = if syncing {
                I18nKey::SyncSyncing.text().to_owned()
            } else {
                match status.as_ref().map(|status| status.status.as_str()) {
                    Some("online") => I18nKey::SyncStatusOnline.text().to_owned(),
                    Some("error") => I18nKey::SyncStatusError.text().to_owned(),
                    _ => I18nKey::SyncStatusOffline.text().to_owned(),
                }
            };
            let status_color = if syncing {
                p.accent
            } else {
                match status.as_ref().map(|status| status.status.as_str()) {
                    Some("online") => p.ok,
                    Some("error") => p.danger,
                    _ => p.ink_3,
                }
            };
            let last_sync = if backend.last_sync_at.is_empty() {
                I18nKey::SyncNeverSynced.text().to_owned()
            } else {
                clippi_core::services::gpui_sync::format_last_sync(&backend.last_sync_at)
            };
            let location = if backend.backend_type == "webdav" {
                backend.webdav_url.clone()
            } else {
                backend.folder_path.clone()
            };
            let id_toggle = backend.id.clone();
            let id_sync = backend.id.clone();
            let id_edit = backend.id.clone();
            let id_delete = backend.id.clone();
            let id_transfer = backend.id.clone();
            let enabled_now = backend.enabled;
            let transfer_selected =
                transfer_enabled && transfer_selected_id.as_deref() == Some(backend.id.as_str());
            let transfer_label = if !transfer_enabled {
                I18nKey::BackendTooltipEnableTransfer
            } else if transfer_selected {
                I18nKey::BackendTooltipTransferActive
            } else {
                I18nKey::BackendTooltipSetTransfer
            };
            let can_set_transfer = transfer_enabled && enabled_now;
            backend_rows.push(
                view()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0 * s))
                    .px(px(space::LG * s))
                    .py(px(space::MD * s))
                    .border_b_1()
                    .border_color(p.stroke)
                    .test_id(&format!("backend-card-{index}"))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0 * s))
                            .child(
                                text(backend.name.clone())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(12.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .number_of_lines(1),
                            )
                            .child(
                                text(status_text)
                                    .text_size(px(10.5 * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(status_color),
                            )
                            .child(text(last_sync).text_size(px(10.0 * s)).text_color(p.ink_3)),
                    )
                    .child(
                        text(location)
                            .text_size(px(10.5 * s))
                            .text_color(p.ink_3)
                            .number_of_lines(1),
                    )
                    .when(
                        status
                            .as_ref()
                            .is_some_and(|status| !status.status_message.is_empty()),
                        |card| {
                            let message = status
                                .as_ref()
                                .map(|status| status.status_message.clone())
                                .unwrap_or_default();
                            card.child(
                                text(message)
                                    .text_size(px(10.0 * s))
                                    .text_color(p.danger)
                                    .number_of_lines(2),
                            )
                        },
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0 * s))
                            .child(ui::chip_with_id(
                                p,
                                s,
                                &format!("backend-toggle-{index}"),
                                if enabled_now {
                                    I18nKey::ToggleOn.text().to_owned()
                                } else {
                                    I18nKey::ToggleOff.text().to_owned()
                                },
                                enabled_now,
                                move || store::toggle_backend_enabled(&id_toggle),
                            ))
                            .child(ui::chip_with_id(
                                p,
                                s,
                                &format!("backend-sync-{index}"),
                                I18nKey::SyncNow.text().to_owned(),
                                false,
                                move || store::sync_backend_now(Some(id_sync.clone())),
                            ))
                            .child(ui::chip_with_id(
                                p,
                                s,
                                &format!("backend-edit-{index}"),
                                I18nKey::BackendTooltipEdit.text().to_owned(),
                                false,
                                move || store::open_backend_edit(&id_edit),
                            ))
                            .child(ui::chip_with_id(
                                p,
                                s,
                                &format!("backend-transfer-{index}"),
                                transfer_label.text().to_owned(),
                                transfer_selected,
                                move || {
                                    if can_set_transfer && !transfer_selected {
                                        store::set_transfer_backend(&id_transfer);
                                    }
                                },
                            ))
                            .child(ui::chip_with_id(
                                p,
                                s,
                                &format!("backend-delete-{index}"),
                                I18nKey::BackendTooltipDelete.text().to_owned(),
                                false,
                                move || store::delete_backend(&id_delete),
                            )),
                    )
                    .into_element(),
            );
        }
    }
    let add_row = row(
        p,
        s,
        I18nKey::GroupBackends.text(),
        Some(I18nKey::SyncNeverSynced.text()),
        ui::chip_with_id(
            p,
            s,
            "backend-add",
            I18nKey::SyncAddBackend.text().to_owned(),
            true,
            store::open_backend_add,
        ),
    );
    let mut backend_group_rows = vec![add_row.into_element()];
    backend_group_rows.extend(backend_rows);
    let mut transfer_rows = vec![
        row(
            p,
            s,
            I18nKey::TransferStation.text(),
            Some(if has_enabled_backend {
                I18nKey::DescTransferStation.text()
            } else {
                I18nKey::TransferNoBackend.text()
            }),
            ui::toggle_chip_with_id(
                p,
                s,
                "transfer-station-toggle",
                if transfer_enabled {
                    I18nKey::ToggleOn.text().to_owned()
                } else {
                    I18nKey::ToggleOff.text().to_owned()
                },
                transfer_enabled,
                store::toggle_transfer_station,
            ),
        )
        .into_element(),
    ];
    if transfer_enabled {
        let days = [0u32, 1, 3, 7, 30];
        transfer_rows.push(
            row(
                p,
                s,
                I18nKey::TransferRetention.text(),
                Some(I18nKey::DescTransferRetention.text()),
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0 * s))
                    .children(days.iter().map(|days| {
                        let retention = *days;
                        ui::chip_with_id(
                            p,
                            s,
                            &format!("transfer-retention-{retention}"),
                            if retention == 0 {
                                I18nKey::TransferKeepForever.text().to_owned()
                            } else {
                                I18nKey::TransferRetentionDays.fmt(&[&retention.to_string()])
                            },
                            transfer_retention == retention,
                            move || store::set_transfer_retention_days(retention),
                        )
                        .into_element()
                    })),
            )
            .into_element(),
        );
    }
    let mut config_rows: Vec<AnyElement> = Vec::new();
    config_rows.push(
        row(
            p,
            s,
            I18nKey::ConfigSyncTitle.text(),
            Some(I18nKey::ConfigSyncDesc.text()),
            if config_backends.is_empty() {
                text(I18nKey::ConfigSyncNoBackend.text())
                    .text_size(px(11.0 * s))
                    .text_color(p.ink_3)
                    .into_element()
            } else {
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(4.0 * s))
                    .children(
                        config_backends
                            .iter()
                            .enumerate()
                            .map(|(index, (id, name))| {
                                let selected = config_selected.as_deref() == Some(id.as_str());
                                let id_click = id.clone();
                                ui::chip_with_id(
                                    p,
                                    s,
                                    &format!("config-sync-backend-{index}"),
                                    name.clone(),
                                    selected,
                                    move || store::config_sync_select_backend(&id_click),
                                )
                                .into_element()
                            }),
                    )
                    .into_element()
            },
        )
        .into_element(),
    );
    config_rows.push(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(space::SM * s))
            .px(px(space::LG * s))
            .py(px(space::MD * s))
            .child(config_sync_button(
                p,
                s,
                "config-sync-upload",
                I18nKey::ConfigSyncUpload.text(),
                true,
                !config_disabled,
                store::config_sync_request_upload,
            ))
            .child(config_sync_button(
                p,
                s,
                "config-sync-download",
                I18nKey::ConfigSyncApply.text(),
                false,
                !config_disabled,
                store::config_sync_request_download,
            ))
            .into_element(),
    );
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(
            p,
            s,
            I18nKey::GroupSyncMaster.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::TabSync.text(),
                    Some(I18nKey::DescSyncAuto.text()),
                    enabled,
                    move || {
                        store::save_sync_settings(|settings| {
                            settings.sync_enabled = !enabled;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::TabSync.text(),
                    Some(I18nKey::DescSyncAuto.text()),
                    auto,
                    move || {
                        store::save_sync_settings(|settings| {
                            settings.sync_auto_enabled = !auto;
                        });
                    },
                )
                .into_element(),
                row(
                    p,
                    s,
                    I18nKey::GroupSyncMaster.text(),
                    None,
                    ui::chip_with_id(
                        p,
                        s,
                        "sync-now-all",
                        I18nKey::SyncNow.text().to_owned(),
                        false,
                        || store::sync_backend_now(None),
                    ),
                )
                .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::GroupSyncOptions.text(),
            vec![
                toggle_row(
                    p,
                    s,
                    I18nKey::SyncFavoritesOnly.text(),
                    Some(I18nKey::DescSyncFavorites.text()),
                    fav,
                    move || {
                        store::save_sync_settings(|settings| {
                            settings.sync_favorites_only = !fav;
                        });
                    },
                )
                .into_element(),
                toggle_row(
                    p,
                    s,
                    I18nKey::SyncIncludeImages.text(),
                    Some(I18nKey::DescSyncIncludeImages.text()),
                    images,
                    move || {
                        store::save_sync_settings(|settings| {
                            settings.sync_include_images = !images;
                        });
                    },
                )
                .into_element(),
            ],
        ))
        .child(group(p, s, I18nKey::GroupTransfer.text(), transfer_rows))
        .child(group(p, s, I18nKey::GroupConfigSync.text(), config_rows))
        .child(group(
            p,
            s,
            I18nKey::GroupBackends.text(),
            backend_group_rows,
        ))
}

fn config_sync_button(
    p: Palette,
    s: f32,
    id: &str,
    label: &str,
    primary: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_1()
        .h(px(30.0 * s))
        .items_center()
        .justify_center()
        .rounded(px(radius::SM * s))
        .bg(if primary { p.accent } else { p.hover })
        .opacity(if enabled { 1.0 } else { 0.45 })
        .test_id(id)
        .on_press(move || {
            if enabled {
                on_press();
            }
        })
        .child(
            text(label.to_owned())
                .text_size(px(12.0 * s))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if primary { p.on_accent } else { p.ink }),
        )
}

fn version_tab(p: Palette, s: f32) -> impl IntoElement {
    use clippi_core::services::update::UpdatePhase;
    let versions = changelog::versions();
    let current = changelog::version(env!("CLIPPI_APP_VERSION"));
    let auto_check = store::with_settings(|settings| settings.auto_check_updates);
    let (phase, available) =
        store::read(|rt| (rt.update_phase.clone(), rt.update_available.clone()));
    let (status, action_label, enabled, progress, action_id, is_error) = match &phase {
        UpdatePhase::Idle | UpdatePhase::UpToDate => (
            format!("✓ {}", I18nKey::VersionUpToDate.text()),
            I18nKey::VersionCheckNow.text().to_owned(),
            true,
            None,
            "check",
            false,
        ),
        UpdatePhase::Checking => (
            I18nKey::VersionChecking.text().to_owned(),
            I18nKey::VersionChecking.text().to_owned(),
            false,
            None,
            "",
            false,
        ),
        UpdatePhase::UpdateAvailable => {
            let latest = available
                .as_ref()
                .map(|info| info.latest_version.clone())
                .unwrap_or_default();
            (
                format!("● {} v{}", I18nKey::VersionFound.text(), latest),
                I18nKey::VersionDownload.text().to_owned(),
                true,
                None,
                "download",
                false,
            )
        }
        UpdatePhase::Downloading { progress } => (
            I18nKey::VersionDownloading.fmt(&[&progress.to_string()]),
            format!("{progress}%"),
            false,
            Some(*progress),
            "",
            false,
        ),
        UpdatePhase::Verifying => (
            I18nKey::VersionVerifying.text().to_owned(),
            I18nKey::VersionVerifying.text().to_owned(),
            false,
            None,
            "",
            false,
        ),
        UpdatePhase::Installing => (
            I18nKey::VersionInstalling.text().to_owned(),
            I18nKey::VersionInstalling.text().to_owned(),
            false,
            None,
            "",
            false,
        ),
        UpdatePhase::ReadyToRestart => (
            I18nKey::VersionReady.text().to_owned(),
            I18nKey::BtnRestartNow.text().to_owned(),
            true,
            None,
            "restart",
            false,
        ),
        UpdatePhase::Error(message) => (
            message.clone(),
            I18nKey::VersionCheckNow.text().to_owned(),
            true,
            None,
            "check",
            true,
        ),
    };
    let on_action = move || match action_id {
        "check" => store::check_update_manual(),
        "download" => store::start_update_download(),
        "restart" => store::restart_to_update(),
        _ => {}
    };
    let show_update_notes = available.as_ref().filter(|info| {
        !info.release_notes.trim().is_empty()
            && !matches!(
                phase,
                UpdatePhase::Idle | UpdatePhase::Checking | UpdatePhase::UpToDate
            )
    });
    let (notes_title, notes_body) = match show_update_notes {
        Some(info) => (
            format!(
                "{} · v{}",
                I18nKey::VersionReleaseNotes.text(),
                info.latest_version
            ),
            info.release_notes.clone(),
        ),
        None => (
            I18nKey::VersionCurrentReleaseNotes.text().to_owned(),
            current
                .map(|entry| entry.body.to_owned())
                .unwrap_or_else(|| I18nKey::PreviewEmpty.text().to_owned()),
        ),
    };
    let mut update_rows = vec![
        row(
            p,
            s,
            &format!(
                "{} v{}",
                clippi_core::core::channel::display_name(),
                env!("CLIPPI_APP_VERSION")
            ),
            None,
            ui::action_button(p, s, action_label, true, false, enabled, on_action),
        )
        .into_element(),
        view()
            .w_full()
            .px(px(space::LG * s))
            .pb(px(space::MD * s))
            .child(
                text(status)
                    .text_size(px(10.5 * s))
                    .text_color(if is_error { p.danger } else { p.accent })
                    .number_of_lines(3),
            )
            .into_element(),
    ];
    if let Some(progress) = progress {
        update_rows.push(
            view()
                .w_full()
                .px(px(space::LG * s))
                .pb(px(space::MD * s))
                .child(
                    view()
                        .w_full()
                        .h(px(4.0 * s))
                        .rounded(px(radius::SM * s))
                        .bg(p.stroke)
                        .overflow_hidden()
                        .child(
                            view()
                                .h_full()
                                .w(relative(progress as f32 / 100.0))
                                .rounded(px(radius::SM * s))
                                .bg(p.accent),
                        ),
                )
                .into_element(),
        );
    }
    update_rows.push(
        toggle_row(
            p,
            s,
            I18nKey::SettingAutoCheckUpdate.text(),
            None,
            auto_check,
            move || {
                store::save_settings(|settings| {
                    settings.auto_check_updates = !auto_check;
                });
            },
        )
        .into_element(),
    );
    view()
        .flex()
        .flex_col()
        .gap(px(space::MD * s))
        .child(group(p, s, I18nKey::GroupUpdate.text(), update_rows))
        .child(group(
            p,
            s,
            notes_title,
            vec![
                view()
                    .flex()
                    .flex_col()
                    .gap(px(4.0 * s))
                    .px(px(space::LG * s))
                    .py(px(space::MD * s))
                    .child(text(notes_body).text_size(px(11.5 * s)).text_color(p.ink_2))
                    .into_element(),
            ],
        ))
        .child(group(
            p,
            s,
            I18nKey::Changelog.text(),
            versions
                .iter()
                .take(8)
                .map(|entry| {
                    row(
                        p,
                        s,
                        &format!(
                            "v{}{}",
                            entry.version,
                            entry
                                .date
                                .map(|date| format!(" · {date}"))
                                .unwrap_or_default()
                        ),
                        None,
                        text(if current.is_some_and(|cur| cur.version == entry.version) {
                            I18nKey::TabVersion.text()
                        } else {
                            ""
                        })
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3),
                    )
                    .into_element()
                })
                .collect(),
        ))
}
