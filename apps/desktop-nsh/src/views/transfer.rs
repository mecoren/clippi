//! 传输站视图：远端条目列表、下载、打开位置、固定、批量删除与忙碌状态。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::transfer_types::ResolvedEntry;
use nsh_core::prelude::*;
use std::collections::HashSet;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let entries = store::with_app(|app| app.transfer_entries.clone()).unwrap_or_default();
    let selected: HashSet<String> =
        store::read(|rt| rt.transfer_selected.clone().into_iter().collect());
    let selected_count = entries
        .iter()
        .filter(|entry| selected.contains(&entry.entry.hash))
        .count();
    let all_selected = !entries.is_empty() && selected_count == entries.len();
    let downloading =
        store::with_app(|app| app.pending_transfer_downloads.clone()).unwrap_or_default();
    let busy = store::with_app(|app| app.transfer_busy).unwrap_or(false);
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
                        .on_press(store::close_transfer),
                )
                .child(
                    text(I18nKey::TransferStation.text())
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .when(busy && !entries.is_empty(), |row| {
                    row.child(
                        text(I18nKey::TransferBusy.text())
                            .text_size(px(10.0 * s))
                            .text_color(p.ink_3)
                            .number_of_lines(1),
                    )
                })
                .when(!entries.is_empty(), |row| {
                    row.child(ui::chip_with_id(
                        p,
                        s,
                        "transfer-select-all",
                        if all_selected {
                            I18nKey::TransferSelectNone.text()
                        } else {
                            I18nKey::TransferSelectAll.text()
                        }
                        .to_owned(),
                        all_selected,
                        store::transfer_select_all,
                    ))
                    .when(selected_count > 0, |row| {
                        row.child(ui::chip_with_id(
                            p,
                            s,
                            "transfer-delete-selected",
                            format!("{} ({selected_count})", I18nKey::CtxBatchDelete.text()),
                            false,
                            store::transfer_request_delete_selected,
                        ))
                    })
                })
                .child(
                    text(format!("{}", entries.len()))
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_3),
                ),
        )
        .child(if entries.is_empty() {
            view()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    view()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(text("⇅").text_size(px(30.0 * s)).text_color(p.ink_3))
                        .child(
                            text(I18nKey::ListNoItems.text())
                                .text_size(px(12.5 * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink),
                        )
                        .child(
                            text(I18nKey::DescTransferStation.text())
                                .text_size(px(11.0 * s))
                                .text_color(p.ink_3),
                        ),
                )
                .into_element()
        } else {
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .child(
                    view()
                        .flex()
                        .flex_col()
                        .gap(px(space::SM * s))
                        .p(px(space::MD * s))
                        .children(entries.into_iter().enumerate().map(move |(index, entry)| {
                            transfer_row(p, s, index, entry, selected.clone(), downloading.clone())
                        })),
                )
                .into_element()
        })
}

fn transfer_row(
    p: Palette,
    s: f32,
    index: usize,
    entry: ResolvedEntry,
    selected: HashSet<String>,
    downloading: HashSet<String>,
) -> impl IntoElement {
    let manifest = entry.entry;
    let hash = manifest.hash.clone();
    let hash_pin = hash.clone();
    let hash_select = hash.clone();
    let is_selected = selected.contains(&hash);
    let is_downloading = downloading.contains(&hash);
    let pinned = manifest.pinned;
    let local_path = entry.local_path.clone();
    let size = format_size(manifest.size);
    let meta = if manifest.uploaded_by.is_empty() {
        format!("{} · {}", manifest.ext.to_uppercase(), size)
    } else {
        format!(
            "{} · {} · {}",
            manifest.ext.to_uppercase(),
            size,
            manifest.uploaded_by
        )
    };
    view()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0 * s))
        .p(px(space::MD * s))
        .rounded(px(radius::LG * s))
        .bg(if is_selected { p.selected } else { p.layer })
        .border_1()
        .border_color(if is_selected { p.accent } else { p.stroke })
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .child(ui::chip_with_id(
                    p,
                    s,
                    &format!("transfer-select-{index}"),
                    if is_selected { "✓" } else { "○" }.to_owned(),
                    is_selected,
                    move || store::transfer_toggle_selected(&hash_select),
                ))
                .child(
                    text(manifest.name.clone())
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .number_of_lines(1),
                )
                .when(pinned, |row| {
                    row.child(text("⚲").text_size(px(11.0 * s)).text_color(p.pin))
                })
                .child(
                    text(if entry.is_local {
                        I18nKey::TransferLocal.text()
                    } else {
                        I18nKey::TransferCloud.text()
                    })
                    .text_size(px(10.0 * s))
                    .text_color(if entry.is_local { p.ok } else { p.accent })
                    .px(px(6.0 * s))
                    .py(px(2.0 * s))
                    .rounded(px(radius::SM * s))
                    .bg(p.hover),
                ),
        )
        .child(
            text(meta)
                .text_size(px(10.5 * s))
                .text_color(p.ink_3)
                .number_of_lines(1),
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
                    &format!("transfer-download-{index}"),
                    if is_downloading {
                        I18nKey::TransferDownloading.text()
                    } else {
                        I18nKey::DownloadTransfer.text()
                    }
                    .to_owned(),
                    is_downloading,
                    move || store::transfer_download(&hash),
                ))
                .when_some(local_path, |row, path| {
                    row.child(ui::chip(
                        p,
                        s,
                        I18nKey::CtxOpenFolder.text().to_owned(),
                        false,
                        move || store::transfer_open_location(&path),
                    ))
                })
                .child(ui::chip(
                    p,
                    s,
                    if pinned {
                        I18nKey::CtxUnpin.text().to_owned()
                    } else {
                        I18nKey::CtxPin.text().to_owned()
                    },
                    pinned,
                    move || store::transfer_set_pinned(&hash_pin, !pinned),
                ))
                .child(ui::chip(
                    p,
                    s,
                    I18nKey::CtxDelete.text().to_owned(),
                    false,
                    move || store::transfer_request_delete(index as u64),
                )),
        )
}
