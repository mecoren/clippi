//! 设计令牌与主题：Apple DESIGN.md（iOS 26 Liquid Glass）的色彩 / 字体 / 圆角 / 排版角色，
//! 按 Clippi 紧凑面板的密度校准（见 `docs/rune-ui/implementation-plan.md` §4）。
//!
//! 分层纪律（与 gpui 壳的 `ui/design` 同口径，`theme` 自己的单测会扫描 `src/views` 与 `src/ui`）：
//! - 页面层不写颜色字面量：颜色一律从 [`Palette`] 取；确需新颜色先落到本模块的调色板；
//! - 圆角只取 [`radius`] 的刻度；动效时长与曲线只在本模块的 [`motion`] 里定义；
//! - 混色只在 sRGB 空间做（与 Rune 渲染器的直接 alpha 合成同口径）。
//!
//! Rune 的 `Color` 是**线性 sRGB + 直通 alpha**，而令牌按 sRGB 8-bit 书写；入口 [`rgb`] /
//! [`rgba`] 做一次 sRGB→linear 解码，动画 / 混合在 Rune 侧保持线性，[`mix`] / [`over`] 在
//! sRGB 空间插值。

use clippi_core::core::settings::AppSettings;
use rune::{Color, TextStyle};

/// 系统 UI 字体栈（CSS 列表语义，Rune 按序解析；缺失时回落 `Family::Sans`）。
pub const FAMILY_UI: &str = "Segoe UI Variable Text, Microsoft YaHei UI, Segoe UI";
/// 等宽字体族（代码、热键、时间等）。
pub const FAMILY_MONO: &str = "Cascadia Mono, Consolas, Microsoft YaHei UI";

// ── 颜色工具 ────────────────────────────────────────────────────────────────

/// sRGB 8-bit 通道 → 线性 sRGB（IEC 61966-2-1）。
pub fn srgb_decode(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 线性 sRGB → sRGB 8-bit 通道（IEC 61966-2-1 逆变换）。
fn srgb_encode(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn channel(hex: u32, shift: u32) -> f32 {
    ((hex >> shift) & 0xff) as f32 / 255.0
}

/// `0xRRGGBB` → 不透明线性色。
pub fn rgb(hex: u32) -> Color {
    Color {
        r: srgb_decode(channel(hex, 16)),
        g: srgb_decode(channel(hex, 8)),
        b: srgb_decode(channel(hex, 0)),
        a: 1.0,
    }
}

/// `0xRRGGBB` + 直通 alpha（0..1）。
pub fn rgba(hex: u32, a: f32) -> Color {
    Color { a, ..rgb(hex) }
}

/// 两色按 `t` 插值（`t = 0` 取 `a`，`t = 1` 取 `b`），在 sRGB 空间逐通道插值。
///
/// 线性空间插值会把暗色底上的低比例白色叠成灰块，也会把强调色洗成灰蓝；sRGB 空间插值
/// 与 CSS / Rune 渲染器的 alpha 合成同口径。
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: f32, y: f32| {
        let xs = srgb_encode(x);
        let ys = srgb_encode(y);
        srgb_decode(xs + (ys - xs) * t)
    };
    Color {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: a.a + (b.a - a.a) * t,
    }
}

/// 把半透明 `top` 叠到不透明 `base` 上，返回不透明等效色（与 CSS `over` 同义，sRGB 空间合成）。
pub fn over(base: Color, top: Color) -> Color {
    let a = top.a.clamp(0.0, 1.0);
    let channel = |b: f32, t: f32| {
        let bs = srgb_encode(b);
        let ts = srgb_encode(t);
        srgb_decode(bs + (ts - bs) * a)
    };
    Color {
        r: channel(base.r, top.r),
        g: channel(base.g, top.g),
        b: channel(base.b, top.b),
        a: 1.0,
    }
}

/// 解析 `#RRGGBB`（或 `RRGGBB`）；无效时回退 `fallback`。
pub fn parse_hex(text: &str, fallback: Color) -> Color {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return fallback;
    }
    u32::from_str_radix(hex, 16).map(rgb).unwrap_or(fallback)
}

/// sRGB 通道（0..=255）→ 线性色；给运行时得到的系统强调色用。
pub fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: srgb_decode(r as f32 / 255.0),
        g: srgb_decode(g as f32 / 255.0),
        b: srgb_decode(b as f32 / 255.0),
        a: 1.0,
    }
}

// ── 刻度 ────────────────────────────────────────────────────────────────────

/// 同心圆角刻度：内嵌 = 外圆角 − 内边距；胶囊取 [`PILL`]。
///
/// 规范的手机基准是卡片 26pt；Clippi 的主面板默认只有 324px 宽，按宽度比例折算到 14。
pub mod radius {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 10.0;
    /// 列表卡片 / 内容卡。
    pub const CARD: f32 = 14.0;
    /// 设置分组、大块表面。
    pub const GROUP: f32 = 20.0;
    /// 胶囊（胶囊形状由高度决定，取足够大的值）。
    pub const PILL: f32 = 999.0;
}

/// 间距刻度（4pt 网格，沿用 gpui 壳的 `design::size::Space`）。
pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 24.0;
}

/// 动效：只有两档时长（毫秒级 167 / 250），所有控件过渡共用；系统「减少动态效果」由
/// Rune 的减少动效门控（`Tx::instant` / `REDUCED_FADE`）和本模块的常量共同约束。
pub mod motion {
    /// 悬停着色、菜单淡入、卡片工具条、Toast、视图切换。
    pub const T_FAST: f32 = 0.167;
    /// 分段滑块、页面与标签切换、弹窗入场。
    pub const T_SLOW: f32 = 0.25;
}

// ── 字体与字号 ──────────────────────────────────────────────────────────────

pub const WEIGHT_NORMAL: f32 = 400.0;
pub const WEIGHT_MEDIUM: f32 = 500.0;
pub const WEIGHT_SEMIBOLD: f32 = 600.0;
pub const WEIGHT_BOLD: f32 = 700.0;

/// 行高相对字号的比例（与 gpui 壳 `assets/theme.json` 的 `lineHeight: 1.4` 一致）。
pub const LINE_HEIGHT_RATIO: f32 = 1.4;

/// 字号档：CAPTION 12 / BODY 13 / BASE 14 / TITLE 17 / DISPLAY 22，再乘字号缩放。
///
/// 规范要求中文不低于 12pt，因此最小档是 12（gpui 壳的 CAPTION 10 在这里上调）。
pub const SIZE_CAPTION: f32 = 12.0;
pub const SIZE_BODY: f32 = 13.0;
pub const SIZE_BASE: f32 = 14.0;
pub const SIZE_TITLE: f32 = 17.0;
pub const SIZE_DISPLAY: f32 = 22.0;

/// Slider 档位（与 gpui 壳 `ui::font::FONT_SIZE_DETENTS` 同口径）。
pub const FONT_SIZE_DETENTS: &[f32] = &[0.92, 0.96, 1.00, 1.075, 1.15, 1.225, 1.30];

/// 旧版 `font_size_level` 名称 → 缩放。
pub fn level_scale(level: &str) -> f32 {
    match level {
        "compact" => 0.92,
        "large" => 1.15,
        "xlarge" => 1.30,
        _ => 1.0,
    }
}

/// 设置里的字号缩放：显式 `font_size_scale` 优先，否则取旧版 `font_size_level`；
/// 非有限值回落 1.0，并夹到 0.8–1.6（与 gpui 壳 `font::apply_scale` 一致）。
pub fn font_scale(settings: &AppSettings) -> f32 {
    let scale = settings
        .font_size_scale
        .unwrap_or_else(|| level_scale(&settings.font_size_level));
    if scale.is_finite() {
        scale.clamp(0.8, 1.6)
    } else {
        1.0
    }
}

/// 一套按字号缩放过的排版角色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typography {
    /// 说明、时间、徽标（12 / medium）。
    pub caption: TextStyle,
    /// 正文、卡片内容、输入（13 / normal）。
    pub body: TextStyle,
    /// 正文强调（13 / medium）。
    pub body_medium: TextStyle,
    /// 设置行标题（14 / normal）。
    pub base: TextStyle,
    /// 设置行标题强调（14 / medium）。
    pub base_medium: TextStyle,
    /// 页面 / 对话框标题（17 / semibold）。
    pub title: TextStyle,
    /// 展示型标题（22 / bold）。
    pub display: TextStyle,
}

impl Typography {
    pub fn for_scale(scale: f32) -> Self {
        let style = |size: f32, weight: f32| {
            TextStyle::new(size * scale, weight).lh(size * scale * LINE_HEIGHT_RATIO)
        };
        Typography {
            caption: style(SIZE_CAPTION, WEIGHT_MEDIUM),
            body: style(SIZE_BODY, WEIGHT_NORMAL),
            body_medium: style(SIZE_BODY, WEIGHT_MEDIUM),
            base: style(SIZE_BASE, WEIGHT_NORMAL),
            base_medium: style(SIZE_BASE, WEIGHT_MEDIUM),
            title: style(SIZE_TITLE, WEIGHT_SEMIBOLD),
            display: style(SIZE_DISPLAY, WEIGHT_BOLD),
        }
    }
}

// ── 调色板 ──────────────────────────────────────────────────────────────────

/// 当前主题的全部颜色角色（亮 / 暗两套取值，见 `light()` 与 `dark()`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    // 层 0 · air（背景网格的四个控制点；ΔL 很小，只给一点空气感）
    pub air: Color,
    pub air_ice: Color,
    pub air_silver: Color,
    pub air_mint: Color,
    // 层 1 · 内容面
    pub surface: Color,
    pub tile: Color,
    pub rim_top: Color,
    pub rim_bottom: Color,
    pub hairline: Color,
    // 文字：ink / titanium / titanium-2
    pub ink: Color,
    pub titanium: Color,
    pub titanium_2: Color,
    // 语义色：强调 / 成功 / 警示 / 危险 / 收藏 / 传输固定 / 警告
    pub accent: Color,
    pub on_accent: Color,
    pub jade: Color,
    pub ember: Color,
    pub warn: Color,
    pub fav: Color,
    pub pin: Color,
    // 悬浮玻璃控件层
    pub glass: Color,
    pub glass_hover: Color,
    pub glass_press: Color,
    pub glass_rim: Color,
    // 普通控件与状态叠层
    pub control: Color,
    pub control_hover: Color,
    pub hover: Color,
    pub press: Color,
    pub switch_off: Color,
    // 浮层
    pub flyout: Color,
    pub tip: Color,
    pub scrim: Color,
    // 杂项
    pub tag_bg: Color,
    pub media_scrim: Color,
    pub scroll_thumb: Color,
    pub scroll_thumb_hover: Color,
}

impl Palette {
    pub fn light() -> Self {
        Palette {
            dark: false,
            air: rgb(0xF3F4F6),
            air_ice: rgb(0xE4ECF4),
            air_silver: rgb(0xF1EEEA),
            air_mint: rgb(0xE3F0EA),
            surface: rgba(0xFFFFFF, 0.92),
            tile: rgb(0xF4F4F6),
            rim_top: rgba(0xFFFFFF, 0.90),
            rim_bottom: rgba(0xFFFFFF, 0.20),
            hairline: rgba(0x111114, 0.07),
            ink: rgb(0x111114),
            titanium: rgb(0x63636A),
            // 规范的 titanium-2 是 #9C9CA3（对 air 2.50:1），略低于辅助文字 2.78:1 的门槛；
            // 用同族的 #8E92A0（2.84:1）保住可读性。
            titanium_2: rgb(0x8E92A0),
            accent: rgb(0x207FFF),
            on_accent: rgb(0xFFFFFF),
            jade: rgb(0x1A9E6F),
            ember: rgb(0xC42B1C),
            warn: rgb(0x9A6700),
            fav: rgb(0xB07A2E),
            pin: rgb(0x8764B8),
            glass: rgba(0xFFFFFF, 0.55),
            glass_hover: rgba(0xFFFFFF, 0.72),
            glass_press: rgba(0xFFFFFF, 0.40),
            glass_rim: rgba(0xFFFFFF, 0.85),
            control: rgba(0xFFFFFF, 0.72),
            control_hover: rgba(0xFFFFFF, 0.85),
            hover: rgba(0x111114, 0.045),
            press: rgba(0x111114, 0.08),
            switch_off: rgba(0x111114, 0.14),
            flyout: rgba(0xFAFAFC, 0.96),
            tip: rgba(0xFCFCFD, 0.96),
            scrim: rgba(0x000000, 0.28),
            tag_bg: rgba(0x111114, 0.05),
            media_scrim: rgba(0x000000, 0.40),
            scroll_thumb: rgba(0x111114, 0.22),
            scroll_thumb_hover: rgba(0x111114, 0.38),
        }
    }

    pub fn dark() -> Self {
        Palette {
            dark: true,
            air: rgb(0x191A1E),
            air_ice: rgb(0x1D222B),
            air_silver: rgb(0x211F1C),
            air_mint: rgb(0x1A2420),
            surface: rgba(0xFFFFFF, 0.055),
            tile: rgba(0xFFFFFF, 0.08),
            rim_top: rgba(0xFFFFFF, 0.10),
            rim_bottom: rgba(0xFFFFFF, 0.02),
            hairline: rgba(0xFFFFFF, 0.07),
            ink: rgb(0xF1F2F6),
            titanium: rgb(0xA9ADBB),
            titanium_2: rgb(0x6F7384),
            accent: rgb(0x207FFF),
            on_accent: rgb(0xFFFFFF),
            jade: rgb(0x34C08E),
            ember: rgb(0xFF6A5C),
            warn: rgb(0xE3B341),
            fav: rgb(0xD9A55D),
            pin: rgb(0xC3A6F0),
            glass: rgba(0xFFFFFF, 0.08),
            glass_hover: rgba(0xFFFFFF, 0.12),
            glass_press: rgba(0xFFFFFF, 0.05),
            glass_rim: rgba(0xFFFFFF, 0.14),
            control: rgba(0xFFFFFF, 0.06),
            control_hover: rgba(0xFFFFFF, 0.085),
            hover: rgba(0xFFFFFF, 0.06),
            press: rgba(0xFFFFFF, 0.10),
            switch_off: rgba(0xFFFFFF, 0.18),
            flyout: rgba(0x282930, 0.96),
            tip: rgba(0x2C2D34, 0.96),
            scrim: rgba(0x000000, 0.45),
            tag_bg: rgba(0xFFFFFF, 0.07),
            media_scrim: rgba(0x000000, 0.40),
            scroll_thumb: rgba(0xFFFFFF, 0.20),
            scroll_thumb_hover: rgba(0xFFFFFF, 0.34),
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    /// 用系统强调色替换 `accent`（设置 `theme_color = system` 时）；`None` 保持默认强调色。
    pub fn with_system_accent(mut self, accent: Option<(u8, u8, u8)>) -> Self {
        if let Some((r, g, b)) = accent {
            self.accent = rgb8(r, g, b);
        }
        self
    }

    /// 卡面：air 上叠一层 `surface` 的等效不透明色（卡片内部再用 `on_card` 叠状态层）。
    pub fn card(&self) -> Color {
        over(self.air, self.surface)
    }

    /// 把半透明层 `layer` 叠在卡片 / 面板上，得到不透明等效色。
    pub fn on_card(&self, layer: Color) -> Color {
        over(self.card(), layer)
    }

    /// 选中 / 激活态的淡强调底：`mix(surface, accent, 0.15)`（规范：强调色只做 ≤35% 淡底）。
    pub fn accent_soft(&self) -> Color {
        mix(self.surface, self.accent, 0.15)
    }

    /// 搜索命中高亮底：强调色在亮色 30% / 暗色 40% 透明度。
    pub fn highlight(&self) -> Color {
        let alpha = if self.dark { 0.40 } else { 0.302 };
        Color {
            a: alpha,
            ..self.accent
        }
    }

    /// 高亮上的文字色（暗色白、亮色黑）。
    pub fn on_highlight(&self) -> Color {
        if self.dark {
            rgb(0xFFFFFF)
        } else {
            rgb(0x000000)
        }
    }

    /// 主操作的墨色玻璃胶囊（规范：dark ink glass capsule + 白字；暗色反相为浅墨）。
    pub fn primary_glass(&self) -> Color {
        if self.dark {
            rgba(0xF1F2F6, 0.90)
        } else {
            rgba(0x111114, 0.86)
        }
    }

    /// 主操作墨色玻璃上的文字色。
    pub fn on_primary_glass(&self) -> Color {
        if self.dark {
            rgb(0x111114)
        } else {
            rgb(0xFFFFFF)
        }
    }
}

// ── 主题解析 ────────────────────────────────────────────────────────────────

/// 设置里的主题模式（`light` / `dark` / 其它一律跟随系统）。
pub fn is_dark_for(theme_setting: &str, system_dark: bool) -> bool {
    match theme_setting {
        "dark" => true,
        "light" => false,
        _ => system_dark,
    }
}

/// 按设置解析出当前调色板；`system_dark` / `system_accent` 由壳在运行期读取后传入
/// （纯函数便于测试，也避免在本模块里直接摸系统 API）。
pub fn resolve_palette(
    settings: &AppSettings,
    system_dark: bool,
    system_accent: Option<(u8, u8, u8)>,
) -> Palette {
    let dark = is_dark_for(&settings.theme, system_dark);
    let accent = if settings.theme_color == "system" {
        system_accent
    } else {
        None
    };
    Palette::for_mode(dark).with_system_accent(accent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clippi_core::core::i18n_keys::I18nKey;

    fn luminance(color: Color) -> f32 {
        // Rune 的 Color 字段已是线性 sRGB（入口的 `rgb`/`rgba` 做过解码），
        // 所以相对亮度就是三通道的加权和，不能再解码一次。
        0.2126 * color.r.max(0.0) + 0.7152 * color.g.max(0.0) + 0.0722 * color.b.max(0.0)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let la = luminance(a);
        let lb = luminance(b);
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn every_palette_role_round_trips_light_and_dark() {
        // 两套调色板的每个角色都必须可区分（非全零）且 dark 标志正确。
        let light = Palette::light();
        let dark = Palette::dark();
        assert!(!light.dark && dark.dark);
        assert_ne!(light.ink, dark.ink);
        assert_ne!(light.air, dark.air);
        assert!(light.ink.a > 0.99 && dark.ink.a > 0.99);
        // 主操作胶囊在亮色是深墨、暗色是浅墨。
        assert!(luminance(light.primary_glass()) < 0.1);
        assert!(luminance(dark.primary_glass()) > 0.7);
    }

    #[test]
    fn contrast_gates_hold_for_both_modes() {
        for p in [Palette::light(), Palette::dark()] {
            let card = p.card();
            assert!(contrast(p.ink, p.air) >= 4.5, "ink on air ({})", p.dark);
            assert!(contrast(p.ink, card) >= 4.5, "ink on card ({})", p.dark);
            assert!(
                contrast(p.titanium, p.air) >= 4.5,
                "titanium on air ({})",
                p.dark
            );
            assert!(
                contrast(p.titanium, card) >= 4.5,
                "titanium on card ({})",
                p.dark
            );
            assert!(
                contrast(p.titanium_2, p.air) >= 2.78,
                "titanium-2 on air ({})",
                p.dark
            );
            assert!(
                contrast(p.accent, p.air) >= 3.0,
                "accent on air ({})",
                p.dark
            );
            assert!(
                contrast(p.on_accent, p.accent) >= 3.0,
                "on-accent on accent ({})",
                p.dark
            );
            assert!(contrast(p.ember, p.air) >= 4.5, "ember on air ({})", p.dark);
            assert!(contrast(p.jade, p.air) >= 3.0, "jade on air ({})", p.dark);
            assert!(contrast(p.fav, p.air) >= 3.0, "fav on air ({})", p.dark);
            // 高亮底是半透明的：按叠在卡片上的等效色算对比度。
            let highlight_on_card = over(card, p.highlight());
            assert!(
                contrast(p.on_highlight(), highlight_on_card) >= 3.0,
                "highlight ({})",
                p.dark
            );
        }
    }

    #[test]
    fn mix_and_over_match_srgb_blending() {
        let black = rgb(0x000000);
        let white = rgb(0xFFFFFF);
        // sRGB 空间的对半混色是 sRGB 中点（线性空间会得到 ~0.73 的亮灰）。
        let half = mix(black, white, 0.5);
        let gray = srgb_encode(half.r);
        assert!((gray - 0.5).abs() < 0.002, "sRGB midpoint, got {gray}");
        // 半透明白叠在纯黑上 = sRGB 0.5。
        let over_half = over(black, rgba(0xFFFFFF, 0.5));
        assert!((srgb_encode(over_half.r) - 0.5).abs() < 0.002);
        assert_eq!(over(white, rgba(0x000000, 0.0)).r, white.r);
    }

    #[test]
    fn system_accent_overrides_default_accent_only_when_asked() {
        let settings = AppSettings::default();
        let default_palette = resolve_palette(&settings, false, Some((200, 30, 60)));
        assert_eq!(default_palette.accent, Palette::light().accent);
        let system = AppSettings {
            theme_color: "system".to_owned(),
            ..AppSettings::default()
        };
        let picked = resolve_palette(&system, true, Some((200, 30, 60)));
        assert_eq!(picked.accent, rgb8(200, 30, 60));
        assert!(picked.dark);
    }

    #[test]
    fn typography_scales_every_role_and_keeps_ratios() {
        let base = Typography::for_scale(1.0);
        let big = Typography::for_scale(1.25);
        assert_eq!(base.caption.size, SIZE_CAPTION);
        assert_eq!(base.body.size, SIZE_BODY);
        assert_eq!(base.display.size, SIZE_DISPLAY);
        assert!((big.body.size - SIZE_BODY * 1.25).abs() < 1e-4);
        assert!((big.title.line_height - SIZE_TITLE * 1.25 * LINE_HEIGHT_RATIO).abs() < 1e-3);
        // 中文不低于 12pt：最小档减去缩放下限（0.8）也不低于 9.6，默认档 ≥ 12。
        assert!(base.caption.size >= 12.0);
    }

    #[test]
    fn font_scale_follows_settings_and_is_clamped() {
        let mut settings = AppSettings::default();
        assert_eq!(font_scale(&settings), 1.0);
        settings.font_size_level = "large".to_owned();
        assert_eq!(font_scale(&settings), 1.15);
        settings.font_size_scale = Some(9.0);
        assert_eq!(font_scale(&settings), 1.6);
        settings.font_size_scale = Some(f32::NAN);
        assert_eq!(font_scale(&settings), 1.0);
    }

    #[test]
    fn i18n_keys_switch_between_chinese_and_english() {
        // i18n 引擎复用 clippi-core：切语言后 I18nKey::text() 立刻给出另一栏文案。
        clippi_core::core::i18n::set_language("en");
        assert_eq!(I18nKey::SettingTheme.text(), "Appearance");
        clippi_core::core::i18n::set_language("zh_CN");
        assert_eq!(I18nKey::SettingTheme.text(), "外观");
        clippi_core::core::i18n::set_language("en");
    }
}
