//! 筛选条：类型胶囊（顺序 / 可见性取自 `settings.type_filter_config`）+ 标签筛选按钮 + 来源应用行。

use clippi_core::core::filters::BUILTIN_TYPE_KEYS;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::AppSettings;
use rune::{El, Icon, Tx, row};

use crate::state::State;
use crate::theme::{Palette, Typography};
use crate::ui::{self, icons};

/// 内置类型筛选的展示表（键 / 图标 / 文案），顺序与 gpui 壳 `FILTER_TYPES` 一致。
pub fn type_table() -> [(&'static str, &'static Icon, I18nKey); 8] {
    [
        ("plain_text", &icons::TYPE, I18nKey::FilterTextLabel),
        ("rich_text", &icons::FILE_TEXT, I18nKey::FilterRtfLabel),
        ("image", &icons::IMAGE, I18nKey::FilterImageLabel),
        ("file", &icons::FILES, I18nKey::FilterFilesLabel),
        ("link", &icons::LINK, I18nKey::FilterLinksLabel),
        ("path", &icons::FOLDER, I18nKey::FilterPathLabel),
        ("color", &icons::PALETTE, I18nKey::FilterColorLabel),
        ("contact", &icons::CONTACT, I18nKey::FilterContactLabel),
    ]
}

/// 可见的类型筛选键（按配置的显示顺序；未出现在配置里的内置键视为可见并追加在后面）。
pub fn visible_type_keys(settings: &AppSettings) -> Vec<&'static str> {
    let table = type_table();
    let configured = &settings.type_filter_config;
    if configured.is_empty() {
        return BUILTIN_TYPE_KEYS.to_vec();
    }
    let mut keys: Vec<&'static str> = Vec::new();
    for entry in configured {
        if !entry.visible {
            continue;
        }
        if let Some((key, _, _)) = table.iter().find(|(key, _, _)| *key == entry.key) {
            keys.push(*key);
        }
    }
    for (key, _, _) in &table {
        if !configured.iter().any(|entry| entry.key == *key) {
            keys.push(*key);
        }
    }
    keys
}

/// 窄窗口（默认 324px 面板）下类型胶囊退化为纯图标 + 提示，名称仍由 tooltip 给出。
const COMPACT_BELOW: f32 = 420.0;

pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let compact = window_width < COMPACT_BELOW;
    let table = type_table();

    let mut type_row = row()
        .key("filter-types")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .center_y()
        .on_secondary_press(|s: &mut State, _press, _tx: &mut Tx| {
            s.ui.panel = Some(crate::state::Panel::TypeConfig);
        });
    for key in visible_type_keys(&s.app.settings) {
        let Some((_, icon, label)) = table.iter().find(|(k, _, _)| *k == key) else {
            continue;
        };
        let active = s.app.filters.is_type_active(key);
        let text = label.text();
        type_row = type_row.child(ui::filter_chip(
            p,
            t,
            format!("filter-type-{key}"),
            icon,
            (!compact).then_some(text),
            active,
            text,
            move |s: &mut State, _tx: &mut Tx| s.app.toggle_type_filter(key),
        ));
    }
    let tags_active = !s.app.filters.tag_ids.is_empty();
    type_row = type_row.child(ui::filter_chip(
        p,
        t,
        "filter-tags",
        &icons::TAG,
        None,
        tags_active,
        I18nKey::FilterTagsTooltip.text(),
        |s: &mut State, _tx: &mut Tx| {
            s.ui.panel = if matches!(s.ui.panel, Some(crate::state::Panel::TagPanel)) {
                None
            } else {
                Some(crate::state::Panel::TagPanel)
            };
        },
    ));

    let mut bar = row()
        .key("filter-bar")
        .w_full()
        .px(12.0)
        .pb(4.0)
        .gap(4.0)
        .center_y()
        .child(type_row);

    if s.app.settings.show_source_app_filter() {
        let all_active = !s.app.filters.has_source_app_filter();
        let all_label = I18nKey::SourceAppFilterAll.text();
        let mut source_row = row()
            .key("filter-sources")
            .w_full()
            .gap(4.0)
            .center_y()
            .child(ui::filter_chip(
                p,
                t,
                "filter-source-all",
                &icons::LAYOUT_GRID,
                (!compact).then_some(all_label),
                all_active,
                all_label,
                |s: &mut State, _tx: &mut Tx| s.app.set_source_app_filter(None),
            ));
        for (index, name) in s.app.source_app_names.iter().enumerate() {
            let active = s.app.filters.is_source_app_active(name);
            let selected_name = name.clone();
            source_row = source_row.child(ui::filter_chip(
                p,
                t,
                format!("filter-source-{index}"),
                &icons::CONTACT,
                (!compact).then_some(name.as_str()),
                active,
                name.as_str(),
                move |s: &mut State, _tx: &mut Tx| {
                    s.app.set_source_app_filter(Some(selected_name.as_str()));
                },
            ));
        }
        bar = bar.child(source_row);
    }
    bar
}
