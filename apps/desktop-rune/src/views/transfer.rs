//! 传输站视图：清单条目列表、状态胶囊（云端 / 本地 / 下载中）、固定、下载 / 打开位置 / 删除、
//! 悬停工具条、右键菜单、多选批量删除、刷新指示。
//!
//! 数据直接读 `app.transfer_entries`（`AppState::visible_items` 在传输模式下的同一份清单），
//! 搜索关键字按文件名过滤；清单刷新与命令执行由运行时（阶段 7）负责。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::search::text_matches_all_terms;
use clippi_core::core::transfer_types::{ResolvedEntry, effective_expiration};
use rune::{Color, El, Tx, col, el, row, text};

use crate::actions;
use crate::state::{Panel, State};
use crate::theme::{self, Palette, Typography, radius, space};
use crate::ui::{self, icons};

fn transfer_id(hash: &str) -> i64 {
    actions::transfer_id_for_hash(hash)
}

/// 可见条目（按搜索关键字过滤清单文件名）。
pub fn visible(s: &State) -> Vec<&ResolvedEntry> {
    let terms = s.app.filters.keyword_terms();
    s.app
        .transfer_entries
        .iter()
        .filter(|resolved| terms.is_empty() || text_matches_all_terms(&resolved.entry.name, &terms))
        .collect()
}

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    let entries = visible(s);
    let mut header = row()
        .key("transfer-header")
        .w_full()
        .px(4.0)
        .pb(4.0)
        .gap(6.0)
        .center_y()
        .child(
            text(I18nKey::TransferStation.text().to_owned())
                .font(t.body_medium)
                .color(p.ink),
        )
        .child(
            text(entries.len().to_string())
                .font(t.caption)
                .color(p.titanium_2),
        )
        .child(el().grow(1.0));
    if s.app.transfer_refreshing || s.app.transfer_busy {
        header = header.child(
            row()
                .key("transfer-busy")
                .role("status")
                .label(I18nKey::TransferBusy.text().to_owned())
                .gap(4.0)
                .center_y()
                .child(ui::glyph(&icons::CLOUD, 12.0, p.accent))
                .child(
                    text(I18nKey::TransferStation.text().to_owned())
                        .font(t.caption)
                        .color(p.accent),
                ),
        );
    }

    let body = if entries.is_empty() {
        col()
            .key("transfer-empty")
            .w_full()
            .grow(1.0)
            .center()
            .gap(space::SM)
            .child(ui::glyph(&icons::CLOUD, 22.0, p.titanium_2))
            .child(ui::label(I18nKey::ListNoItems.text(), t.base_medium, p.ink))
            .child(ui::label(I18nKey::ListEmptyHint.text(), t.body, p.titanium))
    } else {
        let mut list = col().key("transfer-list").w_full().gap(6.0).px(4.0).pb(8.0);
        for resolved in entries {
            list = list.child(entry_row(s, p, t, resolved));
        }
        col()
            .key("transfer-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec::default())
            .scroll_edge_fade(10.0)
            .child(list)
    };

    col()
        .key("transfer-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::LG)
        .pb(4.0)
        .gap(2.0)
        .child(header)
        .child(body)
}

fn status_pill(p: &Palette, t: &Typography, s: &State, resolved: &ResolvedEntry) -> El {
    let hash = &resolved.entry.hash;
    let downloading = s.app.pending_transfer_downloads.contains(hash);
    let (label, color) = if downloading {
        (I18nKey::TransferDownloading.text(), p.accent)
    } else if resolved.is_local {
        (I18nKey::TransferLocal.text(), p.jade)
    } else {
        (I18nKey::TransferCloud.text(), p.accent)
    };
    row()
        .key(format!("transfer-status-{hash}"))
        .h(18.0)
        .px(6.0)
        .center_y()
        .radius(radius::PILL)
        .fill(theme::over(p.card(), theme::rgba(0xFFFFFF, 0.06)))
        .border(1.0, p.hairline)
        .child(text(label.to_owned()).font(t.caption).color(color))
}

fn expiry_label(s: &State, p: &Palette, resolved: &ResolvedEntry) -> Option<(String, Color)> {
    if resolved.entry.pinned {
        return None;
    }
    let expires = effective_expiration(&resolved.entry, s.app.settings.transfer_retention_days)?;
    let now = chrono::Utc::now();
    if expires <= now {
        return Some((I18nKey::TransferPendingCleanup.text().to_owned(), p.ember));
    }
    let remaining = expires - now;
    if remaining <= chrono::Duration::hours(24) {
        return Some((I18nKey::TransferRemainingDays.fmt(&["1"]), p.ember));
    }
    let ms = remaining.num_milliseconds();
    let days = ((ms + 86_399_999) / 86_400_000) as u32;
    Some((
        I18nKey::TransferRemainingDays.fmt(&[&days.to_string()]),
        p.titanium_2,
    ))
}

/// 文件大小（B / KB / MB / GB）。
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

fn entry_row(s: &State, p: &Palette, t: &Typography, resolved: &ResolvedEntry) -> El {
    let entry = &resolved.entry;
    let hash = entry.hash.clone();
    let id = transfer_id(&hash);
    let selected = s.ui.transfer_selected.iter().any(|h| h == &hash);
    let downloading = s.app.pending_transfer_downloads.contains(&hash);
    let pinned = entry.pinned;
    let is_local = resolved.is_local;

    let title = text(entry.name.clone())
        .font(t.body_medium)
        .color(p.ink)
        .truncate();
    let mut meta = row().w_full().gap(6.0).center_y();
    meta = meta.child(status_pill(p, t, s, resolved));
    if pinned {
        meta = meta.child(ui::glyph(&icons::PIN, 11.0, p.pin)).child(
            text(I18nKey::TransferKeepForever.text().to_owned())
                .font(t.caption)
                .color(p.pin),
        );
    }
    meta = meta.child(
        text(format_size(entry.size))
            .font(t.caption)
            .color(p.titanium_2),
    );
    if let Some((label, color)) = expiry_label(s, p, resolved) {
        meta = meta.child(text(label).font(t.caption).color(color));
    }

    let hash_for_press = hash.clone();
    let info = row()
        .key(format!("transfer-open-{id}"))
        .role("button")
        .label(entry.name.clone())
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .on_press(move |s: &mut State, _tx: &mut Tx| {
            s.toggle_transfer_select(&hash_for_press, false);
        })
        .child(ui::glyph(
            if resolved.is_local {
                &icons::FILE_TEXT
            } else {
                &icons::CLOUD
            },
            16.0,
            if resolved.is_local {
                p.titanium
            } else {
                p.accent
            },
        ))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(meta));

    let mut actions_row = row()
        .key(format!("transfer-actions-{id}"))
        .gap(2.0)
        .center_y();
    for (index, (action, icon, tooltip, danger)) in
        actions::transfer_toolbar(resolved.is_local, downloading, pinned)
            .into_iter()
            .enumerate()
    {
        let color = if danger { p.ember } else { p.titanium };
        actions_row = actions_row.child(
            el().key(format!("transfer-action-{id}-{index}"))
                .role("button")
                .label(tooltip.clone())
                .help(tooltip)
                .focusable(true)
                .size(24.0, 24.0)
                .radius(radius::SM)
                .center()
                .hover_fill(p.on_card(p.press))
                .press_fill(p.press)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    actions::dispatch(s, action, Some(id), tx);
                })
                .child(ui::glyph(icon, 13.0, color)),
        );
    }

    let fill = if selected { p.highlight() } else { p.card() };
    let border = if selected {
        theme::mix(p.hairline, p.accent, 0.6)
    } else {
        p.hairline
    };
    let hash_for_menu = hash.clone();
    row()
        .key(format!("transfer-row-{id}"))
        .w_full()
        .px(8.0)
        .py(8.0)
        .gap(6.0)
        .center_y()
        .radius(radius::CARD)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(p.hover)
        .on_hover_change(move |s: &mut State, is_hovered: bool, _tx: &mut Tx| {
            if is_hovered {
                s.ui.hovered_id = Some(id);
            } else if s.ui.hovered_id == Some(id) {
                s.ui.hovered_id = None;
            }
        })
        .on_secondary_press(
            move |s: &mut State, press: rune::PointerPress, _tx: &mut Tx| {
                if !s.ui.transfer_selected.iter().any(|h| h == &hash_for_menu) {
                    s.ui.transfer_selected = vec![hash_for_menu.clone()];
                }
                let entries = actions::transfer_menu(s, id, is_local, downloading, pinned);
                s.ui.panel = Some(Panel::Menu {
                    items: entries,
                    x: press.x,
                    y: press.y,
                    target: Some(id),
                });
            },
        )
        .child(info)
        .child(actions_row)
}

/// 无头场景用的合成清单（不含任何真实剪贴板内容）。
pub fn demo_entries() -> Vec<ResolvedEntry> {
    use clippi_core::core::transfer_types::ManifestEntry;
    let now = chrono::Utc::now();
    let make =
        |name: &str, size: u64, local: bool, pinned: bool, days_ago: i64, expires_in: i64| {
            ResolvedEntry {
                entry: ManifestEntry {
                    hash: format!("{:064x}", name.len() as u64 * 7919 + size),
                    blob_id: String::new(),
                    name: name.to_owned(),
                    ext: name.rsplit('.').next().unwrap_or("").to_owned(),
                    size,
                    uploaded_at: (now - chrono::Duration::days(days_ago)).to_rfc3339(),
                    expires_at: (now + chrono::Duration::hours(expires_in)).to_rfc3339(),
                    uploaded_by: "Demo".to_owned(),
                    pinned,
                },
                is_local: local,
                local_path: local.then(|| format!("C:/demo/{name}")),
            }
        };
    vec![
        make("design-spec.pdf", 2_483_112, false, false, 0, 48),
        make("release-notes.md", 18_204, true, true, 1, 72),
        make("assets.zip", 48_220_160, false, false, 2, 20),
    ]
}
