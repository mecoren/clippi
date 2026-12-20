//! 设置页：6 个标签（通用 / 剪贴板 / 快捷键 / 数据 / 同步 / 版本）+ 更新日志子页。
//!
//! 所有改动即时保存并生效（主题 / 语言 / 字号即时刷新）；危险操作（清空数据、恢复备份）
//! 走两步确认，每步 5 秒冷静期（`ConfirmDialog` 同口径）。

use std::path::PathBuf;

use clippi_core::core::backup::BackupContents;
use clippi_core::core::changelog;
use clippi_core::core::click_action::{ClickAction, ClickActions};
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::BackendConfig;
use clippi_core::services::update::{UpdateInfo, UpdatePhase};
use rune::{El, Icon, ScrollSpec, Tx, col, el, row, text, text_input};

use crate::state::{State, View};
use crate::theme::{self, Palette, Typography, radius, space};
use crate::ui::{self, icons};

/// 六个标签（文案键 + 图标）。
const TABS: [(I18nKey, &Icon); 6] = [
    (I18nKey::TabGeneral, &icons::SETTINGS),
    (I18nKey::TabClipboard, &icons::CLIPBOARD_PASTE),
    (I18nKey::TabHotkey, &icons::KEYBOARD),
    (I18nKey::TabData, &icons::ARCHIVE),
    (I18nKey::TabSync, &icons::CLOUD),
    (I18nKey::TabVersion, &icons::INFO),
];

pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let _ = window_width;
    let header = row()
        .key("settings-header")
        .w_full()
        .h(36.0)
        .px(space::LG)
        .gap(8.0)
        .center_y()
        .child(
            el().key("settings-back")
                .role("button")
                .label(I18nKey::SettingsBack.text().to_owned())
                .help(I18nKey::SettingsBack.text().to_owned())
                .focusable(true)
                .size(28.0, 28.0)
                .radius(radius::PILL)
                .center()
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .hover_fill(p.glass_hover)
                .on_press(|s: &mut State, _tx: &mut Tx| {
                    if s.ui.changelog_detail.is_some() {
                        s.ui.changelog_detail = None;
                    } else {
                        s.view = View::Clipboard;
                    }
                })
                .child(ui::glyph(&icons::ARROW_LEFT, 15.0, p.ink)),
        )
        .child(
            text(if s.ui.changelog_detail.is_some() {
                I18nKey::Changelog.text().to_owned()
            } else {
                I18nKey::SettingsTitle.text().to_owned()
            })
            .font(t.title)
            .color(p.ink)
            .grow(1.0),
        );

    let mut tabs = row()
        .key("settings-tabs")
        .w_full()
        .px(space::LG)
        .pb(6.0)
        .gap(4.0)
        .flex_wrap();
    for (index, (label, icon)) in TABS.iter().enumerate() {
        let active = s.ui.settings_tab == index;
        let title = label.text();
        tabs = tabs.child(ui::filter_chip(
            p,
            t,
            format!("settings-tab-{index}"),
            icon,
            Some(title),
            active,
            title,
            move |s: &mut State, _tx: &mut Tx| s.open_settings_tab(index),
        ));
    }

    let mut content = col().w_full().gap(10.0).pb(12.0);
    if let Some(version) = s.ui.changelog_detail.as_deref() {
        content = content.child(changelog_detail(version, p, t));
    } else {
        content = match s.ui.settings_tab {
            1 => clips_tab(s, p, t),
            2 => keys_tab(s, p, t),
            3 => data_tab(s, p, t),
            4 => sync_tab(s, p, t),
            5 => about_tab(s, p, t),
            _ => general_tab(s, p, t),
        };
    }

    let body = col()
        .key("settings-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::LG)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(10.0)
        .child(content);

    col()
        .key("settings-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(tabs)
        .child(body)
}

// ── 控件原语 ────────────────────────────────────────────────────────────────

fn section(p: &Palette, t: &Typography, title: I18nKey, rows: Vec<El>) -> El {
    let mut card = col()
        .w_full()
        .radius(radius::CARD)
        .fill(p.card())
        .border(1.0, p.hairline)
        .padding(2.0)
        .gap(2.0);
    for row in rows {
        card = card.child(row);
    }
    col()
        .key(format!("settings-section-{}", title.text()))
        .w_full()
        .gap(4.0)
        .child(
            text(title.text().to_owned())
                .font(t.caption)
                .color(p.titanium_2)
                .px(4.0),
        )
        .child(card)
}

fn switch(p: &Palette, on: bool) -> El {
    let mut track = row()
        .size(30.0, 18.0)
        .radius(radius::PILL)
        .px(2.0)
        .center_y()
        .fill(if on { p.accent } else { p.switch_off });
    track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.child(
        el().size(14.0, 14.0)
            .radius(radius::PILL)
            .fill(theme::rgba(0xFFFFFF, 0.96)),
    )
}

fn row_text(t: &Typography, p: &Palette, title: String, desc: Option<String>) -> El {
    let mut col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title).font(t.body).color(p.ink));
    if let Some(desc) = desc {
        col = col.child(text(desc).font(t.caption).color(p.titanium_2).wrap());
    }
    col
}

fn toggle_row(
    p: &Palette,
    t: &Typography,
    key: &'static str,
    title: I18nKey,
    desc: String,
    on: bool,
    on_toggle: fn(&mut State, bool),
) -> El {
    let title_s = title.text().to_owned();
    row()
        .key(key)
        .role("switch")
        .label(title_s.clone())
        .checked(on)
        .focusable(true)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .hover_fill(p.on_card(p.hover))
        .on_press(move |s: &mut State, _tx: &mut Tx| on_toggle(s, !on))
        .child(row_text(t, p, title_s, Some(desc)))
        .child(switch(p, on))
}

#[allow(clippy::too_many_arguments)]
fn choice_row(
    p: &Palette,
    t: &Typography,
    key: &'static str,
    title: I18nKey,
    desc: Option<String>,
    options: &[(&'static str, I18nKey)],
    current: &str,
    on_pick: fn(&mut State, &'static str),
) -> El {
    let title_s = title.text().to_owned();
    let mut chips = row().w_full().gap(4.0).flex_wrap();
    for (id, label) in options {
        let active = *id == current;
        let label_s = label.text().to_owned();
        let id = *id;
        chips = chips.child(
            el().key(format!("{key}-{id}"))
                .role("radio")
                .label(label_s.clone())
                .checked(active)
                .focusable(true)
                .h(22.0)
                .px(8.0)
                .center_y()
                .radius(radius::PILL)
                .fill(if active { p.accent_soft() } else { p.glass })
                .border(
                    1.0,
                    if active {
                        theme::mix(p.glass_rim, p.accent, 0.3)
                    } else {
                        p.glass_rim
                    },
                )
                .hover_fill(if active {
                    p.accent_soft()
                } else {
                    p.glass_hover
                })
                .on_press(move |s: &mut State, _tx: &mut Tx| on_pick(s, id))
                .child(text(label_s).font(t.caption).color(if active {
                    p.accent
                } else {
                    p.titanium
                })),
        );
    }
    col()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(6.0)
        .child(row_text(t, p, title_s, desc))
        .child(chips)
}

fn action_button(
    p: &Palette,
    t: &Typography,
    key: impl Into<String>,
    label: String,
    danger: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let fg = if danger { p.ember } else { p.accent };
    el().key(key.into())
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(24.0)
        .px(10.0)
        .center_y()
        .radius(radius::PILL)
        .fill(if danger { p.control } else { p.accent_soft() })
        .border(1.0, if danger { p.hairline } else { p.glass_rim })
        .hover_fill(if danger {
            p.control_hover
        } else {
            p.accent_soft()
        })
        .on_press(on_press)
        .child(text(label).font(t.caption).color(fg))
}

#[allow(clippy::too_many_arguments)]
fn action_row(
    p: &Palette,
    t: &Typography,
    key: &'static str,
    title: I18nKey,
    desc: Option<String>,
    button_label: String,
    danger: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let title_s = title.text().to_owned();
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .child(row_text(t, p, title_s, desc))
        .child(action_button(
            p,
            t,
            format!("{key}-action"),
            button_label,
            danger,
            on_press,
        ))
}

#[allow(clippy::too_many_arguments)]
fn stepper_row(
    p: &Palette,
    t: &Typography,
    key: &'static str,
    title: I18nKey,
    desc: String,
    value: String,
    dec: fn(&mut State, &mut Tx),
    inc: fn(&mut State, &mut Tx),
) -> El {
    let title_s = title.text().to_owned();
    let dec_key = format!("{key}-dec");
    let inc_key = format!("{key}-inc");
    let dec_key = intern_key(dec_key);
    let inc_key = intern_key(inc_key);
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(4.0)
        .center_y()
        .child(row_text(t, p, title_s, Some(desc)))
        .child(step_button(p, t, dec_key, "-", dec))
        .child(text(value).font(t.body_medium).color(p.ink))
        .child(step_button(p, t, inc_key, "+", inc))
}

fn step_button(
    p: &Palette,
    t: &Typography,
    key: String,
    glyph: &'static str,
    on_press: fn(&mut State, &mut Tx),
) -> El {
    el().key(key)
        .role("button")
        .label(glyph.to_owned())
        .focusable(true)
        .size(22.0, 22.0)
        .radius(radius::SM)
        .center()
        .fill(p.glass)
        .border(1.0, p.glass_rim)
        .hover_fill(p.glass_hover)
        .on_press(move |s: &mut State, tx: &mut Tx| on_press(s, tx))
        .child(text(glyph).font(t.body_medium).color(p.ink))
}

fn intern_key(key: String) -> String {
    key
}

// ── 通用 ────────────────────────────────────────────────────────────────────

fn general_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;

    let startup = vec![
        toggle_row(
            p,
            t,
            "set-auto-start",
            I18nKey::SettingAutoStart,
            I18nKey::DescAutoStart.text().to_owned(),
            set.auto_start,
            |s, v| {
                s.app.settings.auto_start = v;
                if let Err(error) = clippi_core::core::settings::set_auto_start(v) {
                    log::warn!("auto start: {error}");
                    s.show_toast(I18nKey::ToastAutoStartFailed.text().to_owned(), true);
                }
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-silent-start",
            I18nKey::SettingSilentStart,
            I18nKey::DescSilentStart.text().to_owned(),
            set.silent_start,
            |s, v| {
                s.app.settings.silent_start = v;
                s.save_settings();
            },
        ),
    ];

    let window = vec![
        toggle_row(
            p,
            t,
            "set-auto-hide",
            I18nKey::SettingAutoHide,
            I18nKey::DescAutoHide.text().to_owned(),
            set.auto_hide,
            |s, v| {
                s.app.settings.auto_hide = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-reset-clipboard",
            I18nKey::SettingAlwaysResetToClipboard,
            I18nKey::DescAlwaysResetToClipboard.text().to_owned(),
            set.always_reset_to_clipboard,
            |s, v| {
                s.app.settings.always_reset_to_clipboard = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-hide-taskbar",
            I18nKey::SettingHideTaskbar,
            I18nKey::DescHideTaskbar.text().to_owned(),
            set.hide_taskbar_icon,
            |s, v| {
                s.app.settings.hide_taskbar_icon = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-block-sys",
            I18nKey::SettingBlockSysBehavior,
            I18nKey::DescBlockSysBehavior.text().to_owned(),
            set.block_system_window_behaviors,
            |s, v| {
                s.app.settings.block_system_window_behaviors = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-emoji-enabled",
            I18nKey::EmojiEnable,
            I18nKey::EmojiEnableDesc.text().to_owned(),
            set.emoji_panel_enabled,
            |s, v| {
                s.app.settings.emoji_panel_enabled = v;
                s.save_settings();
            },
        ),
    ];

    let appearance = vec![
        choice_row(
            p,
            t,
            "set-theme",
            I18nKey::SettingTheme,
            Some(I18nKey::DescTheme.text().to_owned()),
            &[
                ("system", I18nKey::ThemeSystem),
                ("dark", I18nKey::ThemeDark),
                ("light", I18nKey::ThemeLight),
            ],
            &set.theme,
            |s, id| {
                s.app.settings.theme = id.to_owned();
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-theme-color",
            I18nKey::SettingThemeColor,
            Some(I18nKey::DescThemeColor.text().to_owned()),
            &[
                ("default", I18nKey::ThemeColorDefault),
                ("system", I18nKey::ThemeColorSystem),
            ],
            &set.theme_color,
            |s, id| {
                s.app.settings.theme_color = id.to_owned();
                s.save_settings();
            },
        ),
        value_row(
            p,
            t,
            "set-font-family",
            I18nKey::SettingFontFamily,
            I18nKey::DescFontFamily.text().to_owned(),
            if set.font_family.is_empty() {
                I18nKey::FontFamilySystem.text().to_owned()
            } else {
                set.font_family.clone()
            },
        ),
        choice_row(
            p,
            t,
            "set-font-size",
            I18nKey::SettingFontSize,
            Some(I18nKey::DescFontSize.text().to_owned()),
            &[
                ("compact", I18nKey::FontSizeCompact),
                ("standard", I18nKey::FontSizeStandard),
                ("large", I18nKey::FontSizeLarge),
                ("xlarge", I18nKey::FontSizeXLarge),
            ],
            &set.font_size_level,
            |s, id| {
                s.app.settings.font_size_level = id.to_owned();
                s.app.settings.font_size_scale = Some(theme::level_scale(id));
                s.save_settings();
            },
        ),
    ];

    let ui_motion_id = match set.ui_motion {
        Some(true) => "on",
        Some(false) => "off",
        None => "follow",
    };
    let window_motion_id = match set.window_motion {
        Some(true) => "on",
        Some(false) => "off",
        None => "follow",
    };
    let motion = vec![
        choice_row(
            p,
            t,
            "set-window-motion",
            I18nKey::SettingWindowMotion,
            Some(I18nKey::DescWindowMotion.text().to_owned()),
            &[
                ("follow", I18nKey::ThemeSystem),
                ("on", I18nKey::ToggleOn),
                ("off", I18nKey::ToggleOff),
            ],
            window_motion_id,
            |s, id| {
                s.app.settings.window_motion = match id {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => None,
                };
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-ui-motion",
            I18nKey::SettingUiMotion,
            Some(I18nKey::DescUiMotion.text().to_owned()),
            &[
                ("follow", I18nKey::ThemeSystem),
                ("on", I18nKey::ToggleOn),
                ("off", I18nKey::ToggleOff),
            ],
            ui_motion_id,
            |s, id| {
                s.app.settings.ui_motion = match id {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => None,
                };
                s.save_settings();
            },
        ),
    ];

    let language_id = match set.language.as_str() {
        "zh_CN" => "zh_CN",
        "en" => "en",
        _ => "system",
    };
    let language = vec![choice_row(
        p,
        t,
        "set-language",
        I18nKey::SettingLanguage,
        Some(I18nKey::DescLanguage.text().to_owned()),
        &[
            ("system", I18nKey::LangSystem),
            ("zh_CN", I18nKey::LangZh),
            ("en", I18nKey::LangEn),
        ],
        language_id,
        |s, id| {
            s.app.settings.language = if id == "system" {
                String::new()
            } else {
                id.to_owned()
            };
            s.apply_language_now();
            s.refresh_theme();
        },
    )];

    let position = vec![choice_row(
        p,
        t,
        "set-position",
        I18nKey::SettingPosition,
        Some(I18nKey::DescPosition.text().to_owned()),
        &[
            ("center", I18nKey::PosCenter),
            ("follow", I18nKey::PosFollow),
            ("remember", I18nKey::PosRemember),
        ],
        &set.window_position_mode,
        |s, id| {
            s.app.settings.window_position_mode = id.to_owned();
            s.save_settings();
        },
    )];

    col()
        .key("settings-general")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupStartup, startup))
        .child(section(p, t, I18nKey::GroupWindow, window))
        .child(section(p, t, I18nKey::GroupAppearance, appearance))
        .child(section(p, t, I18nKey::GroupMotion, motion))
        .child(section(p, t, I18nKey::GroupLanguage, language))
        .child(section(p, t, I18nKey::GroupPosition, position))
}

fn value_row(
    p: &Palette,
    t: &Typography,
    key: &'static str,
    title: I18nKey,
    desc: String,
    value: String,
) -> El {
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .child(row_text(t, p, title.text().to_owned(), Some(desc)))
        .child(
            text(value)
                .font(t.caption)
                .color(p.titanium)
                .max_w(140.0)
                .truncate(),
        )
}

// ── 剪贴板 ──────────────────────────────────────────────────────────────────

fn clips_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;

    let detection = vec![
        toggle_row(
            p,
            t,
            "set-record-images",
            I18nKey::SettingRecordImages,
            desc_i18n(
                I18nKey::DescRecordImagesOn,
                I18nKey::DescRecordImagesOff,
                set.record_images,
            ),
            set.record_images,
            |s, v| {
                s.app.settings.record_images = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-record-files",
            I18nKey::SettingRecordFiles,
            desc_i18n(
                I18nKey::DescRecordFilesOn,
                I18nKey::DescRecordFilesOff,
                set.record_files,
            ),
            set.record_files,
            |s, v| {
                s.app.settings.record_files = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-ocr",
            I18nKey::SettingOcr,
            desc_i18n(I18nKey::DescOcrOn, I18nKey::DescOcrOff, set.ocr_enabled),
            set.ocr_enabled,
            |s, v| {
                s.app.settings.ocr_enabled = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-qr",
            I18nKey::SettingQr,
            desc_i18n(I18nKey::DescQrOn, I18nKey::DescQrOff, set.qr_enabled),
            set.qr_enabled,
            |s, v| {
                s.app.settings.qr_enabled = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-detect-links",
            I18nKey::SettingDetectLinks,
            desc_i18n(
                I18nKey::DescDetectLinksOn,
                I18nKey::DescDetectLinksOff,
                set.auto_detect_links,
            ),
            set.auto_detect_links,
            |s, v| {
                s.app.settings.auto_detect_links = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-delete-link-source",
            I18nKey::SettingDeleteLinkSource,
            desc_i18n(
                I18nKey::DescDeleteLinkSourceOn,
                I18nKey::DescDeleteLinkSourceOff,
                set.delete_source_after_link_extraction,
            ),
            set.delete_source_after_link_extraction,
            |s, v| {
                s.app.settings.delete_source_after_link_extraction = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-fetch-url-title",
            I18nKey::SettingAutoFetchUrlTitle,
            desc_i18n(
                I18nKey::DescFetchUrlTitleOn,
                I18nKey::DescFetchUrlTitleOff,
                set.auto_fetch_url_title,
            ),
            set.auto_fetch_url_title,
            |s, v| {
                s.app.settings.auto_fetch_url_title = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-filter-foreign-paths",
            I18nKey::SettingFilterForeignPaths,
            desc_i18n(
                I18nKey::DescFilterForeignPathsOn,
                I18nKey::DescFilterForeignPathsOff,
                set.filter_foreign_paths,
            ),
            set.filter_foreign_paths,
            |s, v| {
                s.app.settings.filter_foreign_paths = v;
                s.save_settings();
                s.app.reload_items();
            },
        ),
    ];

    let mut display = vec![
        toggle_row(
            p,
            t,
            "set-sort-created",
            I18nKey::SettingSortCreated,
            desc_i18n(
                I18nKey::DescSortFirst,
                I18nKey::DescSortLast,
                set.sort_by_created,
            ),
            set.sort_by_created,
            |s, v| {
                s.app.settings.sort_by_created = v;
                s.save_settings();
                s.app.reload_items();
            },
        ),
        toggle_row(
            p,
            t,
            "set-search-fav-first",
            I18nKey::SettingSearchFavoritesFirst,
            desc_i18n(
                I18nKey::DescSearchFavoritesFirstOn,
                I18nKey::DescSearchFavoritesFirstOff,
                set.search_favorites_first,
            ),
            set.search_favorites_first,
            |s, v| {
                s.app.settings.search_favorites_first = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-show-source",
            I18nKey::SettingShowSource,
            desc_i18n(
                I18nKey::DescShowSourceOn,
                I18nKey::DescShowSourceOff,
                set.show_source_app,
            ),
            set.show_source_app,
            |s, v| {
                s.app.settings.show_source_app = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-show-original",
            I18nKey::SettingShowOriginal,
            desc_i18n(
                I18nKey::DescShowOriginalOn,
                I18nKey::DescShowOriginalOff,
                set.show_original_on_hover,
            ),
            set.show_original_on_hover,
            |s, v| {
                s.app.settings.show_original_on_hover = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-scroll-top",
            I18nKey::SettingScrollTop,
            desc_i18n(
                I18nKey::DescScrollTopOn,
                I18nKey::DescScrollTopOff,
                set.auto_scroll_to_top,
            ),
            set.auto_scroll_to_top,
            |s, v| {
                s.app.settings.auto_scroll_to_top = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-auto-focus-search",
            I18nKey::SettingAutoFocusSearch,
            desc_i18n(
                I18nKey::DescAutoFocusSearchOn,
                I18nKey::DescAutoFocusSearchOff,
                set.auto_focus_search,
            ),
            set.auto_focus_search,
            |s, v| {
                s.app.settings.auto_focus_search = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-clear-search",
            I18nKey::SettingClearSearchOnShow,
            desc_i18n(
                I18nKey::DescClearSearchOnShowOn,
                I18nKey::DescClearSearchOnShowOff,
                set.clear_search_on_show,
            ),
            set.clear_search_on_show,
            |s, v| {
                s.app.settings.clear_search_on_show = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-alt-shortcuts",
            I18nKey::SettingAltShortcuts,
            desc_i18n(
                I18nKey::DescAltShortcutsOn,
                I18nKey::DescAltShortcutsOff,
                set.alt_shortcuts_enabled,
            ),
            set.alt_shortcuts_enabled,
            |s, v| {
                s.app.settings.alt_shortcuts_enabled = v;
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-card-height",
            I18nKey::SettingCardHeight,
            Some(I18nKey::DescCardHeight.text().to_owned()),
            &[
                ("low", I18nKey::CardHeightShort),
                ("medium", I18nKey::CardHeightMed),
                ("high", I18nKey::CardHeightTall),
                ("auto", I18nKey::CardHeightAuto),
            ],
            &set.card_height_mode,
            |s, id| {
                s.app.settings.card_height_mode = id.to_owned();
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-plain-content",
            I18nKey::SettingPlainContent,
            desc_i18n(
                I18nKey::DescPlainContentOn,
                I18nKey::DescPlainContentOff,
                set.plain_content_preview,
            ),
            set.plain_content_preview,
            |s, v| {
                s.app.settings.plain_content_preview = v;
                s.save_settings();
            },
        ),
    ];

    let pointer = click_actions(s);
    display.extend([
        toggle_row(
            p,
            t,
            "set-copy-plain",
            I18nKey::SettingCopyPlain,
            desc_i18n(
                I18nKey::DescCopyPlainOn,
                I18nKey::DescCopyPlainOff,
                set.copy_as_plain_text,
            ),
            set.copy_as_plain_text,
            |s, v| {
                s.app.settings.copy_as_plain_text = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-confirm-delete",
            I18nKey::SettingConfirmDelete,
            desc_i18n(
                I18nKey::DescConfirmDeleteOn,
                I18nKey::DescConfirmDeleteOff,
                set.confirm_delete,
            ),
            set.confirm_delete,
            |s, v| {
                s.app.settings.confirm_delete = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-edit-auto-save",
            I18nKey::SettingEditAutoSave,
            desc_i18n(
                I18nKey::DescEditAutoSaveOn,
                I18nKey::DescEditAutoSaveOff,
                set.edit_auto_save,
            ),
            set.edit_auto_save,
            |s, v| {
                s.app.settings.edit_auto_save = v;
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-merge-sep",
            I18nKey::SettingMergeSeparator,
            Some(I18nKey::DescMergeSeparator.text().to_owned()),
            &[
                ("newline", I18nKey::MergeSepNewline),
                ("space", I18nKey::MergeSepSpace),
                ("comma", I18nKey::MergeSepComma),
                ("none", I18nKey::MergeSepNone),
            ],
            &set.merge_separator,
            |s, id| {
                s.app.settings.merge_separator = id.to_owned();
                s.save_settings();
            },
        ),
    ]);

    let click_opts: &[(&'static str, I18nKey)] = &[
        ("none", I18nKey::ClickActionNone),
        ("copy", I18nKey::ClickActionCopy),
        ("paste", I18nKey::ClickActionPaste),
    ];
    let pointer_rows = vec![
        choice_row(
            p,
            t,
            "set-left-single",
            I18nKey::SettingLeftClickSingle,
            Some(I18nKey::DescPointerActions.text().to_owned()),
            click_opts,
            pointer.single.id(),
            |s, id| {
                set_click_action(s, 0, id);
            },
        ),
        choice_row(
            p,
            t,
            "set-left-double",
            I18nKey::SettingLeftClickDouble,
            None,
            click_opts,
            pointer.double.id(),
            |s, id| {
                set_click_action(s, 1, id);
            },
        ),
        choice_row(
            p,
            t,
            "set-middle-click",
            I18nKey::SettingMiddleClick,
            None,
            click_opts,
            pointer.middle.id(),
            |s, id| {
                set_click_action(s, 2, id);
            },
        ),
    ];

    let mut preview = vec![
        toggle_row(
            p,
            t,
            "set-preview-hover",
            I18nKey::SettingPreviewHover,
            desc_i18n(
                I18nKey::DescPreviewHoverOn,
                I18nKey::DescPreviewHoverOff,
                set.preview_hover_enabled,
            ),
            set.preview_hover_enabled,
            |s, v| {
                s.app.settings.preview_hover_enabled = v;
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-preview-delay",
            I18nKey::SettingPreviewDelay,
            Some(I18nKey::DescPreviewDelay.text().to_owned()),
            &[
                ("300", I18nKey::PreviewDelayFast),
                ("500", I18nKey::PreviewDelayNormal),
                ("1000", I18nKey::PreviewDelaySlow),
            ],
            &set.preview_hover_delay_ms.to_string(),
            |s, id| {
                s.app.settings.preview_hover_delay_ms = id.parse().unwrap_or(500);
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-copy-sound",
            I18nKey::SettingCopySound,
            desc_i18n(
                I18nKey::DescCopySoundOn,
                I18nKey::DescCopySoundOff,
                set.copy_sound_enabled,
            ),
            set.copy_sound_enabled,
            |s, v| {
                s.app.settings.copy_sound_enabled = v;
                s.save_settings();
            },
        ),
    ];

    // 隐私保护类型（4 类）
    let privacy: [(&'static str, I18nKey); 4] = [
        ("secret", I18nKey::PrivacySecret),
        ("phone", I18nKey::PrivacyPhone),
        ("email", I18nKey::PrivacyEmail),
        ("link", I18nKey::PrivacyLink),
    ];
    let mut privacy_chips = row().w_full().gap(4.0).flex_wrap();
    for (id, label) in privacy {
        let active = set.privacy_protection_types.iter().any(|v| v == id);
        let label_s = label.text().to_owned();
        let count = set.privacy_protection_types.len();
        let _ = count;
        privacy_chips = privacy_chips.child(
            el().key(format!("set-privacy-{id}"))
                .role("checkbox")
                .label(label_s.clone())
                .checked(active)
                .focusable(true)
                .h(22.0)
                .px(8.0)
                .center_y()
                .radius(radius::PILL)
                .fill(if active { p.accent_soft() } else { p.glass })
                .border(1.0, p.glass_rim)
                .on_press(move |s: &mut State, _tx: &mut Tx| {
                    let list = &mut s.app.settings.privacy_protection_types;
                    if let Some(pos) = list.iter().position(|v| v == id) {
                        list.remove(pos);
                    } else {
                        list.push(id.to_owned());
                    }
                    s.save_settings();
                })
                .child(text(label_s).font(t.caption).color(if active {
                    p.accent
                } else {
                    p.titanium
                })),
        );
    }
    preview.push(
        col()
            .key("set-privacy")
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(6.0)
            .child(row_text(
                t,
                p,
                I18nKey::PrivacyTypes.text().to_owned(),
                Some(I18nKey::PrivacyTypesHint.text().to_owned()),
            ))
            .child(privacy_chips),
    );

    let filtering = vec![
        toggle_row(
            p,
            t,
            "set-source-filter",
            I18nKey::SourceAppFilterEnable,
            I18nKey::SourceAppFilterDesc.text().to_owned(),
            set.source_app_filter_enabled,
            |s, v| {
                s.app.settings.source_app_filter_enabled = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-source-reset",
            I18nKey::SourceAppResetOnShow,
            I18nKey::SourceAppResetOnShowDesc.text().to_owned(),
            set.reset_source_filter_on_show,
            |s, v| {
                s.app.settings.reset_source_filter_on_show = v;
                s.save_settings();
            },
        ),
    ];

    col()
        .key("settings-clips")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupContentDetect, detection))
        .child(section(p, t, I18nKey::GroupListDisplay, display))
        .child(section(p, t, I18nKey::GroupPointerActions, pointer_rows))
        .child(section(p, t, I18nKey::GroupPreview, preview))
        .child(section(p, t, I18nKey::GroupFiltering, filtering))
}

fn desc_i18n(on: I18nKey, off: I18nKey, value: bool) -> String {
    if value { on.text() } else { off.text() }.to_owned()
}

fn click_actions(s: &State) -> ClickActions {
    s.app.settings.click_actions()
}

fn set_click_action(s: &mut State, which: usize, id: &'static str) {
    let mut current = s.app.settings.click_actions();
    let action = ClickAction::from_id(id).unwrap_or(ClickAction::None);
    match which {
        0 => current.single = action,
        1 => current.double = action,
        _ => current.middle = action,
    }
    let set = &mut s.app.settings;
    set.left_click_single = current.single.id().to_owned();
    set.left_click_double = current.double.id().to_owned();
    set.middle_click = current.middle.id().to_owned();
    s.save_settings();
}

// ── 快捷键 ──────────────────────────────────────────────────────────────────

fn keys_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;
    let recording = s.runtime.as_ref().and_then(|rt| rt.recording);

    let hotkey_row = |slot: u8,
                      key: &'static str,
                      title: I18nKey,
                      desc: I18nKey,
                      value: &str,
                      enabled: bool|
     -> El {
        let title_s = title.text().to_owned();
        let recording_this = recording == Some(slot);
        let display = if recording_this {
            I18nKey::HotkeyPressToRecord.text().to_owned()
        } else {
            clippi_core::platform::hotkey::hotkey_display(value)
        };
        row()
            .key(key)
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .child(row_text(t, p, title_s, Some(desc.text().to_owned())))
            .child(
                el().key(format!("{key}-record"))
                    .role("button")
                    .label(title.text().to_owned())
                    .focusable(true)
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .radius(radius::PILL)
                    .fill(if recording_this {
                        p.accent_soft()
                    } else {
                        p.glass
                    })
                    .border(1.0, p.glass_rim)
                    .on_press(move |s: &mut State, _tx: &mut Tx| {
                        s.request_hotkey_recording(slot);
                    })
                    .child(
                        text(if enabled {
                            display
                        } else {
                            I18nKey::HotkeyRecordingIdle.text().to_owned()
                        })
                        .font(t.caption)
                        .color(if recording_this {
                            p.accent
                        } else {
                            p.ink
                        }),
                    ),
            )
    };

    let hotkeys = vec![
        hotkey_row(
            0,
            "set-hotkey-main",
            I18nKey::HotkeyTabTitle,
            I18nKey::HotkeyRecordingIdle,
            &set.hotkey,
            true,
        ),
        toggle_row(
            p,
            t,
            "set-quick-enabled",
            I18nKey::SettingQuickWindow,
            I18nKey::DescQuickWindow.text().to_owned(),
            set.quick_hotkey_enabled,
            |s, v| {
                s.app.settings.quick_hotkey_enabled = v;
                s.save_settings();
            },
        ),
        hotkey_row(
            1,
            "set-hotkey-quick",
            I18nKey::QuickHotkeyLabel,
            I18nKey::DescQuickWindow,
            &set.quick_hotkey,
            set.quick_hotkey_enabled,
        ),
        hotkey_row(
            2,
            "set-hotkey-plain",
            I18nKey::HotkeyPastePlainLabel,
            I18nKey::HotkeyPastePlainDesc,
            &set.paste_plain_hotkey,
            true,
        ),
        toggle_row(
            p,
            t,
            "set-quick-sync-filters",
            I18nKey::SettingQuickSyncFilters,
            desc_i18n(
                I18nKey::DescQuickSyncFiltersOn,
                I18nKey::DescQuickSyncFiltersOff,
                set.quick_window_sync_filters,
            ),
            set.quick_window_sync_filters,
            |s, v| {
                s.app.settings.quick_window_sync_filters = v;
                s.save_settings();
            },
        ),
    ];

    let winv = vec![
        toggle_row(
            p,
            t,
            "set-win-v-takeover",
            I18nKey::WinVTakeoverLabel,
            I18nKey::WinVTakeoverDesc.text().to_owned(),
            set.replace_system_win_v,
            |s, v| {
                s.app.settings.replace_system_win_v = v;
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-win-v-target",
            I18nKey::WinVTargetLabel,
            Some(I18nKey::WinVTargetDescQuick.text().to_owned()),
            &[
                ("quick", I18nKey::WinVTargetQuick),
                ("main", I18nKey::WinVTargetMain),
            ],
            if set.win_v_opens_quick_window {
                "quick"
            } else {
                "main"
            },
            |s, id| {
                s.app.settings.win_v_opens_quick_window = id == "quick";
                s.save_settings();
            },
        ),
    ];

    let mut lists = vec![
        value_row(
            p,
            t,
            "set-hotkey-blacklist",
            I18nKey::HotkeyBlacklist,
            I18nKey::HotkeyBlacklistEmptyHint.text().to_owned(),
            blacklist_summary(&set.hotkey_blacklist),
        ),
        value_row(
            p,
            t,
            "set-clipboard-blacklist",
            I18nKey::ClipboardAppBlacklistTitle,
            I18nKey::ClipboardAppBlacklistEmptyHint.text().to_owned(),
            blacklist_summary(&set.clipboard_app_blacklist),
        ),
    ];
    let configured = set
        .latest_hotkeys
        .iter()
        .filter(|e| !e.hotkey.is_empty())
        .count();
    lists.push(value_row(
        p,
        t,
        "set-latest-summary",
        I18nKey::LatestHotkeysTitle,
        I18nKey::LatestHotkeysConfigured.fmt(&[&configured.to_string()]),
        String::new(),
    ));
    for (index, entry) in set.latest_hotkeys.iter().enumerate() {
        let slot = 3 + index as u8;
        let recording_this = recording == Some(slot);
        let label = if recording_this {
            I18nKey::LatestHotkeyRecording.text().to_owned()
        } else if entry.hotkey.is_empty() {
            I18nKey::LatestHotkeyClickRecord.text().to_owned()
        } else {
            clippi_core::platform::hotkey::hotkey_display(&entry.hotkey)
        };
        lists.push(
            row()
                .key(format!("latest-hotkey-{index}"))
                .role("button")
                .label(format!("#{}", index + 1))
                .focusable(true)
                .w_full()
                .px(8.0)
                .py(4.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.on_card(p.hover))
                .on_press(move |s: &mut State, _tx: &mut Tx| s.request_hotkey_recording(slot))
                .child(
                    text(format!("#{}", index + 1))
                        .font(t.caption)
                        .color(p.titanium)
                        .w(24.0),
                )
                .child(text(label).font(t.body).color(if recording_this {
                    p.accent
                } else {
                    p.ink
                })),
        );
    }

    col()
        .key("settings-keys")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupHotkeys, hotkeys))
        .child(section(p, t, I18nKey::GroupWinVTakeover, winv))
        .child(section(p, t, I18nKey::GroupHotkeyLists, lists))
}

fn blacklist_summary(list: &[String]) -> String {
    if list.is_empty() {
        I18nKey::ClipboardAppBlacklistCount.fmt(&["0"])
    } else {
        list.join(", ")
    }
}

// ── 数据 ────────────────────────────────────────────────────────────────────

fn data_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;
    let db_path = set.resolve_db_path();
    let db_path_str = clippi_core::core::paths::without_verbatim_prefix(&db_path)
        .to_string_lossy()
        .into_owned();

    let storage = vec![
        row()
            .key("set-db-path")
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .child(row_text(
                t,
                p,
                I18nKey::SettingDbPath.text().to_owned(),
                Some(I18nKey::DescStorageChoose.text().to_owned()),
            ))
            .child(
                text(db_path_str)
                    .font(t.caption)
                    .color(p.titanium)
                    .max_w(160.0)
                    .truncate(),
            ),
    ];

    let backup_input = text_input(&s.ui.backup_path, t.body)
        .key("backup-path-input")
        .role("textbox")
        .label(I18nKey::DescLocalBackup.text().to_owned())
        .placeholder("clippi-backup.zip", p.titanium_2)
        .color(p.ink)
        .grow(1.0)
        .h(26.0)
        .on_edit(|s: &mut State| &mut s.ui.backup_path);
    let local_backup = vec![
        col()
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(6.0)
            .child(row_text(
                t,
                p,
                I18nKey::GroupLocalBackup.text().to_owned(),
                Some(I18nKey::DescLocalBackup.text().to_owned()),
            ))
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .h(28.0)
                            .px(6.0)
                            .radius(radius::MD)
                            .fill(p.control)
                            .border(1.0, p.hairline)
                            .child(backup_input),
                    )
                    .child(action_button(
                        p,
                        t,
                        "backup-create",
                        I18nKey::BtnLocalBackup.text().to_owned(),
                        false,
                        backup_create,
                    ))
                    .child(action_button(
                        p,
                        t,
                        "backup-restore",
                        I18nKey::BtnLocalRestore.text().to_owned(),
                        false,
                        backup_restore,
                    )),
            ),
    ];

    let max_label = if set.max_items == 0 {
        I18nKey::Unlimited.text().to_owned()
    } else {
        I18nKey::UnitItems.fmt(&[&set.max_items.to_string()])
    };
    let retention_label = if set.retention_days == 0 {
        I18nKey::Unlimited.text().to_owned()
    } else {
        I18nKey::UnitDays.fmt(&[&set.retention_days.to_string()])
    };
    let retention = vec![
        stepper_row(
            p,
            t,
            "set-max-items",
            I18nKey::SettingMaxItems,
            I18nKey::DescMaxItems.text().to_owned(),
            max_label,
            |s, _| {
                let v = &mut s.app.settings.max_items;
                *v = v.saturating_sub(50);
                s.save_settings();
            },
            |s, _| {
                let v = &mut s.app.settings.max_items;
                *v = v.saturating_add(50);
                s.save_settings();
            },
        ),
        stepper_row(
            p,
            t,
            "set-retention-days",
            I18nKey::SettingRetentionDays,
            I18nKey::DescRetentionDays.text().to_owned(),
            retention_label,
            |s, _| {
                let v = &mut s.app.settings.retention_days;
                *v = v.saturating_sub(1);
                s.save_settings();
            },
            |s, _| {
                let v = &mut s.app.settings.retention_days;
                *v = v.saturating_add(1);
                s.save_settings();
            },
        ),
    ];

    let cleanup = vec![
        choice_row(
            p,
            t,
            "set-cleanup-interval",
            I18nKey::SettingCleanup,
            Some(I18nKey::DescCleanup.text().to_owned()),
            &[
                ("daily", I18nKey::CleanupIntervalDaily),
                ("weekly", I18nKey::CleanupIntervalWeekly),
                ("never", I18nKey::CleanupIntervalNever),
            ],
            &set.cleanup_interval,
            |s, id| {
                s.app.settings.cleanup_interval = id.to_owned();
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-cleanup-stale",
            I18nKey::SettingCleanupStaleItems,
            I18nKey::DescCleanupStaleItems.text().to_owned(),
            set.cleanup_stale_items,
            |s, v| {
                s.app.settings.cleanup_stale_items = v;
                s.save_settings();
            },
        ),
        action_row(
            p,
            t,
            "set-cleanup-now",
            I18nKey::BtnCleanupNow,
            Some(I18nKey::DescCleanup.text().to_owned()),
            I18nKey::BtnCleanupNow.text().to_owned(),
            false,
            cleanup_now,
        ),
    ];

    let count = s.clearable_count();
    let danger = vec![
        toggle_row(
            p,
            t,
            "set-clear-fav",
            I18nKey::ConfirmClearDataIncludeFavorites,
            I18nKey::DescRetentionExempt.text().to_owned(),
            s.ui.clear_include_favorites,
            |s, v| {
                s.ui.clear_include_favorites = v;
            },
        ),
        toggle_row(
            p,
            t,
            "set-clear-tagged",
            I18nKey::ConfirmClearDataIncludeTagged,
            String::new(),
            s.ui.clear_include_tagged,
            |s, v| {
                s.ui.clear_include_tagged = v;
            },
        ),
        toggle_row(
            p,
            t,
            "set-clear-noted",
            I18nKey::ConfirmClearDataIncludeNoted,
            String::new(),
            s.ui.clear_include_noted,
            |s, v| {
                s.ui.clear_include_noted = v;
            },
        ),
        row()
            .key("set-clear-data")
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .child(row_text(
                t,
                p,
                I18nKey::SettingClearData.text().to_owned(),
                Some(I18nKey::ConfirmClearDataMsg.fmt(&[&count.to_string()])),
            ))
            .child(action_button(
                p,
                t,
                "clear-data-open",
                I18nKey::BtnClearData.text().to_owned(),
                true,
                |s, _| s.request_clear_data(),
            )),
    ];

    col()
        .key("settings-data")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupStorage, storage))
        .child(section(p, t, I18nKey::GroupRetention, retention))
        .child(section(p, t, I18nKey::GroupLocalBackup, local_backup))
        .child(section(p, t, I18nKey::GroupCleanup, cleanup))
        .child(section(p, t, I18nKey::GroupDanger, danger))
}

fn backup_create(s: &mut State, _tx: &mut Tx) {
    let path = s.ui.backup_path.text.trim().to_owned();
    if path.is_empty() {
        s.show_toast(I18nKey::LocalBackupFailed.text().to_owned(), true);
        return;
    }
    // 输入是目录或文件名：目录则用默认文件名。
    let mut target = PathBuf::from(&path);
    if target.is_dir() || path.ends_with(['/', '\\']) {
        target = target.join("clippi-backup.zip");
    }
    match clippi_core::core::backup::create_selected(
        &s.app.settings,
        &target,
        BackupContents::default(),
    ) {
        Ok(()) => s.show_toast(I18nKey::LocalBackupDone.text().to_owned(), false),
        Err(error) => {
            log::warn!("local backup failed: {error}");
            s.show_toast(I18nKey::LocalBackupFailed.text().to_owned(), true);
        }
    }
}

fn backup_restore(s: &mut State, _tx: &mut Tx) {
    let path = s.ui.backup_path.text.trim().to_owned();
    if path.is_empty() {
        s.show_toast(I18nKey::LocalRestoreFailed.text().to_owned(), true);
        return;
    }
    s.request_restore_backup(path);
}

fn cleanup_now(s: &mut State, _tx: &mut Tx) {
    let stats = clippi_core::core::cache_cleanup::run_cache_maintenance(&s.app.db);
    s.app.reload_items();
    let empty = stats.orphan_images == 0
        && stats.unreferenced_icons == 0
        && stats.editor_mirrors == 0
        && stats.expired_tombstones == 0;
    let message = if empty {
        I18nKey::ToastCleanupNone.text().to_owned()
    } else {
        I18nKey::ToastCleanupDone.text().to_owned()
    };
    s.show_toast(message, false);
}

// ── 同步 ────────────────────────────────────────────────────────────────────

fn sync_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;
    let master = vec![
        toggle_row(
            p,
            t,
            "set-sync-auto",
            I18nKey::GroupSyncMaster,
            I18nKey::DescSyncAuto.text().to_owned(),
            set.sync_auto_enabled,
            |s, v| {
                s.app.settings.sync_auto_enabled = v;
                s.save_settings();
            },
        ),
        choice_row(
            p,
            t,
            "set-sync-interval",
            I18nKey::SyncNow,
            None,
            &[
                ("30", I18nKey::SyncInterval30s),
                ("60", I18nKey::SyncInterval1m),
                ("600", I18nKey::SyncInterval10m),
                ("1800", I18nKey::SyncInterval30m),
            ],
            &set.sync_interval_secs.to_string(),
            |s, id| {
                s.app.settings.sync_interval_secs = id.parse().unwrap_or(60);
                s.save_settings();
            },
        ),
    ];
    let options = vec![
        toggle_row(
            p,
            t,
            "set-sync-fav",
            I18nKey::SyncFavoritesOnly,
            I18nKey::DescSyncFavorites.text().to_owned(),
            set.sync_favorites_only,
            |s, v| {
                s.app.settings.sync_favorites_only = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-sync-images",
            I18nKey::SyncIncludeImages,
            I18nKey::DescSyncIncludeImages.text().to_owned(),
            set.sync_include_images,
            |s, v| {
                s.app.settings.sync_include_images = v;
                s.save_settings();
            },
        ),
        toggle_row(
            p,
            t,
            "set-sync-compress",
            I18nKey::SyncCompressImages,
            I18nKey::DescSyncCompressImages.text().to_owned(),
            set.sync_compress_images,
            |s, v| {
                s.app.settings.sync_compress_images = v;
                s.save_settings();
            },
        ),
    ];
    let retention_label = if set.transfer_retention_days == 0 {
        I18nKey::TransferKeepForever.text().to_owned()
    } else {
        I18nKey::TransferRetentionDays.fmt(&[&set.transfer_retention_days.to_string()])
    };
    let transfer = vec![
        toggle_row(
            p,
            t,
            "set-transfer-enabled",
            I18nKey::TransferStation,
            I18nKey::DescTransferStation.text().to_owned(),
            set.transfer_station_enabled,
            |s, v| {
                s.app.settings.transfer_station_enabled = v;
                s.save_settings();
            },
        ),
        stepper_row(
            p,
            t,
            "set-transfer-retention",
            I18nKey::TransferRetention,
            I18nKey::DescTransferRetention.text().to_owned(),
            retention_label,
            |s, _| {
                let v = &mut s.app.settings.transfer_retention_days;
                *v = v.saturating_sub(1);
                s.save_settings();
            },
            |s, _| {
                let v = &mut s.app.settings.transfer_retention_days;
                *v = v.saturating_add(1);
                s.save_settings();
            },
        ),
    ];

    let mut backends = Vec::new();
    if set.sync_backends.is_empty() {
        backends.push(
            row().key("backend-empty").w_full().px(8.0).py(6.0).child(
                text(I18nKey::ConfigSyncNoBackend.text().to_owned())
                    .font(t.caption)
                    .color(p.titanium_2),
            ),
        );
    }
    for backend in &set.sync_backends {
        let id = backend.id.clone();
        let enabled = backend.enabled;
        let name = backend.name.clone();
        let kind = if backend.backend_type == "webdav" {
            I18nKey::BackendWebdav.text().to_owned()
        } else {
            I18nKey::BackendLocalFolder.text().to_owned()
        };
        let detail = if backend.backend_type == "webdav" {
            backend.webdav_url.clone()
        } else {
            backend.folder_path.clone()
        };
        let id_toggled = id.clone();
        let id_deleted = id.clone();
        backends.push(
            row()
                .key(format!("backend-{}", backend.id))
                .w_full()
                .px(8.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .child(row_text(t, p, format!("{name} · {kind}"), Some(detail)))
                .child(
                    el().key(format!("backend-enabled-{}", backend.id))
                        .role("switch")
                        .label(name.clone())
                        .checked(enabled)
                        .focusable(true)
                        .on_press(move |s: &mut State, _tx: &mut Tx| {
                            if let Some(b) = s
                                .app
                                .settings
                                .sync_backends
                                .iter_mut()
                                .find(|b| b.id == id_toggled)
                            {
                                b.enabled = !b.enabled;
                            }
                            s.save_settings();
                        })
                        .child(switch(p, enabled)),
                )
                .child(action_button(
                    p,
                    t,
                    format!("backend-delete-{}", backend.id),
                    I18nKey::BackendTooltipDelete.text().to_owned(),
                    true,
                    move |s, _| {
                        s.app.settings.sync_backends.retain(|b| b.id != id_deleted);
                        if s.app.settings.transfer_backend_id == id_deleted {
                            s.app.settings.transfer_backend_id.clear();
                        }
                        s.save_settings();
                    },
                )),
        );
    }
    backends.push(action_row(
        p,
        t,
        "backend-add-local",
        I18nKey::SyncAddBackend,
        Some(I18nKey::BackendLocalDesc.text().to_owned()),
        I18nKey::BackendLocalFolder.text().to_owned(),
        false,
        |s, _| add_backend(s, "local_folder"),
    ));
    backends.push(action_row(
        p,
        t,
        "backend-add-webdav",
        I18nKey::SyncAddBackend,
        Some(I18nKey::BackendWebdavDesc.text().to_owned()),
        I18nKey::BackendWebdav.text().to_owned(),
        false,
        |s, _| add_backend(s, "webdav"),
    ));

    let config_sync = vec![
        row()
            .key("set-config-sync")
            .w_full()
            .px(8.0)
            .py(6.0)
            .child(row_text(
                t,
                p,
                I18nKey::ConfigSyncTitle.text().to_owned(),
                Some(I18nKey::ConfigSyncDesc.text().to_owned()),
            )),
    ];

    col()
        .key("settings-sync")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupSyncMaster, master))
        .child(section(p, t, I18nKey::GroupSyncOptions, options))
        .child(section(p, t, I18nKey::GroupTransfer, transfer))
        .child(section(p, t, I18nKey::GroupBackends, backends))
        .child(section(p, t, I18nKey::GroupConfigSync, config_sync))
}

fn add_backend(s: &mut State, kind: &'static str) {
    let n = s.app.settings.sync_backends.len() + 1;
    let id = format!(
        "backend-{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let name = if kind == "webdav" {
        format!("WebDAV {n}")
    } else {
        format!("Local {n}")
    };
    s.app.settings.sync_backends.push(BackendConfig {
        id,
        enabled: true,
        backend_type: kind.to_owned(),
        name,
        folder_path: String::new(),
        device_name: String::new(),
        last_sync_at: String::new(),
        last_item_count: 0,
        last_tag_count: 0,
        sync_interval_secs: None,
        webdav_url: String::new(),
        webdav_root_url: String::new(),
        webdav_path: String::new(),
        webdav_username: String::new(),
        webdav_password: String::new(),
    });
    s.save_settings();
}

// ── 版本 / 更新日志 ─────────────────────────────────────────────────────────

fn about_tab(s: &State, p: &Palette, t: &Typography) -> El {
    let set = &s.app.settings;
    let version = clippi_core::core::channel::display_name();
    let (phase, info) = s
        .runtime
        .as_ref()
        .map(|rt| rt.update_state())
        .unwrap_or((UpdatePhase::Idle, None));

    let mut update_rows = vec![value_row(
        p,
        t,
        "about-version",
        I18nKey::ChangelogCurrent,
        String::new(),
        format!("{version} v{}", env!("CLIPPI_APP_VERSION")),
    )];
    update_rows.push(toggle_row(
        p,
        t,
        "set-auto-check-updates",
        I18nKey::SettingAutoCheckUpdate,
        I18nKey::DescChangelog.text().to_owned(),
        set.auto_check_updates,
        |s, v| {
            s.app.settings.auto_check_updates = v;
            s.save_settings();
        },
    ));
    update_rows.push(update_status_row(p, t, &phase, info.as_ref(), s));

    let mut changelog_rows: Vec<El> = Vec::new();
    for entry in changelog::versions().iter().take(8) {
        let ver = entry.version;
        let label = match entry.date {
            Some(date) => format!("v{ver} · {date}"),
            None => format!("v{ver}"),
        };
        changelog_rows.push(
            row()
                .key(format!("changelog-{ver}"))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .w_full()
                .px(8.0)
                .h(28.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.on_card(p.hover))
                .on_press(move |s: &mut State, _tx: &mut Tx| {
                    s.ui.changelog_detail = Some(ver.to_owned());
                })
                .child(text(label).font(t.body).color(p.ink)),
        );
    }

    col()
        .key("settings-about")
        .w_full()
        .gap(10.0)
        .child(section(p, t, I18nKey::GroupUpdate, update_rows))
        .child(section(p, t, I18nKey::Changelog, changelog_rows))
}

fn update_status_row(
    p: &Palette,
    t: &Typography,
    phase: &UpdatePhase,
    info: Option<&UpdateInfo>,
    s: &State,
) -> El {
    let (title, desc) = match phase {
        UpdatePhase::Idle | UpdatePhase::UpToDate => (
            I18nKey::VersionUpToDate.text().to_owned(),
            I18nKey::DescChangelog.text().to_owned(),
        ),
        UpdatePhase::Checking => (
            I18nKey::VersionChecking.text().to_owned(),
            I18nKey::SettingAutoCheckUpdate.text().to_owned(),
        ),
        UpdatePhase::UpdateAvailable => (
            I18nKey::VersionFound.text().to_owned(),
            info.map(|i| format!("v{} · {}", i.latest_version, i.asset_name))
                .unwrap_or_default(),
        ),
        UpdatePhase::Downloading { progress } => (
            I18nKey::VersionDownloading.fmt(&[&progress.to_string()]),
            String::new(),
        ),
        UpdatePhase::Verifying => (I18nKey::VersionVerifying.text().to_owned(), String::new()),
        UpdatePhase::Installing => (I18nKey::VersionInstalling.text().to_owned(), String::new()),
        UpdatePhase::ReadyToRestart => (I18nKey::VersionReady.text().to_owned(), String::new()),
        UpdatePhase::Error(message) => {
            (I18nKey::VersionUpToDate.text().to_owned(), message.clone())
        }
    };
    let mut controls = row().gap(4.0).center_y();
    controls = controls.child(action_button(
        p,
        t,
        "update-check",
        I18nKey::VersionCheckNow.text().to_owned(),
        false,
        |s, _| s.start_update_check(),
    ));
    match phase {
        UpdatePhase::UpdateAvailable => {
            controls = controls.child(action_button(
                p,
                t,
                "update-download",
                I18nKey::VersionDownload.text().to_owned(),
                false,
                |s, _| s.start_update_download(),
            ));
        }
        UpdatePhase::ReadyToRestart => {
            controls = controls.child(action_button(
                p,
                t,
                "update-restart",
                I18nKey::BtnRestartNow.text().to_owned(),
                false,
                |s, _| s.install_update(),
            ));
        }
        _ => {}
    }
    let _ = s;
    row()
        .key("update-status")
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .child(row_text(t, p, title, (!desc.is_empty()).then_some(desc)))
        .child(controls)
}

fn changelog_detail(version: &str, p: &Palette, t: &Typography) -> El {
    let Some(entry) = changelog::version(version) else {
        return col().key("changelog-detail");
    };
    let style = t.body;
    let mut card = col()
        .w_full()
        .padding(12.0)
        .gap(6.0)
        .radius(radius::CARD)
        .fill(p.card())
        .border(1.0, p.hairline)
        .child(
            text(match entry.date {
                Some(date) => format!("v{} · {date}", entry.version),
                None => format!("v{}", entry.version),
            })
            .font(t.title)
            .color(p.ink),
        );
    for line in entry.body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (content, is_heading) = if let Some(h) = line.strip_prefix("### ") {
            (h.to_owned(), true)
        } else if let Some(b) = line.strip_prefix("- ") {
            (format!("• {b}"), false)
        } else {
            (line.to_owned(), false)
        };
        card = card.child(
            text(content)
                .font(if is_heading { t.body_medium } else { style })
                .color(if is_heading { p.ink } else { p.titanium })
                .wrap(),
        );
    }
    col().key("changelog-detail").w_full().child(card)
}

/// 设置页的 Esc：先关更新日志详情，再返回剪贴板；由 `state::on_key` 调用。
pub fn handle_escape(s: &mut State) -> bool {
    if s.ui.changelog_detail.is_some() {
        s.ui.changelog_detail = None;
        return true;
    }
    false
}
