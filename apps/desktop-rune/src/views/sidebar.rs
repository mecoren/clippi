//! 内嵌标签条：显示「已固定 + 当前筛选」的标签（共用 `app.tags` 的显示顺序），
//! 点击切换标签筛选、右键切换固定、悬停给出名称、超出容量时折叠为 `+N`。

use rune::{El, Tx, el, row, text};

use crate::state::State;
use crate::theme::{self, Palette, Typography, radius};

/// 可见标签条最多直接展示的标签数（其余折叠为 `+N`）。
pub const MAX_VISIBLE: usize = 6;

/// 当前应在侧栏出现的标签（已固定或正在筛选），按 `app.tags` 的顺序。
pub fn visible_tags(s: &State) -> Vec<&clippi_core::core::types::TagInfo> {
    let active = &s.app.filters.tag_ids;
    let pinned = &s.app.settings.pinned_tag_ids;
    s.app
        .tags
        .iter()
        .filter(|tag| pinned.contains(&tag.id) || active.contains(&tag.id))
        .collect()
}

/// 无固定且无筛选标签时返回 `None`（不占版面）。
pub fn view(s: &State, p: &Palette, t: &Typography) -> Option<El> {
    let tags = visible_tags(s);
    if tags.is_empty() {
        return None;
    }
    let shown = tags.len().min(MAX_VISIBLE);
    let mut strip = row()
        .key("tag-sidebar")
        .w_full()
        .px(12.0)
        .pb(4.0)
        .gap(4.0)
        .center_y();
    for tag in tags.iter().take(shown) {
        let tag_id = tag.id;
        let active = s.app.filters.tag_ids.contains(&tag_id);
        let pinned = s.app.settings.pinned_tag_ids.contains(&tag_id);
        let name = tag.name.clone();
        let dot = el()
            .size(7.0, 7.0)
            .radius(radius::PILL)
            .fill(theme::parse_hex(&tag.color, p.titanium));
        strip = strip.child(
            row()
                .key(format!("sidebar-tag-{tag_id}"))
                .role("button")
                .label(name.clone())
                .help(name.clone())
                .checked(active)
                .focusable(true)
                .h(22.0)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(radius::PILL)
                .fill(if active { p.accent_soft() } else { p.glass })
                .border(
                    1.0,
                    if active {
                        theme::mix(p.glass_rim, p.accent, 0.3)
                    } else if pinned {
                        theme::mix(p.glass_rim, p.pin, 0.35)
                    } else {
                        p.glass_rim
                    },
                )
                .hover_fill(if active {
                    p.accent_soft()
                } else {
                    p.glass_hover
                })
                .on_press(move |s: &mut State, _tx: &mut Tx| {
                    s.app.toggle_tag_filter(tag_id);
                })
                .on_secondary_press(
                    move |s: &mut State, _press: rune::PointerPress, _tx: &mut Tx| {
                        s.app.toggle_pinned_tag(tag_id);
                    },
                )
                .child(dot)
                .child(
                    text(name)
                        .font(t.caption)
                        .color(if active { p.accent } else { p.titanium })
                        .max_w(72.0)
                        .truncate(),
                ),
        );
    }
    if tags.len() > shown {
        let hidden = tags.len() - shown;
        let names = tags[shown..]
            .iter()
            .map(|tag| tag.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        strip = strip.child(
            row()
                .key("sidebar-tag-more")
                .role("button")
                .label(format!("+{hidden}"))
                .help(names)
                .h(22.0)
                .px(6.0)
                .center_y()
                .radius(radius::PILL)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .child(
                    text(format!("+{hidden}"))
                        .font(t.caption)
                        .color(p.titanium_2),
                ),
        );
    }
    Some(strip)
}
