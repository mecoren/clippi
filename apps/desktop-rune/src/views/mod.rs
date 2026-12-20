//! 视图层。
//!
//! 阶段 1 只有一张设计令牌预览页（`--scene dark` / `light` 出图），用来在无头快照里校准
//! 调色板、字阶与圆角；阶段 2 起由主界面壳（标题栏 / 搜索框 / 筛选条 / 列表 / 底栏）替换，
//! 预览页保留为 `gallery` 场景供设计回归使用。

use clippi_core::core::channel;
use clippi_core::core::i18n_keys::I18nKey;
use rune::{Cx, El, ScrollSpec, col, el, row, text};

use crate::state::State;
use crate::theme::{self, Palette, radius, space};

/// 一个无头场景：名字 + 把状态改到该场景形态。
pub type Scene = (&'static str, fn(&mut State));

/// 无头场景：默认跟随系统；`dark` / `light` 强制外观，`large` 放大字号。
pub const SCENES: &[Scene] = &[
    ("dark", |s| {
        s.app.settings.theme = "dark".to_owned();
        s.refresh_theme();
    }),
    ("light", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
    }),
    ("large", |s| {
        s.app.settings.theme = "light".to_owned();
        s.app.settings.font_size_scale = Some(1.30);
        s.refresh_theme();
    }),
];

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let p = &s.theme.palette;
    let t = &s.theme.typography;
    let body = col()
        .key("theme-gallery")
        .w_full()
        .gap(space::XL)
        .px(space::XL)
        .pb(space::XXL)
        .child(section_title(p, t, "Palette"))
        .child(palette_grid(p, t))
        .child(section_title(p, t, "Typography"))
        .child(typography_samples(p, t))
        .child(section_title(p, t, "Controls"))
        .child(control_samples(p, t));

    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.air)
        .child(titlebar(p, t))
        .child(
            body.scroll(ScrollSpec::default())
                .grow(1.0)
                .min_h(0.0)
                .scroll_edge_fade(14.0),
        )
}

fn titlebar(p: &Palette, t: &theme::Typography) -> El {
    row()
        .key("titlebar")
        .w_full()
        .h(crate::TITLEBAR_HEIGHT)
        .px(space::LG)
        .gap(space::MD)
        .center_y()
        .window_drag()
        .child(
            text(channel::display_name())
                .font(t.body_medium)
                .color(p.titanium),
        )
        .child(
            text(I18nKey::PreviewTitle.text())
                .font(t.caption)
                .color(p.titanium_2),
        )
        .child(el().grow(1.0))
        .child(
            el().size(28.0, 28.0)
                .radius(radius::CARD)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .center()
                .child(text("+").font(t.title).color(p.ink)),
        )
}

fn section_title(p: &Palette, t: &theme::Typography, title: &str) -> El {
    text(title).font(t.title).color(p.ink)
}

fn palette_grid(p: &Palette, t: &theme::Typography) -> El {
    let swatches: [(&str, rune::Color); 14] = [
        ("air", p.air),
        ("surface", p.surface),
        ("tile", p.tile),
        ("ink", p.ink),
        ("titanium", p.titanium),
        ("titanium2", p.titanium_2),
        ("accent", p.accent),
        ("jade", p.jade),
        ("ember", p.ember),
        ("fav", p.fav),
        ("pin", p.pin),
        ("glass", p.glass),
        ("flyout", p.flyout),
        ("scrim", p.scrim),
    ];
    let mut grid = col().key("palette-grid").gap(space::MD);
    for chunk in swatches.chunks(2) {
        let mut line = row().gap(space::MD);
        for (name, color) in chunk {
            line = line.child(
                row()
                    .grow(1.0)
                    .h(44.0)
                    .gap(space::MD)
                    .center_y()
                    .px(space::MD)
                    .radius(radius::CARD)
                    .fill(p.card())
                    .border(1.0, p.hairline)
                    .child(
                        el().size(24.0, 24.0)
                            .radius(radius::SM)
                            .fill(*color)
                            .border(1.0, p.hairline),
                    )
                    .child(text(*name).font(t.body).color(p.titanium)),
            );
        }
        grid = grid.child(line);
    }
    grid
}

fn typography_samples(p: &Palette, t: &theme::Typography) -> El {
    col()
        .key("typography-card")
        .w_full()
        .gap(space::SM)
        .padding(space::LG)
        .radius(radius::CARD)
        .fill(p.card())
        .border(1.0, p.hairline)
        .child(text("Display 22 — 剪贴板历史").font(t.display).color(p.ink))
        .child(
            text("Title 17 — 设置与对话框标题")
                .font(t.title)
                .color(p.ink),
        )
        .child(
            text("Base 14 — 设置行标题 Setting row")
                .font(t.base)
                .color(p.ink),
        )
        .child(
            text("Body 13 — 卡片正文与说明文字")
                .font(t.body)
                .color(p.titanium),
        )
        .child(
            text("Caption 12 — 说明、时间与徽标")
                .font(t.caption)
                .color(p.titanium_2),
        )
}

fn control_samples(p: &Palette, t: &theme::Typography) -> El {
    row()
        .key("control-samples")
        .w_full()
        .gap(space::MD)
        .center_y()
        .child(
            el().h(32.0)
                .px(space::XL)
                .radius(radius::PILL)
                .fill(p.primary_glass())
                .center()
                .child(
                    text("Primary")
                        .font(t.body_medium)
                        .color(p.on_primary_glass()),
                ),
        )
        .child(
            el().h(32.0)
                .px(space::XL)
                .radius(radius::PILL)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .center()
                .child(text("Glass").font(t.body_medium).color(p.ink)),
        )
        .child(
            el().h(24.0)
                .px(space::MD)
                .radius(radius::PILL)
                .fill(p.accent_soft())
                .center()
                .child(text("Active").font(t.caption).color(p.accent)),
        )
        .child(
            el().w(40.0)
                .h(24.0)
                .radius(radius::PILL)
                .fill(p.accent)
                .child(
                    el().absolute(18.0, 3.0)
                        .size(18.0, 18.0)
                        .radius(radius::PILL)
                        .fill(p.on_accent),
                ),
        )
}
