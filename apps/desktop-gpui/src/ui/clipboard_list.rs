//! --- Clipboard list — variable-height virtual scrolling list. ---
//!
//! --- Uses `gpui_kit::component::v_virtual_list` to efficiently render thousands ---
//! --- of clipboard items with dynamic card heights (68— 28px). ---

use chrono::{DateTime, Utc};
use std::borrow::Borrow;
use std::time::Instant;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::v_virtual_list;
use gpui_kit::component::VirtualListScrollHandle;

use clippi_core::core::click_action::ClickAction;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{
    ClipboardItem, ContentType, FileData, HotkeyPasteFormat, PendingImageView,
};
use clippi_core::state::app::AppState;

use super::clipboard_card::{estimate_card_height, ClipboardCard};
use super::components::reorder::DragAutoScroll;
use super::components::smooth_scroll::SmoothScroll;
use super::context_menu::{ContextMenu, MenuItemContext};
use super::design::palette::Palette;
use super::font::sx;
use super::hover_toolbar::ToolbarBounds;
use super::preview::{PreviewPanelEvent, PreviewPanelView};
use super::search_box::SearchBox;
use super::tag_picker::TagState;
use super::widgets;

const CLIPBOARD_ROW_VERTICAL_SPACE: f32 = 12.0;
const CLIPBOARD_BOTTOM_SCROLL_INSET: f32 = 36.0;
/// `auto_scroll_to_top` 的生效半径：视口距列表顶部不超过这么多像素时，才算
/// 「用户还在看最新」，否则视为在翻历史，不做程序化归位。
const AUTO_SCROLL_TOP_SLACK: f32 = 120.0;
const CLIPBOARD_SCROLLBAR_WIDTH: f32 = 16.0;
/// 卡片与窗口左右边缘的间距。滚动区本身铺满面板宽度，间距由行内边距提供，
/// 这样滚动条能贴在面板最右侧（与设置页一致）。
const CLIPBOARD_ROW_HORIZONTAL_PADDING: f32 = 8.0;
const TAG_PICKER_WIDTH: f32 = 304.0;
const TAG_PICKER_CARD_ANCHOR_Y: f32 = 10.0;
const TAG_PICKER_FALLBACK_X: f32 = 400.0;
const TAG_PICKER_FALLBACK_Y: f32 = 80.0;

/// gpui 0.3 起 `Modifiers::secondary` 需要 `&App` 查询平台；旧版（0.2.2）
/// 是编译期判断。此处保持旧语义（Windows=Ctrl / macOS=Cmd），避免把
/// `&App` 穿进纯逻辑与其单测。
fn secondary_modifier(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

fn additive_selection_modifier(modifiers: Modifiers) -> bool {
    modifiers.control || secondary_modifier(modifiers)
}

fn primary_modifier_pressed(modifiers: Modifiers) -> bool {
    secondary_modifier(modifiers)
}

/// Pending image placeholders are non-persisted and identified by meta_type.
/// Transfer entries also use negative ids, so the id alone is not sufficient.
fn item_is_pending(item: &ClipboardItem) -> bool {
    item.meta_type == "pending-image"
}

/// Collect the ids of every selectable (non-pending) item currently held by the
/// list (self.items = visible filter results + pending image placeholders).
/// Used by Ctrl/Cmd+A; pending placeholders are excluded, matching the
/// toggle_index / range_select_to_index selection rules.
fn collect_selectable_ids<T: Borrow<ClipboardItem>>(items: &[T]) -> Vec<i64> {
    items
        .iter()
        .map(|item| item.borrow())
        .filter(|item| !item_is_pending(item))
        .map(|item| item.id)
        .collect()
}

/// Stable pairwise reorder for usage updates, mirroring the AppState usage
/// reorder rule: created_at ordering keeps positions; favorites-first keyword
/// searches reorder only inside each group. Items move together with their
/// cached heights so index-based card sizes stay correct.
fn reorder_usage_pairs<T: Borrow<ClipboardItem>>(
    pairs: &mut [(T, gpui::Size<gpui::Pixels>)],
    sort_by_created: bool,
    favorites_first: bool,
) {
    if sort_by_created || pairs.is_empty() {
        return;
    }
    if favorites_first {
        let split = pairs
            .iter()
            .position(|(item, _)| !item.borrow().is_favorite)
            .unwrap_or(pairs.len());
        pairs[..split].sort_by_key(|(item, _)| std::cmp::Reverse(item.borrow().updated_at));
        pairs[split..].sort_by_key(|(item, _)| std::cmp::Reverse(item.borrow().updated_at));
    } else {
        pairs.sort_by_key(|(item, _)| std::cmp::Reverse(item.borrow().updated_at));
    }
}

fn can_incrementally_sync_usage<L: Borrow<ClipboardItem>, A: Borrow<ClipboardItem>>(
    local_items: &[L],
    item_sizes_len: usize,
    app_items: &[A],
    touched: &[i64],
    transfer_filter_active: bool,
    force_full_reload: bool,
) -> bool {
    if transfer_filter_active
        || force_full_reload
        || touched.is_empty()
        || item_sizes_len != local_items.len()
    {
        return false;
    }

    let local_ids: HashSet<i64> = local_items.iter().map(|item| item.borrow().id).collect();
    let app_visible_ids: HashSet<i64> = app_items
        .iter()
        .map(|item| item.borrow())
        .filter(|item| {
            item.content_type != ContentType::File
                || !FileData::from_json(&item.file_data).is_transfer()
        })
        .map(|item| item.id)
        .collect();

    local_ids.len() == local_items.len()
        && app_visible_ids.len() == local_items.len()
        && local_ids == app_visible_ids
        && touched.iter().all(|id| local_ids.contains(id))
}

fn item_id_at<T: Borrow<ClipboardItem>>(items: &[T], index: Option<usize>) -> Option<i64> {
    index
        .and_then(|index| items.get(index))
        .map(|item| item.borrow().id)
}

fn item_index<T: Borrow<ClipboardItem>>(items: &[T], id: Option<i64>) -> Option<usize> {
    id.and_then(|id| items.iter().position(|item| item.borrow().id == id))
}

#[cfg(target_os = "macos")]
fn macos_control_modifier_pressed() -> bool {
    objc2_app_kit::NSEvent::modifierFlags_class()
        .contains(objc2_app_kit::NSEventModifierFlags::Control)
}

/// Types of confirmation dialogs that can be shown.
/// [FUTURE] Add variants here for other confirmation scenarios
/// (e.g. RemoveBlacklist { app_name: String } for hotkey settings).
#[derive(Clone)]
pub(crate) enum ConfirmDialogState {
    Single { id: i64 },
    Batch { count: usize },
    Transfer { hash: String },
    TransferBatch { hashes: Vec<String> },
}

pub enum ClipboardListEvent {
    OpenEdit(i64),
    /// Open the standalone preview window for this item.
    OpenPreview(i64),
    /// Show (or retarget) the native hover flyout beside the main window.
    PreviewFlyoutShow(crate::ui::preview::PreviewFlyoutTarget),
    /// Shrink the expanded flyout back to the compact sheet at this target:
    /// the pointer returned to the clipboard list and now hovers this card.
    PreviewFlyoutCollapse {
        retarget: crate::ui::preview::PreviewFlyoutTarget,
    },
    /// Hide the native hover flyout.
    PreviewFlyoutHide,
    /// Grow the same flyout window into the full preview.
    PreviewFlyoutExpand(i64),
    /// Build the full preview off-canvas during the hover dwell so promotion
    /// reveals an already-measured document instead of parsing on the fly.
    PreviewFlyoutPrewarm(i64),
    /// The empty-state action cleared every filter dimension; the search box
    /// clears its text field so the visible query matches the state again.
    ClearFilters,
    /// First-run empty state primary action: open the settings page.
    OpenSettings,
    RequestHide,
}

/// Modifier kind for a modified double-click paste candidate.
enum ModifiedPasteModifier {
    Bitmap,
    PlainText,
}

/// One-shot candidate for modified double-click paste, established when a
/// first modified click leaves the selection set unchanged.
struct ModifiedDoubleClickCandidate {
    item_id: i64,
    modifier: ModifiedPasteModifier,
}

/// Normalized modifier classification for modified double-click gestures.
///
/// Only a bare primary modifier (Ctrl on Windows/Linux, Cmd on macOS) or a
/// bare Shift forms a paste kind. Any extra modifier (Alt, Fn, Win/Super, …)
/// or combination (Ctrl+Shift, …) yields `None`, so those gestures can never
/// establish a candidate or paste on the second click. Shared by candidate
/// formation and double-click matching so both sides stay consistent.
fn modified_double_click_kind(modifiers: Modifiers) -> Option<ModifiedPasteModifier> {
    if modifiers.number_of_modifiers() != 1 {
        return None;
    }
    if primary_modifier_pressed(modifiers) {
        Some(ModifiedPasteModifier::Bitmap)
    } else if modifiers.shift {
        Some(ModifiedPasteModifier::PlainText)
    } else {
        None
    }
}

/// Paste-click gesture mode, normalized from the persisted
/// `paste_click_mode` setting. `DoubleClick` is the default and must round-trip
/// to the legacy behavior; `SingleClick` is the opt-in single-click paste mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteClickMode {
    DoubleClick,
    SingleClick,
}

impl PasteClickMode {
    /// 手势模式由「左键单击是否有动作」决定：单击有动作就是单击模式（每次
    /// 点击最多触发一次动作，双击事件不再重复触发）；单击无动作则退回双击
    /// 模式，由第二次点击决定。
    fn from_actions(actions: &clippi_core::core::click_action::ClickActions) -> Self {
        if actions.single == clippi_core::core::click_action::ClickAction::None {
            PasteClickMode::DoubleClick
        } else {
            PasteClickMode::SingleClick
        }
    }
}

/// Resolved modifier intent for a card click gesture. This is the semantic
/// bucket the dispatch matrix switches on; `classify_card_modifier` derives it
/// from the raw GPUI `Modifiers` so the two spreadsheet columns (paste format
/// and selection routing) stay consistent. The classification mirrors the
/// legacy selection precedence (`additive_selection_modifier` first, then
/// `shift`, else single select) so double-click mode never changes behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardModifier {
    /// No modifier key held.
    None,
    /// Bare additive modifier (Ctrl on Windows/Linux, Cmd on macOS): additive
    /// selection and bitmap paste intent.
    Primary,
    /// Bare Shift: range selection and plain-text paste intent.
    Shift,
    /// Additive (Ctrl/Cmd) combined with other modifiers (Ctrl+Shift, Ctrl+Alt, …):
    /// additive selection; never a paste.
    AdditiveCombo,
    /// Shift combined with non-additive modifiers (Shift+Alt, Shift+Fn, …):
    /// range selection (double-click mode); never a paste (single-click mode).
    ShiftCombo,
    /// Any other modifier or combination (Alt, Fn, Win/Super, …): no action.
    Other,
}

/// Classify raw GPUI modifiers into the `CardModifier` buckets. Keeps the
/// format mapping (`primary_modifier_pressed`/`secondary()`) and the legacy
/// selection routing (`additive_selection_modifier`) consistent across modes.
fn classify_card_modifier(modifiers: Modifiers) -> CardModifier {
    let count = modifiers.number_of_modifiers();
    if count == 0 {
        return CardModifier::None;
    }
    if count == 1 {
        if additive_selection_modifier(modifiers) {
            return CardModifier::Primary;
        }
        if modifiers.shift {
            return CardModifier::Shift;
        }
        return CardModifier::Other;
    }
    if additive_selection_modifier(modifiers) {
        return CardModifier::AdditiveCombo;
    }
    if modifiers.shift {
        return CardModifier::ShiftCombo;
    }
    CardModifier::Other
}

/// Outcome of dispatching a card click, produced by `resolve_card_click_action`.
/// Each arm maps to a single existing selection or paste call — never a second
/// state system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardClickAction {
    /// Consume the click without selecting or pasting.
    Noop,
    /// Make this item the single selection (clears any multi-selection).
    SelectSingle,
    /// Toggle-add/remove this item from the selection (Ctrl/Cmd+click).
    ToggleSelect,
    /// Range-select from the anchor to this item (Shift+click).
    RangeSelect,
    /// Paste this single item with default full formatting.
    PasteDefault,
    /// Paste this single item as plain text.
    PastePlain,
    /// Paste this single image item as a bitmap.
    PasteBitmap,
}

/// Table-driven dispatcher for a card click (04-spec §2.2 / §2.3) and the
/// cross-mode contracts (§2.4). Pure: no GPUI context, no repository handle.
///
/// Inputs are the resolved decision bits so this is directly unit-testable:
/// - `mode`: `SingleClick` applies the §2.3 matrix; `DoubleClick` applies the
///   §2.2 single-click selection semantics (double-click *paste* stays in
///   `handle_double_click` / `double_click_paste_default`, untouched).
/// - `clicked_is_selected`: whether the clicked item is in the selection *at
///   click time* — read before any selection mutation (§2.4 short-judge).
/// - `selected_count`: the click-time selection size.
/// - `modifier`: the resolved modifier intent.
/// - `is_image`: whether the clicked item is an `ContentType::Image`.
///
/// In single-click mode an unmodified click pastes the clicked item by id when
/// the list is not in a multi-selection. This deliberately does not depend on
/// hover-driven selection, which may not have run when the window opens under
/// an already-stationary cursor. In a multi-selection, any ordinary click only
/// exits multi-select and selects the clicked item. Modified clicks retain
/// selection-aware behavior.
fn resolve_card_click_action(
    mode: PasteClickMode,
    clicked_is_selected: bool,
    selected_count: usize,
    modifier: CardModifier,
    is_image: bool,
) -> CardClickAction {
    match mode {
        // Double-click mode preserves the legacy single-click selection
        // semantics (04-spec §2.2): additive toggles, shift ranges, everything
        // else single-selects. Paste happens only on the paired double-click
        // event (handle_double_click / double_click_paste_default), never here.
        PasteClickMode::DoubleClick => match modifier {
            // Bare additive (Ctrl/Cmd) or additive+other (Ctrl+Shift, Ctrl+Alt)
            // follow the legacy additive-first toggle branch.
            CardModifier::Primary | CardModifier::AdditiveCombo => CardClickAction::ToggleSelect,
            // Bare Shift or Shift+non-additive follow the legacy range branch.
            CardModifier::Shift | CardModifier::ShiftCombo => CardClickAction::RangeSelect,
            // No modifier, or Alt/Fn/Win-Super alone, fall to the legacy
            // single-select branch. This is still a selection, not a paste —
            // the "no paste / no candidate" guarantee for these modifiers
            // is enforced in handle_double_click.
            CardModifier::None | CardModifier::Other => CardClickAction::SelectSingle,
        },
        // Single-click mode applies the §2.3 matrix.
        PasteClickMode::SingleClick => {
            // Multi-selection (>1): the click gesture is selection management
            // ONLY and never pastes — batch paste is via the float button
            // (`batch_paste`) alone (04-spec v2 §2.3 multi-select table, §2.4).
            if selected_count > 1 {
                return match modifier {
                    // Ordinary click exits multi-select and leaves the clicked
                    // card as the sole selection; it never pastes.
                    CardModifier::None => CardClickAction::SelectSingle,
                    // Bare Ctrl/Cmd → toggle this item's selection membership.
                    CardModifier::Primary => CardClickAction::ToggleSelect,
                    // Bare Shift → range-select from the anchor to this item.
                    CardModifier::Shift => CardClickAction::RangeSelect,
                    // Any combination or other modifier → no action, never a
                    // paste, never a candidate (§2.4/§5).
                    CardModifier::AdditiveCombo
                    | CardModifier::ShiftCombo
                    | CardModifier::Other => CardClickAction::Noop,
                };
            }
            // Outside multi-select, the ordinary single-click gesture targets
            // the card under the pointer regardless of stale/missing selection.
            if modifier == CardModifier::None {
                return CardClickAction::PasteDefault;
            }
            // Single-select state (=1) — §2.3 single-select table, unchanged.
            match modifier {
                CardModifier::None => unreachable!("handled above"),
                CardModifier::Primary => {
                    if clicked_is_selected {
                        if is_image {
                            CardClickAction::PasteBitmap
                        } else {
                            CardClickAction::Noop
                        }
                    } else {
                        CardClickAction::ToggleSelect
                    }
                }
                CardModifier::Shift => {
                    if clicked_is_selected {
                        CardClickAction::PastePlain
                    } else {
                        CardClickAction::RangeSelect
                    }
                }
                // Any combination or other modifier (Ctrl+Shift, Alt, Fn, Win/Super,
                // …) → no action, never a paste, never a candidate (§2.4/§5).
                CardModifier::AdditiveCombo | CardModifier::ShiftCombo | CardModifier::Other => {
                    CardClickAction::Noop
                }
            }
        }
    }
}

impl EventEmitter<ClipboardListEvent> for ClipboardListView {}

/// 按住左键移动多少像素后算「拖出」而不是「点击」。
///
/// 6 px 是常见的小抖动容忍值：小于它的位移仍然被当成点击，避免手抖把粘贴
/// 变成拖出。
const DRAG_OUT_THRESHOLD: f32 = 6.0;

/// 卡片工具条上会弹出菜单的按钮。
///
/// 这些菜单只包含该按钮自己的动作，条目上下文仍取自 `context_menu_item`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMenu {
    /// 三点按钮：预览、打开、备注、标签；图片条目另加「粘贴为位图」
    /// 「查看图片」。条目类型由 `context_menu_item` 现场推导，不用预先传入。
    More,
    /// 清理按钮：五种清理后粘贴。
    Clean,
}

/// The clipboard list view entity.
pub struct ClipboardListView {
    items: Vec<Rc<ClipboardItem>>,
    pending_images: Vec<PendingImageView>,
    item_sizes: Rc<Vec<Size<Pixels>>>,
    /// Cumulative row tops matching [`Self::item_sizes`] (see [`row_offsets`]).
    ///
    /// Rebuilt together with `item_sizes` so pointer hit tests can binary
    /// search instead of walking from row 0 on every mouse move.
    row_offsets: Rc<Vec<f32>>,
    card_height_mode: String,
    /// Scale the current `item_sizes` were computed at. When the font size
    /// setting changes, this differs from the live `font::scale()` and the
    /// cached heights are recomputed on the next refresh.
    sizes_font_scale: f32,
    /// Per-row heights keyed by item id, stamped with the `updated_at` they
    /// were computed from.
    ///
    /// `estimate_card_height` parses each row's `rich_data` (and `file_data`
    /// for file rows), so recomputing every row on each `set_items` made a
    /// keyword keystroke parse the whole result page a second time right after
    /// the database scan had already parsed it. A row's height only depends on
    /// its content, the height mode and the font scale, and `updated_at` moves
    /// whenever the content is rewritten.
    height_cache: HashMap<i64, (DateTime<Utc>, f32)>,
    /// Height mode `height_cache` was built for.
    height_cache_mode: String,
    /// Font scale `height_cache` was built for.
    height_cache_scale: f32,
    scroll_handle: VirtualListScrollHandle,
    wheel_scroll: SmoothScroll,
    /// Fingerprint of the filter set the last auto-scroll decision saw, so a
    /// refresh of the same result set can be told apart from a new one (see
    /// `should_auto_scroll_to_latest`).
    filter_signature: String,
    /// The list was emptied (window hidden) and is about to be refilled: the
    /// next fill still honours `auto_scroll_to_top`, because summoning the
    /// window should show the newest entry no matter where the user left off.
    restore_scroll_to_latest: bool,
    focus_handle: FocusHandle,
    selected_ids: Vec<i64>,
    selected_index: Option<usize>,
    anchor_index: Option<usize>,
    state: Entity<AppState>,
    /// Reference to the search box for programmatic focus (Ctrl+F).
    /// Set after construction to resolve circular dependency.
    pub(crate) search_bar: Option<Entity<SearchBox>>,
    // --- Hover tracking ---
    hovered_index: Option<usize>,
    toolbar_bounds: ToolbarBounds,
    hover_scroll_y: Pixels,
    hover_viewport: Bounds<Pixels>,
    hover_blocked: bool,
    last_hover_pos: Option<Point<Pixels>>,
    // --- Hover preview flyout ---
    preview_panel: Entity<PreviewPanelView>,
    /// Index the pending hover timer belongs to; `None` means no timer.
    preview_hover_index: Option<usize>,
    preview_hover_generation: u64,
    preview_hover_task: Option<Task<()>>,
    preview_hide_generation: u64,
    preview_hide_task: Option<Task<()>>,
    /// Pointer is inside the flyout: keep the card hover and the panel alive.
    preview_panel_hovered: bool,
    /// Main window rect / scale, used by the flyout cursor watchdog.
    main_screen_bounds: Bounds<Pixels>,
    main_scale_factor: f32,
    preview_watch_task: Option<Task<()>>,
    /// When the pointer entered the flyout; drives the auto-expand dwell.
    preview_panel_hover_since: Option<Instant>,
    /// The same flyout window has been promoted to the full preview.
    preview_expanded: bool,
    /// Item whose full preview has been prewarmed this hover session; avoids
    /// re-emitting the off-canvas build on every watchdog tick.
    preview_prewarm_id: Option<i64>,
    /// Once entered, leaving the flyout dismisses it (even back over the list).
    preview_panel_entered: bool,
    /// Grace while the pointer crosses the gap between main and flyout.
    preview_left_both_since: Option<Instant>,
    _preview_subscription: Option<Subscription>,
    // --- Context menu state ---
    context_menu_visible: bool,
    context_menu_x: f32,
    context_menu_y: f32,
    context_menu_index: usize,
    context_menu_item: Option<ClipboardItem>,
    context_menu_is_batch: bool,
    /// 当前菜单由卡片工具条上的某个按钮弹出（只含该按钮自己的动作），
    /// 不是右键菜单。
    context_menu_card_menu: Option<CardMenu>,
    /// 左键按下的卡片与位置：按住移动超过阈值即开始拖出。
    drag_origin: Option<(usize, Point<Pixels>)>,
    tag_picker_visible: bool,
    tag_picker_x: f32,
    tag_picker_y: f32,
    tag_picker_item_id: i64,
    tag_picker_is_batch: bool,
    // --- Cached selected count ---
    pub(crate) selected_count: usize,
    // --- Note editing state ---
    /// Which item is currently in note-edit mode (-1 = none).
    editing_note_id: i64,
    /// Shared InputState entity for the inline note editor.
    /// Created once at init, value is updated when editing starts.
    note_input: Entity<InputState>,
    /// Shared InputState for the tag picker's create-tag input.
    tag_create_input: Entity<InputState>,
    /// Scroll offset of the tag picker's tag grid, driven during a reorder drag.
    tag_picker_scroll: DragAutoScroll,
    /// Per-list image cache so card thumbnails/icons can be released on hide.
    image_cache: Entity<RetainAllImageCache>,
    /// Active confirmation dialog (None = hidden).
    confirm_dialog: Option<ConfirmDialogState>,
    /// Persisted last-selected item ID — survives across set_items calls
    /// (including the empty-item clear during window hide).
    last_selected_id: Option<i64>,
    last_lang_version: u64,
    /// WindowManager entity for hotkey recording coordination.
    window_manager: Entity<crate::ui::window_manager::WindowManager>,
    /// ID of item currently in hotkey-recording mode (-1 = none).
    recording_hotkey_id: i64,
    /// Serialized paste format selected while recording an item hotkey.
    recording_hotkey_format: String,
    /// One-shot guard for an ESC event already consumed by inline UI.
    escape_consumed_inline: bool,
    /// Candidate for Ctrl/Cmd/Shift double-click paste (see `handle_card_click`).
    modified_double_click_candidate: Option<ModifiedDoubleClickCandidate>,
}

impl ClipboardListView {
    pub fn new(
        items: Vec<ClipboardItem>,
        state: Entity<AppState>,
        window: &mut Window,
        cx: &mut App,
        window_manager: Entity<crate::ui::window_manager::WindowManager>,
    ) -> Self {
        let card_height_mode = state.read(cx).settings.card_height_mode.clone();
        let items: Vec<Rc<ClipboardItem>> = items.into_iter().map(Rc::new).collect();
        let item_sizes = Self::compute_sizes(&items, &card_height_mode);
        let row_offsets = Rc::new(row_offsets(&item_sizes));
        let item_sizes = Rc::new(item_sizes);
        let preview_panel = cx.new(|cx| PreviewPanelView::new(cx));
        let scroll_handle = VirtualListScrollHandle::new();
        let wheel_scroll = SmoothScroll::new(scroll_handle.base_handle());
        Self {
            items,
            pending_images: Vec::new(),
            item_sizes,
            row_offsets,
            card_height_mode,
            sizes_font_scale: crate::ui::font::scale(),
            height_cache: HashMap::new(),
            height_cache_mode: String::new(),
            height_cache_scale: 0.0,
            scroll_handle,
            wheel_scroll,
            filter_signature: String::new(),
            restore_scroll_to_latest: true,
            focus_handle: cx.focus_handle().tab_stop(true),
            selected_ids: Vec::new(),
            selected_index: None,
            anchor_index: None,
            state,
            search_bar: None,
            hovered_index: None,
            toolbar_bounds: Rc::new(Cell::new(None)),
            hover_scroll_y: px(0.),
            hover_viewport: Bounds::default(),
            hover_blocked: false,
            last_hover_pos: None,
            preview_panel,
            preview_hover_index: None,
            preview_hover_generation: 0,
            preview_hover_task: None,
            preview_hide_generation: 0,
            preview_hide_task: None,
            preview_panel_hovered: false,
            main_screen_bounds: Bounds::default(),
            main_scale_factor: 1.0,
            preview_watch_task: None,
            preview_panel_hover_since: None,
            preview_expanded: false,
            preview_prewarm_id: None,
            preview_panel_entered: false,
            preview_left_both_since: None,
            _preview_subscription: None,
            context_menu_visible: false,
            context_menu_x: 0.0,
            context_menu_y: 0.0,
            context_menu_index: 0,
            context_menu_item: None,
            context_menu_is_batch: false,
            context_menu_card_menu: None,
            drag_origin: None,
            tag_picker_visible: false,
            tag_picker_x: 0.0,
            tag_picker_y: 0.0,
            tag_picker_item_id: -1,
            tag_picker_is_batch: false,
            selected_count: 0,
            editing_note_id: -1,
            note_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(I18nKey::ListNotePlaceholder.text())
            }),
            tag_create_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(I18nKey::TagCreatePlaceholder.text())
            }),
            tag_picker_scroll: DragAutoScroll::new(),
            image_cache: RetainAllImageCache::new(cx),
            confirm_dialog: None,
            last_selected_id: None,
            last_lang_version: clippi_core::core::i18n::lang_version(),
            window_manager,
            recording_hotkey_id: -1,
            recording_hotkey_format: String::new(),
            escape_consumed_inline: false,
            modified_double_click_candidate: None,
        }
    }

    /// Replace the virtual-list geometry in one go.
    ///
    /// `item_sizes` and `row_offsets` must always describe the same rows, so
    /// every caller funnels through here instead of assigning `item_sizes`
    /// directly.
    fn set_item_sizes(&mut self, sizes: Vec<Size<Pixels>>) {
        self.row_offsets = Rc::new(row_offsets(&sizes));
        self.item_sizes = Rc::new(sizes);
    }

    /// Programmatic scroll to a row.
    ///
    /// Every "reveal this row" path funnels through here so a wheel glide that
    /// is still animating cannot keep writing the old offset after the list was
    /// moved deliberately — the jump would be undone by momentum the user no
    /// longer owns, which reads as "the wheel stopped working".
    fn scroll_to_row(&mut self, index: usize, strategy: ScrollStrategy) {
        self.wheel_scroll.cancel();
        self.scroll_handle.scroll_to_item(index, strategy);
    }

    /// Whether `auto_scroll_to_top` should actually move the list.
    ///
    /// The setting means "don't miss a new entry", but jumping while the user is
    /// reading deep history is the opposite of helpful: a single list refresh
    /// used to yank the viewport from the bottom of the history straight back to
    /// the newest row. So only these three cases snap to the latest entry:
    ///
    /// - the list was just refilled (first load, or the window was re-summoned
    ///   after being hidden — `restore_scroll_to_latest`);
    /// - the filter set changed, i.e. this is a different result set that should
    ///   be read from its first screen;
    /// - the viewport is still within [`AUTO_SCROLL_TOP_SLACK`] of the top, i.e.
    ///   the user is already looking at the newest content.
    fn should_auto_scroll_to_latest(&mut self, cx: &App) -> bool {
        let signature = self.state.read(cx).filters.signature();
        let filters_changed = signature != self.filter_signature;
        self.filter_signature = signature;
        if std::mem::take(&mut self.restore_scroll_to_latest) || filters_changed {
            return true;
        }
        f32::from(self.scroll_handle.offset().y) > -sx(AUTO_SCROLL_TOP_SLACK)
    }

    pub fn set_items(&mut self, items: Vec<ClipboardItem>, cx: &mut Context<Self>) {
        let started = Instant::now();
        // Keep card derivations across refreshes: the facts cache is keyed by
        // content fingerprint and asset epoch, so unchanged rows reuse their
        // parsed payload instead of reparsing every time the list updates.
        // A passive refresh (thumbnail ready, usage count) must not yank the
        // flyout away while the pointer is still on the same card. Only drop
        // it when the previewed entry is gone.
        let previewed_id = self.preview_panel.read(cx).item_id();
        self.state
            .update(cx, |state, _| state.clear_usage_sync_request());
        self.pending_images = self.state.read(cx).pending_images.clone();
        let combined = self.combined_with_pending(items);
        self.toolbar_bounds.set(None);
        self.prepare_height_cache();
        let heights =
            resolve_row_heights(&mut self.height_cache, &combined, &self.card_height_mode);
        crate::ui::frame_trace::record_set_items(started.elapsed(), combined.len());
        self.set_item_sizes(sizes_from_heights(&heights));
        self.sizes_font_scale = crate::ui::font::scale();
        // --- Persist current selection before swap (survives empty-item clears ---
        // --- during window hide, when hide() emits ClipboardChanged).         ---
        if let Some(idx) = self.selected_index {
            if let Some(item) = self.items.get(idx) {
                self.last_selected_id = Some(item.id);
            }
        }
        self.items = combined;
        self.selected_ids.clear();
        self.selected_index = None;
        self.anchor_index = None;
        self.selected_count = 0;
        self.hovered_index = None;
        self.modified_double_click_candidate = None;
        let auto_scroll_to_top = self.state.read(cx).settings.auto_scroll_to_top;
        let snap_to_latest =
            auto_scroll_to_top && !self.items.is_empty() && self.should_auto_scroll_to_latest(cx);
        if snap_to_latest {
            let latest_idx = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| !item_is_pending(item))
                .max_by_key(|(_, item)| &item.updated_at)
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.select_index_without_scroll(latest_idx, cx);
            self.scroll_to_row(latest_idx, ScrollStrategy::Top);
        } else if let Some(last_selected_id) = self.last_selected_id {
            // --- Keep position: restore the previously selected selectable item. ---
            // Transfer entries have negative IDs, so sign cannot distinguish
            // them from pending placeholders.
            if let Some(idx) = self
                .items
                .iter()
                .position(|item| item.id == last_selected_id && !item_is_pending(item))
            {
                self.select_index_without_scroll(idx, cx);
                // `auto_scroll_to_top` 开着却不归位，说明用户在翻历史：这时连
                // 「跟到选中项」也要跳过，否则选中项在顶部时同样会把视口拽上去。
                if !auto_scroll_to_top {
                    self.scroll_to_row(idx, ScrollStrategy::Top);
                }
            }
        }
        // --- Fallback: select first selectable (non-pending) item ---
        if self.selected_index.is_none() && !self.items.is_empty() {
            if let Some(idx) = self.items.iter().position(|item| !item_is_pending(item)) {
                self.select_index_without_scroll(idx, cx);
            }
        }
        if let Some(id) = previewed_id {
            if !self.items.iter().any(|item| item.id == id) {
                self.hide_preview_panel(cx);
            }
        }
        cx.notify();
    }

    /// Whether the current search applies favorites-first reordering.
    fn favorites_first_active(&self, cx: &Context<Self>) -> bool {
        let app = self.state.read(cx);
        app.settings.search_favorites_first && app.filters.has_keyword()
    }

    /// Explicit event: a favorites-first search was re-typed or batch-toggled.
    /// Bring the top of the reordered result into view and make the first
    /// result the active item. Only called from user-intent paths (search box
    /// input, batch favorite toggles) — generic refreshes must not jump.
    pub(crate) fn select_and_scroll_to_top_if_favorites_first(&mut self, cx: &mut Context<Self>) {
        if self.favorites_first_active(cx) && !self.items.is_empty() {
            // The hover toolbar is index-based; the reorder invalidates it, so
            // drop it and let the next mouse move recompute the hovered row.
            self.hovered_index = None;
            self.select_index_without_scroll(0, cx);
            self.scroll_to_row(0, ScrollStrategy::Top);
        }
    }

    /// Explicit event: a single favorite toggle reordered the result.
    /// Keep the toggled item as the active target — reselect it by id and
    /// bring it into view at its new group position, so a following Enter or
    /// copy acts on the same item the user just toggled. Falls back to the
    /// top of the list if the item left the result set.
    fn reselect_toggled_item_if_favorites_first(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if !self.favorites_first_active(cx) || self.items.is_empty() {
            return;
        }
        // The hover toolbar is index-based; the reorder invalidates it.
        self.hovered_index = None;
        if let Some(idx) = self.items.iter().position(|item| item.id == item_id) {
            self.select_index_without_scroll(idx, cx);
            self.scroll_to_row(idx, ScrollStrategy::Top);
        } else {
            self.select_and_scroll_to_top_if_favorites_first(cx);
        }
    }

    /// Drop the list's own item copies while the main window is hidden.
    ///
    /// AppState also clears its item list, but ClipboardListView keeps a
    /// separate Vec for virtual scrolling. Without clearing both, hidden
    /// windows can retain large clipboard payloads until the next reload.
    pub fn release_items_for_hide(&mut self, cx: &mut Context<Self>) {
        crate::ui::clipboard_card::clear_card_facts_cache();
        self.hide_preview_panel(cx);
        if let Some(idx) = self.selected_index {
            if let Some(item) = self.items.get(idx) {
                self.last_selected_id = Some(item.id);
            }
        }

        self.items.clear();
        self.items.shrink_to_fit();
        self.toolbar_bounds.set(None);
        self.set_item_sizes(Vec::new());
        // 下次填充（重新召唤窗口）仍要归位到最新条目。
        self.restore_scroll_to_latest = true;
        self.selected_ids.clear();
        self.selected_ids.shrink_to_fit();
        self.selected_index = None;
        self.anchor_index = None;
        self.selected_count = 0;
        self.hovered_index = None;
        self.modified_double_click_candidate = None;
        self.context_menu_visible = false;
        self.context_menu_index = 0;
        self.context_menu_item = None;
        self.tag_picker_visible = false;
        self.tag_picker_item_id = -1;
        self.confirm_dialog = None;
        self.editing_note_id = -1;
        self.escape_consumed_inline = false;
        self.image_cache = RetainAllImageCache::new(cx);
        cx.notify();
    }

    /// Reload local items from AppState without resetting valid UI state.
    /// Use after mutations (toggle_favorite, tag ops, delete) to keep the list
    /// in sync. Items retain their current order; re-sort on next window open.
    /// Selections/hover rows are re-mapped by ID, and stale selections for
    /// deleted/removed items are repaired so the list never keeps a dead
    /// multi-select state.
    pub(crate) fn sync_items_from_state(&mut self, cx: &mut Context<Self>) {
        self.hide_preview_panel(cx);
        self.state
            .update(cx, |state, _| state.clear_usage_sync_request());
        let app_items = self.state.read(cx).visible_items();
        self.pending_images = self.state.read(cx).pending_images.clone();
        let combined = self.combined_with_pending(app_items);
        self.toolbar_bounds.set(None);
        self.prepare_height_cache();
        let heights =
            resolve_row_heights(&mut self.height_cache, &combined, &self.card_height_mode);
        self.set_item_sizes(sizes_from_heights(&heights));
        self.sizes_font_scale = crate::ui::font::scale();

        // Capture the previous interaction positions by stable item ID before
        // replacing the list. Deletion shifts indices, so keeping stale indices
        // can leave a dead multi-selection that hover-to-select refuses to
        // replace (it only auto-selects when at most one item is selected).
        let previous_selected_id = item_id_at(&self.items, self.selected_index);
        let previous_anchor_id = item_id_at(&self.items, self.anchor_index);
        let previous_hovered_id = item_id_at(&self.items, self.hovered_index);
        let previous_selected_index = self.selected_index;

        self.items = combined;
        self.reconcile_selection_after_items_changed(
            previous_selected_id,
            previous_anchor_id,
            previous_hovered_id,
            previous_selected_index,
            cx,
        );
        cx.notify();
    }

    /// After `items` are reloaded from AppState, keep the list's selection in
    /// sync with AppState and drop IDs that no longer exist (e.g. deleted).
    ///
    /// Valid multi-selections are preserved. If every selected item vanished,
    /// select the row at the same visual index when possible, otherwise the
    /// first selectable item, so the list never keeps a stale multi-select
    /// count that prevents hover-driven selection.
    fn reconcile_selection_after_items_changed(
        &mut self,
        previous_selected_id: Option<i64>,
        previous_anchor_id: Option<i64>,
        previous_hovered_id: Option<i64>,
        previous_selected_index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let app_selected = self.state.read(cx).selected_ids.clone();
        let available_ids: HashSet<i64> = self
            .items
            .iter()
            .filter(|item| !item_is_pending(item))
            .map(|item| item.id)
            .collect();
        let kept_ids: Vec<i64> = app_selected
            .into_iter()
            .filter(|id| available_ids.contains(id))
            .collect();
        let first_kept_index = kept_ids
            .first()
            .and_then(|&id| item_index(&self.items, Some(id)));

        self.selected_ids = kept_ids;
        self.selected_count = self.selected_ids.len();

        if !self.selected_ids.is_empty() {
            // Preserve the active/anchor rows when they are still selected;
            // otherwise fall back to the first surviving selected row.
            let active_index = item_index(&self.items, previous_selected_id)
                .filter(|index| self.selected_ids.contains(&self.items[*index].id))
                .or(first_kept_index);
            let anchor_index = item_index(&self.items, previous_anchor_id)
                .filter(|index| self.selected_ids.contains(&self.items[*index].id))
                .or(first_kept_index);
            self.selected_index = active_index;
            self.anchor_index = anchor_index;

            // If AppState still contains selected IDs that are not visible in
            // this list, mirror the pruned set back so both stay consistent.
            if self.selected_ids.len() != self.state.read(cx).selected_ids.len() {
                let ids = self.selected_ids.clone();
                self.state.update(cx, |state, _cx| state.range_select(&ids));
            }
        } else {
            self.selected_index = None;
            self.anchor_index = None;

            // All previously selected items disappeared. Keep the UI usable by
            // selecting the same visual row if it is still a real item, else
            // the first selectable item.
            let fallback_index = previous_selected_index
                .filter(|index| *index < self.items.len())
                .filter(|index| !item_is_pending(&self.items[*index]))
                .or_else(|| self.items.iter().position(|item| !item_is_pending(item)));
            if let Some(index) = fallback_index {
                self.select_index_without_scroll(index, cx);
            }
        }

        // Re-map the hovered row by ID too; a deleted item must not leave a
        // stale index pointing at a different card after the list shifts.
        self.toolbar_bounds.set(None);
        self.hovered_index = item_index(&self.items, previous_hovered_id)
            .filter(|index| !item_is_pending(&self.items[*index]));
    }

    /// Prepend synthesized, non-persisted pending image placeholders so they
    /// render with the same `ClipboardCard` as real image items.
    fn combined_with_pending(&self, real_items: Vec<ClipboardItem>) -> Vec<Rc<ClipboardItem>> {
        if self.pending_images.is_empty() {
            return real_items.into_iter().map(Rc::new).collect();
        }
        let mut combined = Vec::with_capacity(self.pending_images.len() + real_items.len());
        for (index, pending) in self.pending_images.iter().enumerate() {
            combined.push(Rc::new(synthesize_pending_item(pending, index)));
        }
        combined.extend(real_items.into_iter().map(Rc::new));
        combined
    }

    /// Incremental sync after usage operations (copy/paste): only the touched
    /// items' `updated_at` is refreshed and the list reordered, keeping card
    /// heights and item payloads untouched. Falls back to one full sync when
    /// incremental syncing cannot be proven safe (transfer view, ID set
    /// mismatch, or no usage update happened).
    pub(crate) fn sync_items_from_state_for_usage(&mut self, cx: &mut Context<Self>) {
        let (touched, force_full_reload) = self
            .state
            .update(cx, |state, _| state.take_usage_sync_request());
        let selected_id = item_id_at(&self.items, self.selected_index);
        let anchor_id = item_id_at(&self.items, self.anchor_index);
        let hovered_id = item_id_at(&self.items, self.hovered_index);
        let safe = {
            let app = self.state.read(cx);
            can_incrementally_sync_usage(
                &self.items,
                self.item_sizes.len(),
                &app.items,
                &touched,
                app.transfer_filter_active,
                force_full_reload,
            )
        };
        if !safe {
            // One-time fallback: cannot prove the incremental update safe.
            self.sync_items_from_state(cx);
            self.selected_index = item_index(&self.items, selected_id).or_else(|| {
                self.selected_index
                    .filter(|index| *index < self.items.len())
            });
            self.anchor_index = item_index(&self.items, anchor_id)
                .or_else(|| self.anchor_index.filter(|index| *index < self.items.len()));
            self.toolbar_bounds.set(None);
            self.hovered_index = item_index(&self.items, hovered_id);
            cx.notify();
        } else {
            let (sort_by_created, favorites_first) = {
                let app = self.state.read(cx);
                for id in &touched {
                    if let Some(remote) = app.items.iter().find(|item| item.id == *id) {
                        if let Some(local) = self.items.iter_mut().find(|item| item.id == *id) {
                            Rc::make_mut(local).updated_at = remote.updated_at;
                        }
                    }
                }
                (
                    app.settings.sort_by_created,
                    app.settings.search_favorites_first
                        && app.filters.has_keyword()
                        && !app.filters.is_favorites_active(),
                )
            };
            // Pairwise reorder: move cached card heights together with their
            // items (item payloads are unchanged, so heights stay valid).
            let sizes: Vec<gpui::Size<gpui::Pixels>> = self.item_sizes.as_ref().clone();
            let mut pairs: Vec<(Rc<ClipboardItem>, gpui::Size<gpui::Pixels>)> =
                std::mem::take(&mut self.items)
                    .into_iter()
                    .zip(sizes)
                    .collect();
            reorder_usage_pairs(&mut pairs, sort_by_created, favorites_first);
            let mut new_items = Vec::with_capacity(pairs.len());
            let mut new_sizes = Vec::with_capacity(pairs.len());
            for (item, size) in pairs {
                new_items.push(item);
                new_sizes.push(size);
            }
            self.items = new_items;
            self.toolbar_bounds.set(None);
            self.set_item_sizes(new_sizes);
            self.selected_index = item_index(&self.items, selected_id);
            self.anchor_index = item_index(&self.items, anchor_id);
            self.toolbar_bounds.set(None);
            self.hovered_index = item_index(&self.items, hovered_id);
            cx.notify();
        }
        let auto_scroll_to_top = self.state.read(cx).settings.auto_scroll_to_top;
        if auto_scroll_to_top && !self.items.is_empty() && self.should_auto_scroll_to_latest(cx) {
            let latest_idx = self
                .items
                .iter()
                .enumerate()
                .max_by_key(|(_, item)| &item.updated_at)
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.select_index_without_scroll(latest_idx, cx);
            self.scroll_to_row(latest_idx, ScrollStrategy::Top);
            cx.notify();
        }
    }

    pub(crate) fn refresh_settings_from_state(
        &mut self,
        scroll_to_top: bool,
        cx: &mut Context<Self>,
    ) {
        let (card_height_mode, preview_hover_enabled) = {
            let settings = &self.state.read(cx).settings;
            (
                settings.card_height_mode.clone(),
                settings.preview_hover_enabled,
            )
        };
        if !preview_hover_enabled {
            self.hide_preview_panel(cx);
        }
        let scale_changed = self.sizes_font_scale != crate::ui::font::scale();
        if self.card_height_mode != card_height_mode || scale_changed {
            self.card_height_mode = card_height_mode;
            self.toolbar_bounds.set(None);
            self.prepare_height_cache();
            let heights =
                resolve_row_heights(&mut self.height_cache, &self.items, &self.card_height_mode);
            self.set_item_sizes(sizes_from_heights(&heights));
            self.sizes_font_scale = crate::ui::font::scale();
        }
        if scroll_to_top && !self.items.is_empty() && self.should_auto_scroll_to_latest(cx) {
            let latest_idx = self
                .items
                .iter()
                .enumerate()
                .max_by_key(|(_, item)| &item.updated_at)
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.select_index_without_scroll(latest_idx, cx);
            self.scroll_to_row(latest_idx, ScrollStrategy::Top);
        }
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// The list's focus handle, so callers can route keys back into it or
    /// recognize when it owns focus without touching private state.
    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }

    fn select_index(
        &mut self,
        index: usize,
        scroll_strategy: ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item_is_pending(item) {
            return;
        }
        let item_id = item.id;
        self.selected_ids.clear();
        self.selected_ids.push(item_id);
        self.selected_index = Some(index);
        self.anchor_index = Some(index);
        self.selected_count = 1;
        self.modified_double_click_candidate = None;
        self.scroll_to_row(index, scroll_strategy);
        self.state.update(cx, move |state, _cx| {
            state.select_single(item_id);
        });
        cx.notify();
    }

    fn select_index_without_scroll(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item_is_pending(item) {
            return;
        }
        let item_id = item.id;
        self.selected_ids.clear();
        self.selected_ids.push(item_id);
        self.selected_index = Some(index);
        self.anchor_index = Some(index);
        self.selected_count = 1;
        self.modified_double_click_candidate = None;
        self.state.update(cx, move |state, _cx| {
            state.select_single(item_id);
        });
        cx.notify();
    }

    /// Toggle selection of an item (Ctrl+click).
    fn toggle_index(&mut self, index: usize, cx: &mut Context<Self>) {
        self.modified_double_click_candidate = None;
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item_is_pending(item) {
            return;
        }
        let item_id = item.id;
        if let Some(pos) = self.selected_ids.iter().position(|&x| x == item_id) {
            // --- Don't deselect the last remaining item — always keep at least one selected ---
            if self.selected_ids.len() <= 1 {
                return;
            }
            self.selected_ids.remove(pos);
            // --- Keep selected_index/anchor_index pointing at a remaining selected item ---
            if self.selected_index == Some(index) || self.anchor_index == Some(index) {
                let first_remaining = self
                    .selected_ids
                    .first()
                    .and_then(|&id| self.items.iter().position(|item| item.id == id));
                if self.selected_index == Some(index) {
                    self.selected_index = first_remaining;
                }
                if self.anchor_index == Some(index) {
                    self.anchor_index = first_remaining;
                }
            }
        } else {
            self.selected_ids.push(item_id);
            self.anchor_index = Some(index);
            self.selected_index = Some(index);
        }
        self.selected_count = self.selected_ids.len();
        let selected = self.selected_ids.clone();
        self.state.update(cx, move |state, _cx| {
            state.range_select(&selected);
        });
        cx.notify();
    }

    /// Range select from anchor to given index (Shift+click).
    fn range_select_to_index(&mut self, index: usize, cx: &mut Context<Self>) {
        self.modified_double_click_candidate = None;
        let anchor = match self.anchor_index {
            Some(a) => a,
            None => {
                // --- No anchor — fall back to single select ---
                self.select_index_without_scroll(index, cx);
                return;
            }
        };
        self.selected_ids.clear();
        if anchor <= index {
            // --- Selecting downward: anchor (top) gets #1, count goes down ---
            for i in anchor..=index {
                if let Some(item) = self.items.get(i).filter(|item| !item_is_pending(item)) {
                    self.selected_ids.push(item.id);
                }
            }
        } else {
            // --- Selecting upward: anchor (bottom) gets #1, count goes up ---
            for i in (index..=anchor).rev() {
                if let Some(item) = self.items.get(i).filter(|item| !item_is_pending(item)) {
                    self.selected_ids.push(item.id);
                }
            }
        }
        self.selected_index = Some(index);
        self.selected_count = self.selected_ids.len();
        let selected = self.selected_ids.clone();
        self.state.update(cx, move |state, _cx| {
            state.range_select(&selected);
        });
        cx.notify();
    }

    /// Ctrl/Cmd+A — select every selectable (non-pending) item currently visible.
    /// Idempotent: repeating the shortcut keeps the same result (not a toggle).
    fn select_all_visible(&mut self, cx: &mut Context<Self>) {
        let ids = collect_selectable_ids(&self.items);
        if ids.is_empty() {
            // Empty or all-pending list: silent no-op.
            return;
        }
        self.selected_ids = ids.clone();
        // Point selected_index/anchor_index at the first selected (non-pending)
        // item so arrow-key navigation starts from a real entry even when a
        // pending placeholder sits at the top of self.items.
        self.selected_index = self.items.iter().position(|item| item.id == ids[0]);
        self.anchor_index = self.selected_index;
        self.selected_count = self.selected_ids.len();
        self.modified_double_click_candidate = None;
        // Replace AppState.selected_ids wholesale. `range_select` copies from
        // the slice; pass a direct reference to self.selected_ids (no clone).
        self.state.update(cx, |state, _cx| {
            state.range_select(&self.selected_ids);
        });
        cx.notify();
    }

    pub(crate) fn select_next(&mut self, scroll_strategy: ScrollStrategy, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let start = self.selected_index.map(|index| index + 1).unwrap_or(0);
        let next_index = (start..self.items.len())
            .find(|&i| self.items.get(i).is_some_and(|item| !item_is_pending(item)));
        if let Some(next_index) = next_index {
            self.select_index(next_index, scroll_strategy, cx);
        }
    }

    pub(crate) fn select_previous(
        &mut self,
        scroll_strategy: ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        if self.items.is_empty() {
            return;
        }
        let start = self.selected_index.map(|index| index.saturating_sub(1));
        let previous_index = start.and_then(|start| {
            (0..=start)
                .rev()
                .find(|&i| self.items.get(i).is_some_and(|item| !item_is_pending(item)))
        });
        if let Some(previous_index) = previous_index {
            self.select_index(previous_index, scroll_strategy, cx);
        }
    }

    // --- Keyboard-shortcut action helpers (pub(crate) so SearchBar can call them) ---

    /// Dismiss floating panels instead of pasting when any panel is open.
    /// Shared by `action_paste` and `action_paste_bitmap_or_default` so the
    /// list key handler and the search bar behave identically.
    fn guard_panels_before_paste(&mut self, cx: &mut Context<Self>) -> bool {
        if self.has_any_panel_or_editing() {
            self.dismiss_all_panels(cx);
            true
        } else {
            false
        }
    }

    /// ID of the single selected item, if exactly one item is selected.
    fn single_selected_id(&self) -> Option<i64> {
        if self.selected_ids.len() == 1 {
            self.selected_ids.first().copied()
        } else {
            None
        }
    }

    /// Paste selected item(s). Called from list key handler and search bar.
    pub(crate) fn action_paste(&mut self, plain: bool, cx: &mut Context<Self>) {
        if self.guard_panels_before_paste(cx) {
            return;
        }
        if self.selected_ids.len() > 1 {
            let ids = self.selected_ids.clone();
            self.state.update(cx, |s, _cx| s.batch_paste(&ids, plain));
        } else if let Some(item) = self
            .single_selected_id()
            .and_then(|id| self.items.iter().find(|item| item.id == id))
        {
            let id = item.id;
            if plain {
                self.state.update(cx, |s, _cx| s.paste_item_plain(id));
            } else {
                self.state.update(cx, |s, _cx| s.paste_item(id, plain));
            }
        }
        // Incremental when a usage update happened; falls back to a full sync
        // when nothing was touched (e.g. the selection no longer exists).
        self.sync_items_from_state_for_usage(cx);
    }

    /// Ctrl/Cmd+Enter: paste the single selected image as bitmap; any other
    /// selection falls back to the default paste behavior (`action_paste`).
    pub(crate) fn action_paste_bitmap_or_default(&mut self, cx: &mut Context<Self>) {
        if self.guard_panels_before_paste(cx) {
            return;
        }
        if let Some(item) = self
            .single_selected_id()
            .and_then(|id| self.items.iter().find(|item| item.id == id))
        {
            if item.content_type == ContentType::Image {
                let id = item.id;
                self.state.update(cx, |s, _cx| s.paste_image_as_bitmap(id));
                self.sync_items_from_state_for_usage(cx);
                return;
            }
        }
        let plain = self.state.read(cx).settings.copy_as_plain_text;
        self.action_paste(plain, cx);
    }

    /// Single-click selection plus modified double-click candidate arbitration.
    ///
    /// A candidate is established only when the first modified click targets
    /// the single selected item and leaves the selection set unchanged; the
    /// additive+Shift combination never forms a candidate.
    fn handle_card_click(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // --- Clicking another card while editing → commit first ---
        if self.editing_note_id > 0 {
            self.commit_note_edit(window, cx);
        }

        // Pending placeholders are not selectable until replaced by a real item.
        if self
            .items
            .get(index)
            .is_some_and(|item| item_is_pending(item))
        {
            return;
        }

        let mode = PasteClickMode::from_actions(&self.state.read(cx).settings.click_actions());
        match mode {
            PasteClickMode::SingleClick => self.handle_card_click_single(index, modifiers, cx),
            PasteClickMode::DoubleClick => self.handle_card_click_double(index, modifiers, cx),
        }
    }

    /// 按住左键移动：越过阈值就把这条拖出到外部应用。
    ///
    /// 只在「左键单击不粘贴」的配置下生效：否则按下时粘贴已经发生，再拖出
    /// 等于同一手势做两件事。
    fn handle_card_drag_move(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((origin_index, origin)) = self.drag_origin else {
            return;
        };
        if origin_index != index {
            return;
        }
        let dx = f32::from(position.x) - f32::from(origin.x);
        let dy = f32::from(position.y) - f32::from(origin.y);
        if (dx * dx + dy * dy).sqrt() < DRAG_OUT_THRESHOLD {
            return;
        }
        // 一次手势只起一次拖放。
        self.drag_origin = None;

        if self.state.read(cx).settings.click_actions().single == ClickAction::Paste {
            return;
        }
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item_is_pending(item) || !clippi_core::platform::drag_out::item_can_drag_out(item) {
            return;
        }
        let item_id = item.id;
        let wrote = self
            .state
            .update(cx, |state, _cx| state.write_item_for_drag_out(item_id));
        if !wrote {
            return;
        }
        // 只投递请求：真正的 OLE 拖放由主窗口过程执行（见 `platform::drag_out`）。
        // 在这里直接调 `DoDragDrop` 会在 GPUI 的可变借用里嵌套派发消息并崩溃。
        #[cfg(target_os = "windows")]
        let dispatched = match crate::window_hwnd(window) {
            Some(hwnd) => clippi_core::platform::drag_out::request_drag_out(hwnd),
            None => false,
        };
        #[cfg(not(target_os = "windows"))]
        let dispatched = false;
        if !dispatched {
            log::debug!("drag_out: gesture could not start");
        }
    }

    /// 中键动作：不改变选中，直接按配置复制或粘贴。
    fn handle_middle_click(&mut self, index: usize, cx: &mut Context<Self>) {
        let action = self.state.read(cx).settings.click_actions().middle;
        if action == ClickAction::None {
            return;
        }
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item_is_pending(item) {
            return;
        }
        // 中转条目没有「复制到剪贴板」的对应物，交给左键/右键处理。
        if item.id < 0 && item.meta_type == "transfer" {
            return;
        }
        let item_id = item.id;
        match action {
            ClickAction::Copy => {
                let plain = self.state.read(cx).settings.copy_as_plain_text;
                self.state.update(cx, |s, _cx| s.copy_item(item_id, plain));
            }
            ClickAction::Paste => {
                self.state.update(cx, |s, _cx| s.paste_item(item_id, false));
            }
            ClickAction::None => return,
        }
        self.sync_items_from_state_for_usage(cx);
    }

    /// Single-click paste mode dispatch (04-spec §2.3). The decision reads the
    /// click-time selection state first (§2.4 short-judge), resolves a single
    /// action via the pure `resolve_card_click_action`, then executes exactly
    /// that action — it never re-runs a selection change that undoes a decided
    /// paste. `handle_double_click` is a no-op in this mode, so any gesture
    /// (including two fast clicks) produces at most one paste.
    fn handle_card_click_single(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        let item_id = item.id;
        // Short-judge: read selection state NOW, before any mutation.
        let clicked_is_selected = self.selected_ids.contains(&item_id);
        let selected_count = self.selected_ids.len();
        let is_image = item.content_type == ContentType::Image;
        let mode = PasteClickMode::from_actions(&self.state.read(cx).settings.click_actions());
        let action = resolve_card_click_action(
            mode,
            clicked_is_selected,
            selected_count,
            classify_card_modifier(modifiers),
            is_image,
        );

        // Single-click mode never uses the modified-double-click candidate; a
        // stale candidate from a prior mode switch must not survive here.
        self.modified_double_click_candidate = None;

        match action {
            CardClickAction::Noop => {}
            CardClickAction::SelectSingle => self.select_index_without_scroll(index, cx),
            CardClickAction::ToggleSelect => self.toggle_index(index, cx),
            CardClickAction::RangeSelect => self.range_select_to_index(index, cx),
            // Paste exactly the clicked card. Do not reuse the double-click
            // helper here because that helper intentionally batch-pastes an
            // existing multi-selection.
            CardClickAction::PasteDefault => {
                self.single_click_paste_default(index, cx);
            }
            CardClickAction::PastePlain => {
                self.state.update(cx, |s, _cx| s.paste_item_plain(item_id));
                self.sync_items_from_state_for_usage(cx);
            }
            CardClickAction::PasteBitmap => {
                self.state
                    .update(cx, |s, _cx| s.paste_image_as_bitmap(item_id));
                self.sync_items_from_state_for_usage(cx);
            }
        }
    }

    /// Unmodified single-click behavior: target the clicked card by id, without
    /// consulting or mutating list selection. Transfer cards keep their
    /// open/download behavior.
    fn single_click_paste_default(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item.id < 0 && item.meta_type == "transfer" {
            let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
            let hash = file_data.remote_hash;
            let local_path = file_data.files.first().map(|file| file.path.clone());
            self.state.update(cx, |state, _cx| {
                if let Some(path) = local_path.filter(|path| !path.is_empty()) {
                    state.open_transfer_location(&path);
                } else {
                    state.download_transfer_entry(&hash);
                }
            });
            self.sync_items_from_state(cx);
            return;
        }
        let item_id = item.id;
        let action = self.state.read(cx).settings.click_actions().single;
        match action {
            ClickAction::Copy => {
                let plain = self.state.read(cx).settings.copy_as_plain_text;
                self.state
                    .update(cx, |state, _cx| state.copy_item(item_id, plain));
            }
            ClickAction::Paste => {
                self.state.update(cx, |state, _cx| {
                    state.paste_item(item_id, false);
                });
            }
            ClickAction::None => return,
        }
        self.sync_items_from_state_for_usage(cx);
    }

    /// Double-click (default) mode: legacy single-click selection plus modified
    /// double-click candidate arbitration. Kept byte-for-byte identical to the
    /// pre-single-click behavior so §2.2 never regresses.
    fn handle_card_click_double(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let before_ids = self.selected_ids.clone();
        let was_unique_selected = self.selected_ids.len() == 1
            && self
                .items
                .get(index)
                .is_some_and(|item| self.selected_ids[0] == item.id);
        let candidate_modifier = modified_double_click_kind(modifiers);

        if additive_selection_modifier(modifiers) {
            self.toggle_index(index, cx);
        } else if modifiers.shift {
            self.range_select_to_index(index, cx);
        } else {
            self.select_index_without_scroll(index, cx);
        }

        self.modified_double_click_candidate = match candidate_modifier {
            Some(modifier) if was_unique_selected && self.selected_ids == before_ids => self
                .items
                .get(index)
                .map(|item| ModifiedDoubleClickCandidate {
                    item_id: item.id,
                    modifier,
                }),
            _ => None,
        };
    }

    /// Default paste behavior (no modifiers): paste with full formatting.
    ///
    /// Shared by the double-click default gesture and single-click paste mode:
    /// multi-selection batch-pastes all selected items; a single selected item
    /// pastes with full formatting, except a single transfer entry (unmodified)
    /// which opens/downloads instead of pasting (§2.4).
    fn double_click_paste_default(&mut self, index: usize, cx: &mut Context<Self>) {
        let action = self.state.read(cx).settings.click_actions().double;
        if action == ClickAction::None {
            return;
        }
        // Only Paste batches a multi-selection; Copy always targets the clicked
        // card, because "copy 5 items" has no unambiguous meaning on the
        // clipboard.
        if action == ClickAction::Paste && self.selected_ids.len() > 1 {
            let ids = self.selected_ids.clone();
            self.state.update(cx, |s, _cx| s.batch_paste(&ids, false));
            self.sync_items_from_state_for_usage(cx);
            return;
        }
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item.id < 0 && item.meta_type == "transfer" {
            let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
            let hash = file_data.remote_hash;
            let local_path = file_data.files.first().map(|file| file.path.clone());
            self.state.update(cx, |state, _cx| {
                if let Some(path) = local_path.filter(|path| !path.is_empty()) {
                    state.open_transfer_location(&path);
                } else {
                    state.download_transfer_entry(&hash);
                }
            });
            self.sync_items_from_state(cx);
            return;
        }
        let item_id = item.id;
        match action {
            ClickAction::Copy => {
                let plain = self.state.read(cx).settings.copy_as_plain_text;
                self.state.update(cx, |s, _cx| s.copy_item(item_id, plain));
            }
            ClickAction::Paste => {
                self.state.update(cx, |s, _cx| s.paste_item(item_id, false));
            }
            ClickAction::None => unreachable!("guarded above"),
        }
        self.sync_items_from_state_for_usage(cx);
    }

    /// Double-click with modifiers: paste only when the first click left the
    /// selection unchanged (candidate established); otherwise consume the click
    /// and keep the first click's selection result.
    ///
    /// In single-click paste mode this is a no-op: the first (single) click
    /// already performed the paste, so the second click of a fast double-click
    /// must not paste again (§2.4 single paste per gesture).
    fn handle_double_click(&mut self, index: usize, modifiers: Modifiers, cx: &mut Context<Self>) {
        let mode = PasteClickMode::from_actions(&self.state.read(cx).settings.click_actions());
        if mode == PasteClickMode::SingleClick {
            self.modified_double_click_candidate = None;
            return;
        }

        match modified_double_click_kind(modifiers) {
            // No modifiers at all — existing default paste, never gated by candidate.
            None if modifiers.number_of_modifiers() == 0 => {
                self.double_click_paste_default(index, cx);
                self.modified_double_click_candidate = None;
            }
            // Bare primary modifier (Ctrl/Cmd) — candidate-gated bitmap paste.
            Some(ModifiedPasteModifier::Bitmap) => {
                let Some(candidate) = self.modified_double_click_candidate.take() else {
                    return;
                };
                let Some(item) = self.items.get(index) else {
                    return;
                };
                if candidate.item_id == item.id
                    && matches!(candidate.modifier, ModifiedPasteModifier::Bitmap)
                    && item.content_type == ContentType::Image
                {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_image_as_bitmap(id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            // Bare Shift — candidate-gated plain-text paste.
            Some(ModifiedPasteModifier::PlainText) => {
                let Some(candidate) = self.modified_double_click_candidate.take() else {
                    return;
                };
                let Some(item) = self.items.get(index) else {
                    return;
                };
                if candidate.item_id == item.id
                    && matches!(candidate.modifier, ModifiedPasteModifier::PlainText)
                {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_item_plain(id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            // Any other modifier combination — consume the click, never paste.
            None => {
                self.modified_double_click_candidate = None;
            }
        }
    }

    /// Toggle favorite on selected item(s).
    pub(crate) fn action_toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let mut toggled_id: Option<i64> = None;
        if self.selected_count > 1 {
            self.state.update(cx, |s, _cx| s.batch_toggle_favorite());
        } else if let Some(idx) = self.selected_index {
            if let Some(item) = self.items.get(idx) {
                let id = item.id;
                toggled_id = Some(id);
                self.state.update(cx, |s, _cx| s.toggle_favorite(id));
            }
        }
        self.sync_items_from_state(cx);
        match toggled_id {
            Some(id) => self.reselect_toggled_item_if_favorites_first(id, cx),
            None => self.select_and_scroll_to_top_if_favorites_first(cx),
        }
    }

    /// Open the edit panel for the selected item.
    pub(crate) fn action_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(idx) = self.selected_index {
            if let Some(item) = self.items.get(idx) {
                cx.emit(ClipboardListEvent::OpenEdit(item.id));
            }
        }
    }

    /// Start inline note editing for the selected item.
    pub(crate) fn action_edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(idx) = self.selected_index {
            if let Some(item) = self.items.get(idx) {
                if item.id != self.editing_note_id {
                    let id = item.id;
                    let note = item.note.clone();
                    self.start_note_edit(id, &note, window, cx);
                }
            }
        }
    }

    /// Open the tag picker from keyboard actions, anchored to the selected row.
    pub(crate) fn action_show_tag_picker(&mut self, cx: &mut Context<Self>) {
        if self.has_any_panel_or_editing() {
            return;
        }

        let Some(selected_index) = self.selected_index else {
            return;
        };

        let Some(item) = self.items.get(selected_index) else {
            return;
        };

        let y = self
            .selected_item_tag_picker_y(selected_index)
            .unwrap_or(TAG_PICKER_FALLBACK_Y);

        let is_batch = self.selected_count > 1;
        let item_id = if is_batch { -1 } else { item.id };
        self.open_tag_picker(is_batch, item_id, y, cx);
    }

    fn open_tag_picker(
        &mut self,
        is_batch: bool,
        item_id: i64,
        anchor_y: f32,
        cx: &mut Context<Self>,
    ) {
        self.tag_picker_visible = true;
        self.tag_picker_x = self.fixed_tag_picker_x();
        self.tag_picker_y = anchor_y;
        self.tag_picker_is_batch = is_batch;
        self.tag_picker_item_id = if is_batch { -1 } else { item_id };
        // Every picker session opens on the first rows, whatever the old one scrolled to.
        self.tag_picker_scroll.reset();
        cx.notify();
    }

    fn fixed_tag_picker_x(&self) -> f32 {
        let list_bounds = self.scroll_handle.bounds();
        if list_bounds.size.width <= px(0.) {
            return TAG_PICKER_FALLBACK_X;
        }

        f32::from(list_bounds.left()) + (f32::from(list_bounds.size.width) - TAG_PICKER_WIDTH) / 2.0
    }

    fn selected_item_tag_picker_y(&self, selected_index: usize) -> Option<f32> {
        let list_bounds = self.scroll_handle.bounds();
        if list_bounds.size.width <= px(0.) || list_bounds.size.height <= px(0.) {
            return None;
        }

        // Prefix sums replace the O(selected_index) height walk.
        let row_top = self.row_offsets[selected_index.min(self.row_offsets.len() - 1)];
        let scroll_y = f32::from(self.scroll_handle.offset().y);
        let y = f32::from(list_bounds.top()) + row_top + scroll_y + TAG_PICKER_CARD_ANCHOR_Y;

        Some(y)
    }

    pub(crate) fn set_hover_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.hover_blocked != blocked {
            self.hover_blocked = blocked;
            self.hovered_index = None;
            self.toolbar_bounds.set(None);
            cx.notify();
        }
    }

    /// Grow the loaded page when scrolling nears the end of it.
    ///
    /// The list starts with a single page (see `AppState`'s incremental
    /// pagination). The virtual list renders the visible slice only, so the
    /// rest of the history is fetched lazily: once fewer than a few viewport
    /// heights of content remain below the fold, double the page width and
    /// re-sync. Deferred so this never mutates entities from a render pass —
    /// `refresh_pointer_hover` also runs at the top of `render`.
    fn request_next_page_if_near_end(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(&content_height) = self.row_offsets.last() else {
            return;
        };
        let viewport_height = f32::from(self.hover_viewport.size.height);
        if viewport_height <= 0. {
            return;
        }
        // 内容坐标系里视口底边之上的剩余内容：滚得越深，`hover_scroll_y`
        // 越负，剩余越少。
        let below_fold = content_height + f32::from(self.hover_scroll_y) - viewport_height;
        if below_fold > viewport_height * 3. {
            return;
        }
        cx.defer_in(window, |this, _window, cx| {
            if this.state.update(cx, |state, _| state.grow_loaded_page()) {
                this.sync_items_from_state(cx);
                cx.notify();
            }
        });
    }

    /// Hover is geometric, independent of keyboard selection and item ordering.
    /// Run on pointer movement and after layout so wheel/scrollbar/programmatic
    /// scrolling works even when the pointer is stationary.
    fn refresh_pointer_hover(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.main_screen_bounds = window.bounds();
        self.main_scale_factor = window.scale_factor();
        let scroll_y = self.scroll_handle.offset().y;
        if scroll_y != self.hover_scroll_y {
            self.toolbar_bounds.set(None);
            self.hover_scroll_y = scroll_y;
            self.hide_preview_panel(cx);
            self.request_next_page_if_near_end(window, cx);
        }
        let pointer = window.mouse_position();
        let bounds = self.scroll_handle.bounds();
        if bounds != self.hover_viewport {
            self.toolbar_bounds.set(None);
            self.hover_viewport = bounds;
        }
        // The flyout overlays the list, so the geometric hit test would keep
        // reporting a card behind it. While the pointer is inside the panel,
        // the previous card stays hovered and the panel must not retarget.
        if self.preview_panel_hovered {
            self.last_hover_pos = Some(pointer);
            return;
        }
        let toolbar = self.toolbar_bounds.get().filter(|(id, _)| {
            self.hovered_index
                .and_then(|index| self.items.get(index))
                .is_some_and(|item| item.id == *id)
        });
        let next =
            if self.hover_blocked || self.has_any_panel_or_editing() || !window.is_window_hovered()
            {
                None
            } else {
                pointer_hover_index(
                    pointer,
                    bounds,
                    scroll_y,
                    RowGeometry {
                        sizes: &self.item_sizes,
                        offsets: &self.row_offsets,
                        item_count: self.items.len(),
                    },
                    self.hovered_index,
                    toolbar.map(|(_, bounds)| bounds),
                )
            };
        if next != self.hovered_index {
            self.hovered_index = next;
            self.toolbar_bounds.set(None);
            cx.notify();
        }
        if next.is_some() {
            self.last_hover_pos = Some(pointer);
        }
        self.refresh_preview_hover(pointer, cx);
    }

    fn refresh_preview_hover(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let (enabled, delay, window_open) = {
            let state = self.state.read(cx);
            (
                state.settings.preview_hover_enabled,
                state.settings.preview_hover_delay_normalized(),
                state.preview_window_open,
            )
        };
        if !enabled || window_open {
            self.hide_preview_panel(cx);
            return;
        }
        let Some(index) = self.hovered_index else {
            self.preview_hover_index = None;
            self.preview_hover_generation = self.preview_hover_generation.wrapping_add(1);
            self.preview_hover_task = None;
            if self.preview_panel.read(cx).is_visible() {
                self.schedule_preview_hide(cx);
            }
            return;
        };
        let Some(item) = self.items.get(index) else {
            self.preview_hover_index = None;
            return;
        };
        let item_id = item.id;
        let blocked =
            item_is_pending(item) || self.selected_count > 1 || self.has_any_panel_or_editing();
        if blocked {
            self.hide_preview_panel(cx);
            return;
        }

        let (visible, current_id) = {
            let panel = self.preview_panel.read(cx);
            (panel.is_visible(), panel.item_id())
        };
        if visible {
            if current_id != Some(item_id) {
                if let Some(card) = self.preview_card_bounds(index) {
                    self.open_preview_panel(item_id, card, pointer, cx);
                }
            } else if !self.preview_expanded {
                if let Some(card) = self.preview_card_bounds(index) {
                    self.retarget_preview_pointer(card, pointer, cx);
                }
            }
            self.preview_hover_index = Some(index);
            return;
        }
        if self.preview_hover_index == Some(index) {
            return;
        }
        self.preview_hover_index = Some(index);
        self.schedule_preview_hover(index, delay, cx);
    }

    fn preview_card_bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        if self.hover_viewport.size.width <= px(0.) || index >= self.items.len() {
            return None;
        }
        // The prefix sums carry the row top directly; no walk from row 0.
        let top = self.row_offsets.get(index)?;
        let card_size = self.item_sizes.get(index)?;
        let card_left = self.hover_viewport.left() + px(CLIPBOARD_ROW_HORIZONTAL_PADDING);
        let card_width = (self.hover_viewport.size.width
            - px(CLIPBOARD_ROW_HORIZONTAL_PADDING * 2.)
            - px(CLIPBOARD_SCROLLBAR_WIDTH))
        .max(px(0.));
        Some(Bounds::new(
            point(
                card_left,
                self.hover_viewport.top() + self.scroll_handle.offset().y + px(*top) + px(4.),
            ),
            gpui::size(card_width, (card_size.height - px(8.)).max(px(0.))),
        ))
    }

    fn open_preview_panel(
        &mut self,
        item_id: i64,
        card: Bounds<Pixels>,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_preview_panel_for(item_id, card, pointer, false, cx);
    }

    /// Show or retarget the compact flyout. `collapse` switches the emitted
    /// event so the WindowManager shrinks the **expanded** flyout into this
    /// compact target instead of ignoring a stale compact show.
    fn open_preview_panel_for(
        &mut self,
        item_id: i64,
        card: Bounds<Pixels>,
        pointer: Point<Pixels>,
        collapse: bool,
        cx: &mut Context<Self>,
    ) {
        // Collapsing back onto the item already shown keeps its content and
        // fade state untouched: only the native window shrinks. Rebuilding the
        // model here would restart the entrance fade and read as a flicker.
        let keep_content = {
            let panel = self.preview_panel.read(cx);
            collapse && panel.is_visible() && panel.item_id() == Some(item_id)
        };
        let size = if keep_content {
            match self.preview_panel.read(cx).current_size() {
                Some(size) => size,
                None => return,
            }
        } else {
            let Some(item) = self.state.read(cx).load_full_item(item_id) else {
                return;
            };
            let privacy = self
                .state
                .read(cx)
                .settings
                .privacy_protection_types
                .clone();
            let plain_content_preview = self.state.read(cx).settings.plain_content_preview;
            self.preview_panel.update(cx, |panel, cx| {
                panel.show_native(&item, &privacy, plain_content_preview, cx)
            })
        };
        let target = self.flyout_target(card, pointer, size);
        if collapse {
            cx.emit(ClipboardListEvent::PreviewFlyoutCollapse { retarget: target });
        } else {
            cx.emit(ClipboardListEvent::PreviewFlyoutShow(target));
        }
        self.start_preview_watch(cx);
    }

    /// Pointer motion inside the card that already owns the flyout: only the
    /// geometry is re-emitted so the spring retargets; the panel's content and
    /// entrance fade are left alone. The window manager keeps one running
    /// spring loop and only swaps its goal cell, so every pointer sample lands
    /// on the next vsync without restarting the animation clock or querying
    /// native geometry beyond the cheap dock calculation.
    fn retarget_preview_pointer(
        &mut self,
        card: Bounds<Pixels>,
        pointer: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(size) = self.preview_panel.read(cx).current_size() else {
            return;
        };
        let target = self.flyout_target(card, pointer, size);
        cx.emit(ClipboardListEvent::PreviewFlyoutShow(target));
    }

    /// The connector overlay works in screen coordinates: translate the
    /// window-local card by the main window's origin.
    fn flyout_target(
        &self,
        card: Bounds<Pixels>,
        pointer: Point<Pixels>,
        size: Size<Pixels>,
    ) -> crate::ui::preview::PreviewFlyoutTarget {
        let origin = self.main_screen_bounds.origin;
        crate::ui::preview::PreviewFlyoutTarget {
            panel: self.preview_panel.clone(),
            card_top: f32::from(card.top()),
            size,
            card: Bounds::new(
                point(card.origin.x + origin.x, card.origin.y + origin.y),
                card.size,
            ),
            pointer_y: f32::from(pointer.y),
        }
    }

    fn schedule_preview_hover(&mut self, index: usize, delay_ms: u32, cx: &mut Context<Self>) {
        self.preview_hover_generation = self.preview_hover_generation.wrapping_add(1);
        let generation = self.preview_hover_generation;
        self.preview_hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay_ms as u64))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview_hover_generation != generation
                    || this.preview_hover_index != Some(index)
                    || this.preview_panel_hovered
                {
                    return;
                }
                let Some(item) = this.items.get(index) else {
                    return;
                };
                let item_id = item.id;
                let pointer = this.last_hover_pos.unwrap_or_default();
                let Some(card) = this.preview_card_bounds(index) else {
                    return;
                };
                this.open_preview_panel(item_id, card, pointer, cx);
            });
        }));
    }

    fn schedule_preview_hide(&mut self, cx: &mut Context<Self>) {
        self.preview_hide_generation = self.preview_hide_generation.wrapping_add(1);
        let generation = self.preview_hide_generation;
        // Replacing the handle also cancels a previous grace timer.
        self.preview_hide_task = Some(cx.spawn(async move |this, cx| {
            // Longer than the in-window sheet: the pointer has to cross the
            // main window and the desktop gap to reach the native flyout, and
            // the flyout's own hover event may arrive a frame later.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview_hide_generation != generation || this.preview_panel_hovered {
                    return;
                }
                if this.hovered_index.is_none() {
                    this.hide_preview_panel(cx);
                }
            });
        }));
    }

    /// Non-activating popups do not reliably deliver hover-out, so a periodic
    /// cursor check decides whether the pointer is still over the flyout or the
    /// main window. This also keeps the list's hover flag truthful.
    fn start_preview_watch(&mut self, cx: &mut Context<Self>) {
        self.preview_watch_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let keep = this.update(cx, |this, cx| {
                if !this.preview_panel.read(cx).is_visible() {
                    return false;
                }
                let panel = this.preview_panel.read(cx).screen_bounds();
                if panel.size.width <= px(0.) || panel.size.height <= px(0.) {
                    return true;
                }
                let Some((x, y)) = clippi_core::platform::monitor::get_cursor_pos() else {
                    return true;
                };
                let scale = this.main_scale_factor.max(0.5);
                let cursor = point(px(x as f32 / scale), px(y as f32 / scale));
                let in_panel = panel.contains(&cursor);
                this.preview_panel_hovered = in_panel;
                if in_panel {
                    this.preview_panel_entered = true;
                    this.preview_hide_generation = this.preview_hide_generation.wrapping_add(1);
                    this.preview_hide_task = None;
                    // Dwell on the flyout for the same delay the list uses
                    // before a card preview appears, then promote it to the
                    // standalone preview window.
                    let elapsed = this
                        .preview_panel_hover_since
                        .get_or_insert_with(Instant::now)
                        .elapsed();
                    let delay_ms = this
                        .state
                        .read(cx)
                        .settings
                        .preview_hover_delay_normalized();
                    // Build the full preview off-canvas once the entrance
                    // fade (167 ms) has settled, so the one-time parse and
                    // measure never drop a frame of the compact animation.
                    if !this.preview_expanded
                        && this.preview_panel.read(cx).auto_expand_allowed()
                        && elapsed >= std::time::Duration::from_millis(200)
                    {
                        if let Some(id) = this.preview_panel.read(cx).item_id() {
                            if this.preview_prewarm_id != Some(id) {
                                this.preview_prewarm_id = Some(id);
                                cx.emit(ClipboardListEvent::PreviewFlyoutPrewarm(id));
                            }
                        }
                    }
                    if elapsed >= std::time::Duration::from_millis(delay_ms as u64)
                        && !this.preview_expanded
                        && this.preview_panel.read(cx).auto_expand_allowed()
                    {
                        if let Some(id) = this.preview_panel.read(cx).item_id() {
                            this.preview_expanded = true;
                            // Same window grows; keep watching so leaving the
                            // enlarged preview still dismisses it.
                            cx.emit(ClipboardListEvent::PreviewFlyoutExpand(id));
                        }
                    }
                } else {
                    this.preview_panel_hover_since = None;
                    let in_main = this.main_screen_bounds.contains(&cursor);
                    if this.preview_expanded {
                        // The pointer left the enlarged preview back over the
                        // list: shrink to the hovered card (same card → only
                        // shrink; another card → shrink and retarget) instead
                        // of dismissing the flyout.
                        if in_main {
                            this.collapse_flyout_to_hovered(&cursor, cx);
                        }
                        // Crossing the gap (in neither window) falls through
                        // to the shared grace timer below.
                    } else if this.preview_panel_entered && in_main {
                        // Back over the list from the compact sheet: keep the
                        // preview; the regular hover machinery retargets it
                        // from the next mouse move.
                        this.preview_panel_entered = false;
                    }
                }
                let in_main = this.main_screen_bounds.contains(&cursor);
                if !in_panel && !in_main {
                    let since = this
                        .preview_left_both_since
                        .get_or_insert_with(Instant::now);
                    if since.elapsed() >= std::time::Duration::from_millis(350) {
                        this.hide_preview_panel(cx);
                        return false;
                    }
                } else {
                    this.preview_left_both_since = None;
                }
                true
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }));
    }

    /// The pointer left the enlarged preview back over the clipboard list:
    /// shrink the flyout to the compact sheet docked at the hovered card
    /// instead of dismissing it.
    fn collapse_flyout_to_hovered(&mut self, cursor: &Point<Pixels>, cx: &mut Context<Self>) {
        self.preview_expanded = false;
        self.preview_prewarm_id = None;
        self.preview_panel_entered = false;
        self.preview_panel_hover_since = None;
        // While the pointer hovered the flyout, hover updates were frozen;
        // recompute the hovered card from the cursor position directly.
        let origin = self.main_screen_bounds.origin;
        let pointer = point(cursor.x - origin.x, cursor.y - origin.y);
        let viewport = self.hover_viewport;
        let scroll_y = self.scroll_handle.offset().y;
        let index = pointer_hover_index(
            pointer,
            viewport,
            scroll_y,
            RowGeometry {
                sizes: &self.item_sizes,
                offsets: &self.row_offsets,
                item_count: self.items.len(),
            },
            self.hovered_index,
            None,
        )
        .filter(|&index| {
            !self
                .items
                .get(index)
                .is_some_and(|item| item_is_pending(item))
                && self.selected_count <= 1
                && !self.has_any_panel_or_editing()
        });
        let Some(index) = index else {
            self.hide_preview_panel(cx);
            return;
        };
        let Some(item) = self.items.get(index) else {
            self.hide_preview_panel(cx);
            return;
        };
        let item_id = item.id;
        let Some(card) = self.preview_card_bounds(index) else {
            self.hide_preview_panel(cx);
            return;
        };
        self.open_preview_panel_for(item_id, card, pointer, true, cx);
    }

    /// The pointer left the flyout window: close it unless it comes straight
    /// back. This is independent of the main window's stale hover geometry.
    fn schedule_preview_leave_hide(&mut self, cx: &mut Context<Self>) {
        self.preview_hide_generation = self.preview_hide_generation.wrapping_add(1);
        let generation = self.preview_hide_generation;
        self.preview_hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview_hide_generation == generation && !this.preview_panel_hovered {
                    this.hide_preview_panel(cx);
                }
            });
        }));
    }

    /// Close the hover flyout and cancel every pending hover/grace timer.
    pub fn hide_preview_panel(&mut self, cx: &mut Context<Self>) {
        self.preview_hover_generation = self.preview_hover_generation.wrapping_add(1);
        self.preview_hide_generation = self.preview_hide_generation.wrapping_add(1);
        self.preview_hover_task = None;
        self.preview_hide_task = None;
        self.preview_hover_index = None;
        self.preview_panel_hovered = false;
        self.preview_panel_hover_since = None;
        self.preview_expanded = false;
        self.preview_prewarm_id = None;
        self.preview_panel_entered = false;
        self.preview_left_both_since = None;
        let visible = self.preview_panel.read(cx).is_visible();
        if visible {
            self.preview_panel.update(cx, |panel, cx| panel.hide(cx));
            cx.emit(ClipboardListEvent::PreviewFlyoutHide);
            cx.notify();
        }
    }

    /// Wire the flyout's events once the entity exists. `App::subscribe` has
    /// no `&mut Self`, so this cannot live in `new`.
    pub(crate) fn attach_preview_panel(&mut self, cx: &mut Context<Self>) {
        if self._preview_subscription.is_some() {
            return;
        }
        let panel = self.preview_panel.clone();
        self._preview_subscription = Some(cx.subscribe(
            &panel,
            |this, _panel, event: &PreviewPanelEvent, cx| match event {
                // The event is emitted from inside the panel's own update;
                // touching it again here would re-enter that entity. Defer to
                // the next tick.
                PreviewPanelEvent::Expand(id) => {
                    let id = *id;
                    let list = cx.entity();
                    cx.defer(move |cx| {
                        list.update(cx, |this, cx| {
                            if this.preview_expanded {
                                return;
                            }
                            this.preview_expanded = true;
                            // Enlarge this same flyout window; do not open the
                            // standalone preview window.
                            cx.emit(ClipboardListEvent::PreviewFlyoutExpand(id));
                        });
                    });
                }
                PreviewPanelEvent::Copy(id) => {
                    let id = *id;
                    let list = cx.entity();
                    cx.defer(move |cx| {
                        list.update(cx, |this, cx| {
                            let plain = this.state.read(cx).settings.copy_as_plain_text;
                            this.state
                                .update(cx, |state, _cx| state.copy_item(id, plain));
                            this.sync_items_from_state_for_usage(cx);
                            cx.notify();
                        });
                    });
                }
                PreviewPanelEvent::HoverChanged(hovered) => {
                    this.preview_panel_hovered = *hovered;
                    if *hovered {
                        this.preview_hide_generation = this.preview_hide_generation.wrapping_add(1);
                        this.preview_hide_task = None;
                    } else {
                        // Leaving the flyout itself is decisive; do not wait for
                        // the main list to re-evaluate hover (its window may not
                        // receive a mouse move when the pointer goes elsewhere).
                        // While expanded the compact sheet is no longer rendered,
                        // so its hover-out is just the content swap — the cursor
                        // watchdog owns dismissal of the enlarged preview.
                        // Back over the list (e.g. just collapsed) the regular
                        // hover machinery keeps or retargets the sheet in place;
                        // hiding here would flash it out and re-show it later.
                        let over_main = clippi_core::platform::monitor::get_cursor_pos()
                            .is_some_and(|(x, y)| {
                                let scale = this.main_scale_factor.max(0.5);
                                this.main_screen_bounds
                                    .contains(&point(px(x as f32 / scale), px(y as f32 / scale)))
                            });
                        if !this.preview_expanded && !over_main {
                            this.schedule_preview_leave_hide(cx);
                        }
                    }
                    // Recompute the list's own hover against the live pointer;
                    // otherwise leaving the flyout can leave a stale
                    // `hovered_index` until the pointer happens to move again.
                    cx.notify();
                }
            },
        ));
    }

    fn pointer_tag_picker_y(&self) -> f32 {
        self.last_hover_pos
            .map(|p| f32::from(p.y))
            .unwrap_or(TAG_PICKER_FALLBACK_Y)
    }

    fn selected_transfer_hashes(&self) -> Vec<String> {
        self.selected_ids
            .iter()
            .filter_map(|selected_id| {
                let item = self.items.iter().find(|item| item.id == *selected_id)?;
                let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                (item.id < 0 && item.meta_type == "transfer" && !file_data.remote_hash.is_empty())
                    .then_some(file_data.remote_hash)
            })
            .collect()
    }

    fn request_delete(&mut self, target: ConfirmDialogState, cx: &mut Context<Self>) {
        if self.state.read(cx).settings.confirm_delete {
            self.confirm_dialog = Some(target);
        } else {
            match target {
                ConfirmDialogState::Single { id } => {
                    self.state.update(cx, |state, _| state.delete_item(id));
                    self.sync_items_from_state(cx);
                }
                ConfirmDialogState::Batch { .. } => {
                    self.state.update(cx, |state, _| state.batch_delete());
                    self.sync_items_from_state(cx);
                }
                ConfirmDialogState::Transfer { hash } => {
                    self.state
                        .update(cx, |state, _| state.delete_transfer_entry(&hash));
                }
                ConfirmDialogState::TransferBatch { hashes } => {
                    self.state
                        .update(cx, |state, _| state.delete_transfer_entries(&hashes));
                }
            }
        }
        cx.notify();
    }

    fn show_transfer_batch_delete_confirm(&mut self, cx: &mut Context<Self>) {
        let hashes = self.selected_transfer_hashes();
        if hashes.is_empty() {
            return;
        }
        self.request_delete(ConfirmDialogState::TransferBatch { hashes }, cx);
    }

    /// Delete selected item(s), asking for confirmation when enabled.
    pub(crate) fn action_delete(&mut self, cx: &mut Context<Self>) {
        let transfer_hashes = self.selected_transfer_hashes();
        let target =
            if !transfer_hashes.is_empty() && transfer_hashes.len() == self.selected_ids.len() {
                if transfer_hashes.len() == 1 {
                    Some(ConfirmDialogState::Transfer {
                        hash: transfer_hashes[0].clone(),
                    })
                } else {
                    Some(ConfirmDialogState::TransferBatch {
                        hashes: transfer_hashes,
                    })
                }
            } else if self.selected_count > 1 {
                let count = self.selected_ids.len();
                Some(ConfirmDialogState::Batch { count })
            } else if let Some(idx) = self.selected_index {
                self.items
                    .get(idx)
                    .map(|item| ConfirmDialogState::Single { id: item.id })
            } else {
                None
            };
        if let Some(target) = target {
            self.request_delete(target, cx);
        }
    }

    /// Reduce multi-selection to single selection, keeping only the first selected item.
    /// Returns true if the selection was reduced, false if it was already single/none.
    pub fn reduce_to_single_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selected_count <= 1 {
            return false;
        }
        let first_id = self.selected_ids[0];
        if let Some(idx) = self.items.iter().position(|item| item.id == first_id) {
            self.selected_ids.clear();
            self.selected_ids.push(first_id);
            self.selected_index = Some(idx);
            self.anchor_index = Some(idx);
            self.selected_count = 1;
            self.modified_double_click_candidate = None;
            self.state.update(cx, |state, _cx| {
                state.select_single(first_id);
            });
            cx.notify();
            return true;
        }
        false
    }

    /// Handle ESC key: dismiss panels/editing → reduce multi-select → signal close.
    /// Returns `true` if the event was consumed (panels dismissed or selection reduced),
    /// `false` if the window should close.
    fn handle_escape_inner(
        &mut self,
        mark_inline_bubble_guard: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.escape_consumed_inline {
            self.escape_consumed_inline = false;
            return true;
        }
        if self.recording_hotkey_id > 0 {
            self.cancel_hotkey_recording(cx);
            self.escape_consumed_inline = mark_inline_bubble_guard;
            return true;
        }
        if self.preview_panel.read(cx).is_visible() {
            self.hide_preview_panel(cx);
            self.escape_consumed_inline = mark_inline_bubble_guard;
            return true;
        }
        if self.has_any_panel_or_editing() {
            self.dismiss_all_panels(cx);
            self.editing_note_id = -1;
            self.confirm_dialog = None;
            self.escape_consumed_inline = mark_inline_bubble_guard;
            cx.notify();
            return true;
        }
        self.reduce_to_single_selection(cx)
    }

    pub fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool {
        self.handle_escape_inner(true, cx)
    }

    pub fn handle_escape_from_root(&mut self, cx: &mut Context<Self>) -> bool {
        self.handle_escape_inner(false, cx)
    }

    // --- Context menu state accessors ---

    pub fn context_menu_visible(&self) -> bool {
        self.context_menu_visible
    }

    pub fn context_menu_is_batch(&self) -> bool {
        self.context_menu_is_batch
    }

    /// 当前菜单是否由卡片工具条按钮弹出，以及是哪一张。
    pub fn context_menu_card_menu(&self) -> Option<CardMenu> {
        self.context_menu_card_menu
    }

    /// 卡片工具条按钮：在点击位置弹出该按钮自己的小菜单。
    pub fn open_card_menu(
        &mut self,
        menu: CardMenu,
        item_id: i64,
        position: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 与悬浮工具条其他动作一致：只认同一次渲染里的悬停项，
        // 避免回收复用的行把菜单开到别的条目上。
        if self
            .hovered_index
            .and_then(|index| self.items.get(index))
            .is_none_or(|item| item.id != item_id)
        {
            return;
        }
        let Some(item) = self
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(|item| item.as_ref().clone())
        else {
            return;
        };
        self.context_menu_visible = true;
        self.context_menu_index = 0;
        self.context_menu_is_batch = false;
        self.context_menu_card_menu = Some(menu);
        self.context_menu_x = f32::from(position.x);
        self.context_menu_y = f32::from(position.y);
        self.context_menu_item = Some(item);
        cx.notify();
    }

    pub fn context_menu_is_transfer_batch(&self) -> bool {
        self.context_menu_is_batch
            && !self.selected_ids.is_empty()
            && self.selected_transfer_hashes().len() == self.selected_ids.len()
    }

    pub fn can_merge_selected_items(&self, cx: &App) -> bool {
        self.state.read(cx).can_merge_selected_items()
    }

    pub fn context_menu_position(&self) -> (f32, f32) {
        (self.context_menu_x, self.context_menu_y)
    }

    pub fn context_menu_index(&self) -> usize {
        self.context_menu_index
    }

    /// Selectable action ids of the currently open context menu, in visual order.
    fn context_menu_actions(&self, cx: &App) -> Vec<String> {
        let Some(item) = self.context_menu_item.as_ref() else {
            return Vec::new();
        };
        let menu = if let Some(card_menu) = self.context_menu_card_menu {
            match card_menu {
                CardMenu::More => ContextMenu::for_card_more(Some(item)),
                CardMenu::Clean => ContextMenu::for_clean_paste(),
            }
        } else if self.context_menu_is_transfer_batch() {
            ContextMenu::for_transfer_batch()
        } else if self.context_menu_is_batch {
            ContextMenu::for_batch(self.selected_count, self.can_merge_selected_items(cx))
        } else {
            let mut ctx = MenuItemContext::from_item(item);
            ctx.transfer_enabled = self.state.read(cx).transfer_available();
            ContextMenu::for_item(&ctx)
        };
        menu.action_ids()
    }

    pub fn context_menu_item(&self) -> Option<&ClipboardItem> {
        self.context_menu_item.as_ref()
    }

    pub fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) {
        self.context_menu_visible = false;
        self.context_menu_index = 0;
        self.context_menu_item = None;
        self.context_menu_is_batch = false;
        self.context_menu_card_menu = None;
        self.hovered_index = None;
        cx.notify();
    }

    /// Dismiss all floating panels (context menu, tag picker).
    pub fn dismiss_all_panels(&mut self, cx: &mut Context<Self>) {
        self.hide_preview_panel(cx);
        self.context_menu_visible = false;
        self.context_menu_index = 0;
        self.context_menu_item = None;
        self.context_menu_is_batch = false;
        self.context_menu_card_menu = None;
        self.hovered_index = None;
        self.tag_picker_visible = false;
        self.tag_picker_item_id = -1;
        cx.notify();
    }

    /// Check whether any floating panel or inline editing is active.
    /// When true, Enter key should NOT trigger paste.
    pub(crate) fn has_any_panel_or_editing(&self) -> bool {
        self.context_menu_visible
            || self.tag_picker_visible
            || self.confirm_dialog.is_some()
            || self.editing_note_id > 0
            || self.recording_hotkey_id > 0
    }

    pub fn tag_picker_visible(&self) -> bool {
        self.tag_picker_visible
    }

    pub fn tag_picker_position(&self) -> (f32, f32) {
        (self.tag_picker_x, self.tag_picker_y)
    }

    pub fn tag_picker_is_batch(&self) -> bool {
        self.tag_picker_is_batch
    }

    pub fn tag_create_input(&self) -> &Entity<InputState> {
        &self.tag_create_input
    }

    pub fn tag_picker_scroll(&self) -> &DragAutoScroll {
        &self.tag_picker_scroll
    }

    pub fn hide_tag_picker(&mut self, cx: &mut Context<Self>) {
        self.tag_picker_visible = false;
        self.tag_picker_item_id = -1;
        cx.notify();
    }

    fn show_context_menu_tag_picker(&mut self, cx: &mut Context<Self>) {
        let item_id = self.context_menu_item.as_ref().map_or(-1, |item| item.id);
        self.open_tag_picker(self.context_menu_is_batch, item_id, self.context_menu_y, cx);
    }

    fn show_hover_tag_picker(&mut self, is_batch: bool, cx: &mut Context<Self>) {
        let item_id = if is_batch {
            -1
        } else {
            let Some(index) = self.hovered_index else {
                return;
            };
            self.items.get(index).map_or(-1, |item| item.id)
        };
        if !is_batch && item_id <= 0 {
            return;
        }

        self.open_tag_picker(is_batch, item_id, self.pointer_tag_picker_y(), cx);
    }

    pub fn tag_picker_rows(
        &self,
        cx: &mut Context<Self>,
    ) -> Vec<(clippi_core::core::types::TagInfo, TagState)> {
        let app_state = self.state.read(cx);
        app_state
            .tags
            .iter()
            .map(|tag| {
                let state = if self.tag_picker_is_batch {
                    let selected_items: Vec<&ClipboardItem> = self
                        .items
                        .iter()
                        .filter(|item| self.selected_ids.contains(&item.id))
                        .map(|item| item.as_ref())
                        .collect();
                    let selected_len = selected_items.len();
                    let tagged_count = selected_items
                        .iter()
                        .filter(|item| item.tags.iter().any(|item_tag| item_tag.id == tag.id))
                        .count();
                    if selected_len > 0 && tagged_count == selected_len {
                        TagState::All
                    } else if tagged_count > 0 {
                        TagState::Partial
                    } else {
                        TagState::None
                    }
                } else {
                    self.items
                        .iter()
                        .find(|item| item.id == self.tag_picker_item_id)
                        .filter(|item| item.tags.iter().any(|item_tag| item_tag.id == tag.id))
                        .map_or(TagState::None, |_| TagState::All)
                };
                (tag.clone(), state)
            })
            .collect()
    }

    pub fn toggle_picker_tag(&mut self, tag_id: i64, state: TagState, cx: &mut Context<Self>) {
        let target_id = self.tag_picker_item_id;
        if self.tag_picker_is_batch {
            let ids = self.selected_ids.clone();
            if state == TagState::None {
                self.state
                    .update(cx, |s, _cx| s.batch_add_tag(&ids, tag_id));
            } else {
                self.state
                    .update(cx, |s, _cx| s.batch_remove_tag(&ids, tag_id));
            }
        } else if target_id > 0 {
            self.state
                .update(cx, |s, _cx| s.toggle_item_tag(target_id, tag_id));
        }
        self.sync_items_from_state(cx);
    }

    pub fn create_tag_from_picker(&mut self, name: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, _cx| s.create_tag(name));
        self.sync_items_from_state(cx);
    }

    pub fn clear_picker_tags(&mut self, cx: &mut Context<Self>) {
        let target_id = self.tag_picker_item_id;
        if self.tag_picker_is_batch {
            let ids = self.selected_ids.clone();
            self.state.update(cx, |s, _cx| s.clear_tags_for_items(&ids));
            self.hide_tag_picker(cx);
        } else if target_id > 0 {
            self.state.update(cx, |s, _cx| s.clear_item_tags(target_id));
        }
        self.sync_items_from_state(cx);
    }

    /// Keep an affected item selected and visible when an operation explicitly
    /// needs to relocate it. Tag and hotkey metadata updates do not use this
    /// helper because they must preserve the current scroll offset.
    pub(crate) fn scroll_to_item_if_visible(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if item_id <= 0 {
            return;
        }
        if let Some(new_index) = self.items.iter().position(|item| item.id == item_id) {
            self.select_index_without_scroll(new_index, cx);
            self.scroll_to_row(new_index, ScrollStrategy::Top);
        }
    }

    fn inline_locked_item_id(&self) -> Option<i64> {
        if self.editing_note_id > 0 {
            Some(self.editing_note_id)
        } else if self.recording_hotkey_id > 0 {
            Some(self.recording_hotkey_id)
        } else {
            None
        }
    }

    fn lock_selection_to_item(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let Some(index) = self.items.iter().position(|item| item.id == item_id) else {
            return;
        };
        self.selected_ids.clear();
        self.selected_ids.push(item_id);
        self.selected_index = Some(index);
        self.anchor_index = Some(index);
        self.selected_count = 1;
        self.modified_double_click_candidate = None;
        self.hovered_index = None;
        self.toolbar_bounds.set(None);
        self.state.update(cx, |state, _cx| {
            state.select_single(item_id);
        });
    }

    /// Start editing the note for an item.
    /// `initial_text` — from item.note (hover toolbar) or "" (context menu).
    fn start_note_edit(
        &mut self,
        id: i64,
        initial_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_note_id = id;
        self.lock_selection_to_item(id, cx);
        let text = SharedString::from(initial_text.to_string());
        self.note_input.update(cx, move |input, cx| {
            input.set_value(text, window, cx);
            // --- Auto-focus so user can type immediately ---
            input.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }

    /// Start recording a custom hotkey for the given item.
    fn start_hotkey_recording(&mut self, id: i64, _window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu_visible = false;
        self.context_menu_index = 0;
        self.context_menu_item = None;
        self.tag_picker_visible = false;
        self.tag_picker_item_id = -1;
        self.confirm_dialog = None;
        self.hovered_index = None;
        let format = self
            .items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.custom_hotkey_format.clone())
            .filter(|format| !format.is_empty())
            .unwrap_or_else(|| {
                serde_json::to_string(&HotkeyPasteFormat::Default).unwrap_or_default()
            });
        self.recording_hotkey_format = format.clone();
        self.window_manager.update(cx, |wm, cx| {
            wm.start_item_hotkey_recording(id, format, cx);
        });
        self.recording_hotkey_id = id;
        self.lock_selection_to_item(id, cx);
        cx.notify();
    }

    /// Cancel hotkey recording and restore normal card view.
    fn cancel_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        self.window_manager
            .update(cx, |wm, cx| wm.cancel_custom_recording(cx));
        self.recording_hotkey_id = -1;
        self.recording_hotkey_format.clear();
        self.escape_consumed_inline = true;
        self.hovered_index = None;
        cx.notify();
    }

    fn confirm_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).pending_single_hotkey.is_some()
            && self
                .window_manager
                .update(cx, |wm, cx| wm.confirm_pending_single_hotkey(cx))
        {
            cx.notify();
            return;
        }
        self.window_manager
            .update(cx, |wm, cx| wm.cancel_custom_recording(cx));
        self.recording_hotkey_id = -1;
        self.recording_hotkey_format.clear();
        self.escape_consumed_inline = true;
        self.hovered_index = None;
        cx.notify();
    }

    fn update_recording_hotkey_format(
        &mut self,
        format: HotkeyPasteFormat,
        cx: &mut Context<Self>,
    ) {
        if self.recording_hotkey_id <= 0 {
            return;
        }
        let serialized = serde_json::to_string(&format).unwrap_or_default();
        self.recording_hotkey_format = serialized.clone();
        self.window_manager.update(cx, |wm, _cx| {
            wm.update_recording_item_hotkey_format(serialized);
        });
        cx.notify();
    }

    /// Called by card when user triggers commit/cancel in the recording UI.
    pub(crate) fn finish_hotkey_recording_ui(&mut self, cx: &mut Context<Self>) {
        self.recording_hotkey_id = -1;
        self.recording_hotkey_format.clear();
        self.hovered_index = None;
        cx.notify();
    }

    /// Commit the current note edit to DB and exit edit mode.
    fn commit_note_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_note_id > 0 {
            let id = self.editing_note_id;
            let text = self.note_input.read(cx).value().to_string();
            // --- Persist to DB + update AppState.items (single source of truth) ---
            let note_text = text.clone();
            self.state.update(cx, move |state, _cx| {
                state.update_note(id, &note_text);
            });
            // --- Re-sync from AppState to also recompute card heights ---
            // --- (note change may switch card between min-height and auto-height) ---
            self.sync_items_from_state(cx);
        }
        self.editing_note_id = -1;
        self.hovered_index = None;
        // --- Return focus to the list so keyboard navigation continues to work ---
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn hide_context_menu(&mut self, cx: &mut Context<Self>) {
        self.context_menu_visible = false;
        self.context_menu_index = 0;
        self.context_menu_item = None;
        self.context_menu_card_menu = None;
        cx.notify();
    }

    /// Get the current confirmation dialog state, if any.
    pub fn confirm_dialog_state(&self) -> Option<&ConfirmDialogState> {
        self.confirm_dialog.as_ref()
    }

    /// Dismiss the active confirmation dialog.
    pub fn dismiss_confirm_dialog(&mut self, cx: &mut Context<Self>) {
        self.confirm_dialog = None;
        cx.notify();
    }

    /// 「清理后粘贴」：把菜单项里的变换 id 交给状态层执行。
    fn clean_paste(&mut self, item_id: i64, transform_id: &str, cx: &mut Context<Self>) {
        let Some(transform) =
            clippi_core::core::text_transform::TextTransform::from_id(transform_id)
        else {
            log::warn!("clean_paste: unknown transform {transform_id:?}");
            return;
        };
        self.state
            .update(cx, |s, _cx| s.paste_item_transformed(item_id, transform));
        self.sync_items_from_state_for_usage(cx);
    }

    /// Ctrl/Cmd+Shift+Enter：复用上次的清理变换，直接粘贴选中的条目。
    pub(crate) fn action_clean_paste_last(&mut self, cx: &mut Context<Self>) {
        if self.guard_panels_before_paste(cx) {
            return;
        }
        // 单选之外（多选、无选中）不响应：清理只针对一条文本。
        let Some(item) = self
            .single_selected_id()
            .and_then(|id| self.items.iter().find(|item| item.id == id))
        else {
            return;
        };
        let item_id = item.id;
        let transform = self.state.read(cx).settings.last_clean_paste_transform();
        self.state
            .update(cx, |s, _cx| s.paste_item_transformed(item_id, transform));
        self.sync_items_from_state_for_usage(cx);
    }

    pub(crate) fn handle_menu_action(
        &mut self,
        action: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_preview_panel(cx);
        let plain = self.state.read(cx).settings.copy_as_plain_text;
        if let Some(transform_id) = action.strip_prefix("clean_paste:") {
            if let Some(ref item) = self.context_menu_item {
                let item_id = item.id;
                self.clean_paste(item_id, transform_id, cx);
            }
            self.hide_context_menu(cx);
            return;
        }
        match action {
            "copy" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.copy_item(item_id, plain));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "preview" => {
                if let Some(ref item) = self.context_menu_item {
                    cx.emit(ClipboardListEvent::OpenPreview(item.id));
                }
            }
            "paste" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_item(item_id, plain));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_stack_push" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _| {
                        s.paste_stack_push(id);
                    });
                }
            }
            "paste_stack_remove" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _| {
                        s.paste_stack_remove(id);
                    });
                }
            }
            "paste_stack_up" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _| {
                        s.paste_stack_move(id, -1);
                    });
                }
            }
            "paste_stack_down" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _| {
                        s.paste_stack_move(id, 1);
                    });
                }
            }
            "paste_stack_next" => {
                self.state.update(cx, |s, _| {
                    s.paste_stack_paste_next();
                });
            }
            "paste_stack_undo" => {
                self.state.update(cx, |s, _| {
                    s.paste_stack_undo();
                });
            }
            "paste_rich" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_item_rich(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_plain" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_item_plain(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_as_html" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state
                        .update(cx, |s, _cx| s.paste_item_as_html(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_as_rtf" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_item_as_rtf(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_as_rgb" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_as_rgb(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_as_hex" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_as_hex(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "batch_paste" => {
                let ids = self.selected_ids.clone();
                self.state.update(cx, |s, _cx| s.batch_paste(&ids, plain));
                self.sync_items_from_state_for_usage(cx);
            }
            "merge_selected" => {
                let new_id = self.state.update(cx, |s, _cx| s.merge_selected_items());
                self.sync_items_from_state(cx);
                if let Some(id) = new_id {
                    self.scroll_to_item_if_visible(id, cx);
                }
            }
            "edit_note" => {
                if let Some(ref item) = self.context_menu_item {
                    self.start_note_edit(item.id, &item.note.clone(), _window, cx);
                }
            }
            "set_hotkey" => {
                if let Some(ref item) = self.context_menu_item {
                    self.start_hotkey_recording(item.id, _window, cx);
                }
            }
            "remove_hotkey" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.clear_item_hotkey(id));
                    self.window_manager.update(cx, |wm, _cx| {
                        wm.unregister_item_hotkey_if_set(id);
                    });
                    self.sync_items_from_state(cx);
                }
            }
            "toggle_favorite" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.toggle_favorite(id));
                    self.sync_items_from_state(cx);
                    self.reselect_toggled_item_if_favorites_first(id, cx);
                }
            }
            "delete" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.hide_context_menu(cx);
                    self.request_delete(ConfirmDialogState::Single { id }, cx);
                    return; // Don't call hide_context_menu again at end
                }
            }
            "toggle_pin" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.toggle_pinned(id));
                    self.sync_items_from_state(cx);
                }
            }
            "batch_favorite" => {
                self.state.update(cx, |s, _cx| s.batch_toggle_favorite());
                self.sync_items_from_state(cx);
                self.select_and_scroll_to_top_if_favorites_first(cx);
            }
            "batch_pin" => {
                self.state.update(cx, |s, _cx| s.batch_toggle_pinned());
                self.sync_items_from_state(cx);
            }
            "batch_delete" => {
                let count = self.selected_ids.len();
                self.request_delete(ConfirmDialogState::Batch { count }, cx);
            }
            "batch_delete_transfer" => {
                self.show_transfer_batch_delete_confirm(cx);
            }
            "open_image" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state
                        .update(cx, |s, _cx| s.open_original_image(item_id));
                }
            }
            "paste_image_path" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_image_path(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_file_path" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_file_path(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "upload_to_transfer" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state
                        .update(cx, |s, _cx| s.upload_to_transfer_station(item_id));
                    self.sync_items_from_state(cx);
                }
            }
            "download_transfer" => {
                if let Some(ref item) = self.context_menu_item {
                    let fd = clippi_core::core::types::FileData::from_json(&item.file_data);
                    let hash = fd.remote_hash.clone();
                    self.state
                        .update(cx, |s, _cx| s.download_transfer_entry(&hash));
                    self.sync_items_from_state(cx);
                }
            }
            "delete_transfer" => {
                if let Some(ref item) = self.context_menu_item {
                    let fd = clippi_core::core::types::FileData::from_json(&item.file_data);
                    self.request_delete(
                        ConfirmDialogState::Transfer {
                            hash: fd.remote_hash,
                        },
                        cx,
                    );
                }
            }
            "toggle_transfer_pin" => {
                if let Some(ref item) = self.context_menu_item {
                    let fd = clippi_core::core::types::FileData::from_json(&item.file_data);
                    let is_pinned = item.tags.iter().any(|tag| {
                        tag.uid == clippi_core::core::transfer_types::TRANSFER_STATUS_PINNED_UID
                    });
                    self.state.update(cx, |s, _cx| {
                        s.set_transfer_entry_pinned(&fd.remote_hash, !is_pinned);
                    });
                    self.sync_items_from_state(cx);
                }
            }
            "open_transfer_location" => {
                if let Some(ref item) = self.context_menu_item {
                    let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                    if let Some(file) = file_data.files.first() {
                        let path = file.path.clone();
                        self.state
                            .update(cx, |state, _cx| state.open_transfer_location(&path));
                    }
                }
            }
            "paste_image_bitmap" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state
                        .update(cx, |s, _cx| s.paste_image_as_bitmap(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "paste_ocr" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.paste_ocr(item_id));
                    self.sync_items_from_state_for_usage(cx);
                }
            }
            "extract_links" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _| s.extract_item_links(id));
                    self.sync_items_from_state(cx);
                }
            }
            "qr_detect" => {
                if let Some(ref item) = self.context_menu_item {
                    let item_id = item.id;
                    self.state.update(cx, |s, _cx| s.qr_detect(item_id));
                    self.sync_items_from_state(cx);
                }
            }
            "show_tag_picker" => {
                self.show_context_menu_tag_picker(cx);
            }
            // --- Edit panel migration is tracked separately. ---
            "edit" => {
                if let Some(ref item) = self.context_menu_item {
                    cx.emit(ClipboardListEvent::OpenEdit(item.id));
                }
            }
            "open_location" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.open_item_location(id));
                }
            }
            "open_text" => {
                if let Some(ref item) = self.context_menu_item {
                    let id = item.id;
                    self.state.update(cx, |s, _cx| s.open_item_in_editor(id));
                }
            }
            _ => {}
        }
        self.hide_context_menu(cx);
    }

    fn handle_toolbar_action(
        &mut self,
        item_id: i64,
        action: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_pointer_hover(_window, cx);
        // Bind the action to the rendered item's ID. A recycled row or a late
        // click must never act on whichever item now occupies the old index.
        if self
            .hovered_index
            .and_then(|index| self.items.get(index))
            .is_none_or(|item| item.id != item_id)
        {
            return;
        }
        if !action.starts_with("batch_") && action != "merge_selected" {
            let Some(index) = self.hovered_index else {
                return;
            };
            if self.items.get(index).is_none() {
                return;
            }
            self.select_index_without_scroll(index, cx);
        }
        self.hide_preview_panel(cx);

        let plain = self.state.read(cx).settings.copy_as_plain_text;
        match action {
            "preview" => {
                cx.emit(ClipboardListEvent::OpenPreview(item_id));
            }
            "extract_links" => {
                self.state.update(cx, |s, _| s.extract_item_links(item_id));
                self.sync_items_from_state(cx);
            }

            "download_transfer" => {
                if let Some(item) = self.hovered_index.and_then(|index| self.items.get(index)) {
                    let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                    let hash = file_data.remote_hash;
                    self.state
                        .update(cx, |state, _cx| state.download_transfer_entry(&hash));
                    self.sync_items_from_state(cx);
                }
            }
            "delete_transfer" => {
                if let Some(item) = self.hovered_index.and_then(|index| self.items.get(index)) {
                    let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                    self.request_delete(
                        ConfirmDialogState::Transfer {
                            hash: file_data.remote_hash,
                        },
                        cx,
                    );
                }
            }
            "open_transfer_location" => {
                if let Some(item) = self.hovered_index.and_then(|index| self.items.get(index)) {
                    let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                    if let Some(file) = file_data.files.first() {
                        let path = file.path.clone();
                        self.state
                            .update(cx, |state, _cx| state.open_transfer_location(&path));
                    }
                }
            }
            "toggle_transfer_pin" => {
                if let Some(item) = self.hovered_index.and_then(|index| self.items.get(index)) {
                    let file_data = clippi_core::core::types::FileData::from_json(&item.file_data);
                    let is_pinned = item.tags.iter().any(|tag| {
                        tag.uid == clippi_core::core::transfer_types::TRANSFER_STATUS_PINNED_UID
                    });
                    self.state.update(cx, |state, _cx| {
                        state.set_transfer_entry_pinned(&file_data.remote_hash, !is_pinned);
                    });
                    self.sync_items_from_state(cx);
                }
            }
            "copy" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        let item_id = item.id;
                        self.state.update(cx, |s, _cx| s.copy_item(item_id, plain));
                        self.sync_items_from_state_for_usage(cx);
                    }
                }
            }
            "paste_plain" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        let item_id = item.id;
                        self.state.update(cx, |s, _cx| s.paste_item_plain(item_id));
                        self.sync_items_from_state_for_usage(cx);
                    }
                }
            }
            // --- Batch toolbar actions ---
            "batch_paste" => {
                let ids = self.selected_ids.clone();
                self.state.update(cx, |s, _cx| s.batch_paste(&ids, plain));
                self.sync_items_from_state_for_usage(cx);
            }
            "merge_selected" => {
                let new_id = self.state.update(cx, |s, _cx| s.merge_selected_items());
                self.sync_items_from_state(cx);
                if let Some(id) = new_id {
                    self.scroll_to_item_if_visible(id, cx);
                }
            }
            "batch_tag" => {
                self.show_hover_tag_picker(true, cx);
            }
            "edit_note" => {
                if let Some(index) = self.hovered_index {
                    let (note_id, note_text) = match self.items.get(index) {
                        Some(item) => (item.id, item.note.clone()),
                        None => return,
                    };
                    // --- Hover toolbar: pre-fill existing note ---
                    self.start_note_edit(note_id, &note_text, _window, cx);
                }
            }
            "show_tag_picker" => {
                self.show_hover_tag_picker(false, cx);
            }
            "toggle_favorite" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        let id = item.id;
                        self.state.update(cx, |s, _cx| s.toggle_favorite(id));
                        self.sync_items_from_state(cx);
                        self.reselect_toggled_item_if_favorites_first(id, cx);
                    }
                }
            }
            "delete" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        let id = item.id;
                        self.request_delete(ConfirmDialogState::Single { id }, cx);
                    }
                }
            }
            "toggle_pin" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        let id = item.id;
                        self.state.update(cx, |s, _cx| s.toggle_pinned(id));
                        self.sync_items_from_state(cx);
                    }
                }
            }
            "batch_favorite" => {
                self.state.update(cx, |s, _cx| s.batch_toggle_favorite());
                self.sync_items_from_state(cx);
                self.select_and_scroll_to_top_if_favorites_first(cx);
            }
            "batch_pin" => {
                self.state.update(cx, |s, _cx| s.batch_toggle_pinned());
                self.sync_items_from_state(cx);
            }
            "batch_delete" => {
                let count = self.selected_ids.len();
                self.request_delete(ConfirmDialogState::Batch { count }, cx);
            }
            "batch_delete_transfer" => {
                self.show_transfer_batch_delete_confirm(cx);
            }
            "paste_image_bitmap" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        // --- Double-check the type even though the toolbar only ---
                        // --- generates this action for image cards.             ---
                        if item.content_type == ContentType::Image {
                            let item_id = item.id;
                            self.state
                                .update(cx, |s, _cx| s.paste_image_as_bitmap(item_id));
                            self.sync_items_from_state_for_usage(cx);
                        }
                    }
                }
            }
            "open_image" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        self.state
                            .update(cx, |s, _cx| s.open_original_image(item.id));
                    }
                }
            }
            "qr_action" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        self.state.update(cx, |s, _cx| s.qr_action(item.id));
                    }
                }
            }
            "open_location" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        self.state
                            .update(cx, |s, _cx| s.open_item_location(item.id));
                    }
                }
            }
            "open_text" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        self.state
                            .update(cx, |s, _cx| s.open_item_in_editor(item.id));
                    }
                }
            }
            // --- Edit panel migration is tracked separately. ---
            "edit" => {
                if let Some(index) = self.hovered_index {
                    if let Some(item) = self.items.get(index) {
                        cx.emit(ClipboardListEvent::OpenEdit(item.id));
                    }
                }
            }
            _ => {}
        }
    }

    fn compute_sizes<T: Borrow<ClipboardItem>>(items: &[T], mode: &str) -> Vec<Size<Pixels>> {
        let heights = resolve_row_heights(&mut HashMap::new(), items, mode);
        sizes_from_heights(&heights)
    }

    /// Drop cached heights that can no longer be valid: a change of height mode
    /// or font scale invalidates all of them, and rows that left the view would
    /// otherwise accumulate for as long as the session lasts.
    fn prepare_height_cache(&mut self) {
        let scale = crate::ui::font::scale();
        if self.height_cache_mode != self.card_height_mode || self.height_cache_scale != scale {
            self.height_cache.clear();
            self.height_cache_mode.clone_from(&self.card_height_mode);
            self.height_cache_scale = scale;
        }
        if self.height_cache.len() > self.items.len().saturating_mul(2).max(512) {
            let live: HashSet<i64> = self.items.iter().map(|item| item.id).collect();
            self.height_cache.retain(|id, _| live.contains(id));
        }
    }
}

/// One card height per item, reusing `cache` entries whose `updated_at` still
/// matches the row.
///
/// Split out of the view so the reuse rule can be tested without a gpui
/// context. `estimate_card_height` is the expensive part: it parses the row's
/// `rich_data` (and `file_data`).
fn resolve_row_heights<T: Borrow<ClipboardItem>>(
    cache: &mut HashMap<i64, (DateTime<Utc>, f32)>,
    items: &[T],
    mode: &str,
) -> Vec<f32> {
    let mut heights = Vec::with_capacity(items.len());
    for item in items {
        let item = item.borrow();
        let height = match cache.get(&item.id) {
            Some((stamp, height)) if *stamp == item.updated_at => *height,
            _ => {
                let height = estimate_card_height(item, mode);
                cache.insert(item.id, (item.updated_at, height));
                height
            }
        };
        heights.push(height);
    }
    heights
}

fn sizes_from_heights(heights: &[f32]) -> Vec<Size<Pixels>> {
    let mut sizes: Vec<_> = heights
        .iter()
        .map(|h| {
            // estimate_card_height is already scaled; scale the inter-row gap
            // too so the whole list zooms proportionally.
            size(px(308.), px(h + sx(CLIPBOARD_ROW_VERTICAL_SPACE)))
        })
        .collect();
    // Append a sentinel spacer so the last real item can scroll fully into view.
    // The render callback's `filter_map` (via `this.items.get(i)`) returns None
    // for this out-of-bounds index, so nothing visible is painted — just empty
    // --- scrollable space. This avoids inflating the last card's visual height ---
    // --- when there are only a few items in the list. ---
    if !sizes.is_empty() {
        sizes.push(size(px(308.), px(sx(CLIPBOARD_BOTTOM_SCROLL_INSET))));
    }
    sizes
}

/// Render the in-memory pending image placeholders using the same image card
/// as persisted items. The `ClipboardItem` is synthesized with a negative id
/// and empty `image_path`, so the card shows a neutral pending placeholder and,
/// once the thumbnail is ready, the thumbnail preview.
fn synthesize_pending_item(p: &PendingImageView, index: usize) -> ClipboardItem {
    let mut item = ClipboardItem::new_image(
        -2 - (index as i64),
        "",
        p.raw_hash,
        p.width,
        p.height,
        Some(&clippi_core::core::types::SourceAppInfo {
            app_name: p.source_name.clone(),
            icon_base64: p.source_icon.clone(),
        }),
    );
    item.meta_type = "pending-image".to_string();
    item
}

/// Cumulative tops of the virtual-list rows, plus the content height.
///
/// `offsets[i]` is the distance from the first row's top to row `i`'s top in
/// content coordinates; the final entry is the bottom of the last row. Rebuilt
/// together with `item_sizes` (see `ClipboardListView::set_item_sizes`), the
/// two must always describe the same rows.
fn row_offsets(sizes: &[Size<Pixels>]) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(sizes.len() + 1);
    let mut top = 0f32;
    for size in sizes {
        offsets.push(top);
        top += f32::from(size.height);
    }
    offsets.push(top);
    offsets
}

/// Virtual-list row geometry for hit tests: the per-row sizes, their prefix
/// sums and how many of them are real rows (the trailing size is the scroll
/// spacer, never hit-testable).
struct RowGeometry<'a> {
    sizes: &'a [Size<Pixels>],
    offsets: &'a [f32],
    item_count: usize,
}

fn pointer_hover_index(
    pointer: Point<Pixels>,
    viewport: Bounds<Pixels>,
    scroll_y: Pixels,
    rows: RowGeometry<'_>,
    previous: Option<usize>,
    toolbar: Option<Bounds<Pixels>>,
) -> Option<usize> {
    if viewport.size.width <= px(0.) || viewport.size.height <= px(0.) {
        return None;
    }
    // Binary-search the prefix sums for the first row reaching into the
    // viewport. Walking from row 0 made every pointer event O(scroll depth),
    // which on a deep list turned each mouse move into a scan of everything
    // above the fold.
    let content_top = -f32::from(scroll_y);
    let mut start = rows
        .offsets
        .partition_point(|&offset| offset <= content_top)
        .saturating_sub(1);
    // The previously hovered row can sit above that first visible row (its
    // toolbar must stay anchored while scrolling), so never skip past it.
    if let Some(previous) = previous {
        start = start.min(previous);
    }
    let mut pointed_row = None;
    let mut previous_card = None;
    // 滚动区铺满面板，卡片左右各让出一段行内边距，右侧再让出滚动条槽位。
    let card_left = viewport.left() + px(CLIPBOARD_ROW_HORIZONTAL_PADDING);
    let card_width = (viewport.size.width
        - px(CLIPBOARD_ROW_HORIZONTAL_PADDING * 2.)
        - px(CLIPBOARD_SCROLLBAR_WIDTH))
    .max(px(0.));
    for (index, (size, &offset)) in rows
        .sizes
        .iter()
        .zip(rows.offsets)
        .enumerate()
        .take(rows.item_count)
        .skip(start)
    {
        let row_top = viewport.top() + scroll_y + px(offset) + px(4.);
        let row_height = (size.height - px(8.)).max(px(0.));
        let row_bottom = row_top + row_height;
        // Only rows that intersect the viewport can hold the pointer; rows
        // before `start` are provably above it and rows past the viewport
        // bottom end the scan instead of walking the whole history.
        let row_in_view = row_bottom > viewport.top() && row_top < viewport.bottom();
        if row_in_view || previous == Some(index) {
            let card = Bounds::new(
                point(card_left, row_top),
                gpui::size(card_width, row_height),
            );
            if previous == Some(index) && row_in_view {
                previous_card = Some(card);
            }
            if row_in_view && viewport.contains(&pointer) && card.contains(&pointer) {
                pointed_row = Some(index);
            }
        }
        if row_top >= viewport.bottom() {
            break;
        }
    }
    // Keep a full-card-width corridor between the card and its tabs. A narrow
    // toolbar-only hit area drops hover when approaching the first tab diagonally.
    if let Some((card, toolbar)) = previous_card.zip(toolbar) {
        let padding = px(sx(6.));
        let top = card.top().min(toolbar.top()) - padding;
        let bottom = card.bottom().max(toolbar.bottom()) + padding;
        // Include the inset beside the last button and the card's outer edge.
        // This is hover retention only; it does not add an input-blocking hitbox.
        let right = viewport.right() + padding;
        let corridor = Bounds::new(
            point(card.left(), top),
            gpui::size(right - card.left(), bottom - top),
        );
        if corridor.contains(&pointer) {
            return previous;
        }
    }
    pointed_row
}

impl Render for ClipboardListView {
    #[allow(refining_impl_trait_reachable)]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.refresh_pointer_hover(window, cx);
        // 语言切换时刷新 InputState placeholder
        let current = clippi_core::core::i18n::lang_version();
        if self.last_lang_version != current {
            self.last_lang_version = current;
            self.note_input.update(cx, |state, cx| {
                state.set_placeholder(I18nKey::ListNotePlaceholder.text(), window, cx);
            });
            self.tag_create_input.update(cx, |state, cx| {
                state.set_placeholder(I18nKey::TagCreatePlaceholder.text(), window, cx);
            });
        }

        let item_sizes = self.item_sizes.clone();
        let items_count = self.item_sizes.len();
        let view = cx.entity();
        let focus_handle = self.focus_handle.clone();
        let p = Palette::current(cx);
        let bg = p.background;

        let empty_state = items_count == 0;
        let load_error = self.state.read(cx).load_error.clone();

        // --- Empty state — render a lightweight static placeholder, completely ---
        // --- avoiding the virtual list subtree so GPUI releases its element cache. ---
        if empty_state {
            // An empty list has three very different causes: nothing has been
            // copied yet, a filter/search narrowed the result to nothing, or
            // the query failed. Each now gets its own icon, copy, and action.
            let filters_active = self.state.read(cx).filters.has_active_filters();
            let empty_view = cx.entity();
            let body = match load_error {
                Some(error) => {
                    let retry_view = empty_view.clone();
                    widgets::empty_state(&p, "InfoIcon", I18nKey::ListLoadFailed.text(), &error)
                        .child(
                            widgets::btn_small(
                                &p,
                                "clippi-list-load-retry",
                                I18nKey::ListLoadFailedRetry.text(),
                                None,
                                widgets::Tone::Accent,
                            )
                            .on_click(move |_, _window, cx| {
                                retry_view.update(cx, |this, cx| {
                                    this.state.update(cx, |state, _| state.reload_items());
                                    this.sync_items_from_state(cx);
                                    cx.notify();
                                });
                            }),
                        )
                        .into_any_element()
                }
                None if filters_active => widgets::empty_state(
                    &p,
                    "SearchIcon",
                    I18nKey::QuickNoMatches.text(),
                    I18nKey::ListNoMatchesHint.text(),
                )
                .child(
                    widgets::btn_small(
                        &p,
                        "clippi-list-clear-filters",
                        I18nKey::ListClearFilters.text(),
                        Some("CloseIcon"),
                        widgets::Tone::Plain,
                    )
                    .on_click(move |_, _window, cx| {
                        empty_view.update(cx, |this, cx| {
                            this.state.update(cx, |state, _| state.clear_all_filters());
                            this.sync_items_from_state(cx);
                            cx.emit(ClipboardListEvent::ClearFilters);
                            cx.notify();
                        });
                    }),
                )
                .into_any_element(),
                None => widgets::empty_state(
                    &p,
                    "PasteIcon",
                    I18nKey::ListNoItems.text(),
                    I18nKey::ListEmptyHint.text(),
                )
                .child(
                    widgets::btn_small(
                        &p,
                        "clippi-list-open-settings",
                        I18nKey::SettingsTitle.text(),
                        Some("SettingsIcon"),
                        widgets::Tone::Accent,
                    )
                    .on_click(move |_, _window, cx| {
                        empty_view.update(cx, |_this, cx| {
                            cx.emit(ClipboardListEvent::OpenSettings);
                        });
                    }),
                )
                .into_any_element(),
            };
            return div()
                // Keep the focused list in the dispatch tree so root-level
                // shortcuts and modifier releases still work with no results.
                .id("clippi-clipboard-empty")
                .role(Role::List)
                .tab_stop(true)
                .track_focus(&focus_handle)
                .flex_1()
                .h_full()
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(px(8.))
                .pt(px(4.))
                .pb(px(8.))
                .rounded_b(px(12.))
                .bg(bg)
                .child(body)
                .into_any_element();
        }

        // --- Normal state — virtual scrolling list ---
        let list_entity = view.clone();
        let image_cache = self.image_cache.clone();

        let hover_view = cx.entity().downgrade();
        let hover_events_view = hover_view.clone();
        div()
            .id("clippi-clipboard-list-root")
            .relative()
            .flex_1()
            .overflow_hidden()
            .role(Role::List)
            .tab_stop(true)
            .track_focus(&focus_handle)
            // A click on the list (card, scrollbar, empty area) retires the
            // flyout; clicks inside the flyout never reach this handler.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.hide_preview_panel(cx)),
            )
            .on_key_down(
                window.listener_for(&view, |this, event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    let ctrl = primary_modifier_pressed(event.keystroke.modifiers);
                    let shift = event.keystroke.modifiers.shift;

                    if this.context_menu_visible {
                        let actions = this.context_menu_actions(cx);
                        if !actions.is_empty() {
                            let len = actions.len();
                            let index = this.context_menu_index.min(len - 1);
                            match key {
                                "escape" => {
                                    this.hide_context_menu(cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "up" => {
                                    this.context_menu_index =
                                        if index == 0 { len - 1 } else { index - 1 };
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "down" => {
                                    this.context_menu_index = (index + 1) % len;
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "home" => {
                                    this.context_menu_index = 0;
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "end" => {
                                    this.context_menu_index = len - 1;
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                "enter" => {
                                    let action = actions[index].clone();
                                    this.handle_menu_action(&action, window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                _ => {}
                            }
                        }
                    }

                    if this.recording_hotkey_id > 0 {
                        match key {
                            "escape" => {
                                this.cancel_hotkey_recording(cx);
                                cx.stop_propagation();
                                return;
                            }
                            "enter" => {
                                this.confirm_hotkey_recording(cx);
                                cx.stop_propagation();
                                return;
                            }
                            "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                                cx.stop_propagation();
                                return;
                            }
                            _ => {}
                        }
                    }

                    if ctrl && shift && matches!(key, "up" | "down") {
                        let delta = if key == "up" { -1 } else { 1 };
                        if let Some(id) = this
                            .selected_index
                            .and_then(|index| this.items.get(index).map(|item| item.id))
                        {
                            this.state.update(cx, |state, _| {
                                state.paste_stack_move(id, delta);
                            });
                        }
                        cx.stop_propagation();
                        return;
                    }

                    // Any real key press retires the hover flyout; Esc below
                    // closes it through the shared escape chain instead.
                    if key != "escape" && this.preview_panel.read(cx).is_visible() {
                        this.hide_preview_panel(cx);
                    }

                    // --- Ctrl+Key shortcuts ---
                    if ctrl {
                        match key {
                            "p" if !this.has_any_panel_or_editing() => {
                                // Ctrl/Cmd+P — open the standalone preview.
                                if let Some(idx) = this.selected_index {
                                    if let Some(item) = this.items.get(idx) {
                                        cx.emit(ClipboardListEvent::OpenPreview(item.id));
                                    }
                                }
                                cx.stop_propagation();
                            }
                            "f" => {
                                // Ctrl+F / Cmd+F — focus search bar (always works)
                                if let Some(ref search_bar) = this.search_bar {
                                    search_bar.update(cx, |bar, cx| {
                                        bar.focus(window, cx);
                                    });
                                }
                                cx.stop_propagation();
                            }
                            "enter" if !shift => {
                                // Ctrl/Cmd+Enter — bitmap paste for a single selected
                                // image, default paste otherwise. The floating-panel
                                // guard lives inside the action method.
                                this.action_paste_bitmap_or_default(cx);
                                cx.stop_propagation();
                            }
                            "enter" if !this.has_any_panel_or_editing() => {
                                // Ctrl/Cmd+Shift+Enter — 清理后粘贴，复用上次的变换。
                                this.action_clean_paste_last(cx);
                                cx.stop_propagation();
                            }
                            "d" if !this.has_any_panel_or_editing() => {
                                // Ctrl+D — toggle favorite
                                this.action_toggle_favorite(cx);
                                cx.stop_propagation();
                            }
                            "a" if !this.has_any_panel_or_editing() => {
                                // Ctrl+A / Cmd+A — select all visible items
                                this.select_all_visible(cx);
                                cx.stop_propagation();
                            }
                            "e" if !this.has_any_panel_or_editing() => {
                                // Ctrl+E — open edit panel
                                this.action_edit(cx);
                                cx.stop_propagation();
                            }
                            "c" if !this.has_any_panel_or_editing() => {
                                // Ctrl+C — copy selected item to clipboard
                                if let Some(idx) = this.selected_index {
                                    if let Some(item) = this.items.get(idx) {
                                        let id = item.id;
                                        let plain = this.state.read(cx).settings.copy_as_plain_text;
                                        this.state.update(cx, |s, _cx| s.copy_item(id, plain));
                                        this.sync_items_from_state_for_usage(cx);
                                    }
                                }
                                cx.stop_propagation();
                            }
                            "t" if !this.has_any_panel_or_editing() => {
                                // Ctrl+T — show tag picker
                                this.action_show_tag_picker(cx);
                                cx.stop_propagation();
                            }
                            _ => {}
                        }
                        return;
                    }

                    // --- Shift+Enter — paste as plain text ---
                    if shift && key == "enter" {
                        // Floating-panel guard handled by `action_paste`.
                        this.action_paste(true, cx);
                        cx.stop_propagation();
                        return;
                    }

                    // --- Modifier-free keys ---
                    match key {
                        "up" => {
                            this.wheel_scroll.cancel();
                            this.dismiss_all_panels(cx);
                            this.select_previous(ScrollStrategy::Top, cx);
                            cx.stop_propagation();
                        }
                        "down" => {
                            this.wheel_scroll.cancel();
                            this.dismiss_all_panels(cx);
                            this.select_next(ScrollStrategy::Bottom, cx);
                            cx.stop_propagation();
                        }
                        "enter" => {
                            // Paste with the plain-text setting; floating panels
                            // are dismissed instead by `action_paste`.
                            let plain = this.state.read(cx).settings.copy_as_plain_text;
                            this.action_paste(plain, cx);
                            cx.stop_propagation();
                        }
                        "space" if !this.has_any_panel_or_editing() => {
                            // Space — smart open based on item type
                            if let Some(idx) = this.selected_index {
                                if let Some(item) = this.items.get(idx) {
                                    let item_id = item.id;
                                    if item.content_type == ContentType::Image {
                                        this.state.update(cx, |s, _cx| s.open_original_image(item_id));
                                    } else if item.meta_type == "link"
                                        || item.meta_type == "path"
                                        || item.content_type == ContentType::File
                                    {
                                        this.state.update(cx, |s, _cx| s.open_item_location(item_id));
                                    } else if item.meta_type != "secret" {
                                        // Plain/rich text (link, path and file are
                                        // handled above) opens in the system editor.
                                        this.state
                                            .update(cx, |s, _cx| s.open_item_in_editor(item_id));
                                    }
                                }
                            }
                            cx.stop_propagation();
                        }
                        "f2" if !this.has_any_panel_or_editing() => {
                            // F2 — add/edit note for selected item
                            this.action_edit_note(window, cx);
                            cx.stop_propagation();
                        }
                        "delete" | "backspace" if !this.has_any_panel_or_editing() => {
                            // Delete — remove selected item(s)
                            this.action_delete(cx);
                            cx.stop_propagation();
                        }
                        "escape" => {
                            // Escape — dismiss panels → reduce multi-select → hide window
                            if !this.handle_escape(cx) {
                                cx.emit(ClipboardListEvent::RequestHide);
                            }
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }),
            )
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_b(px(12.))
            .bg(bg)
            .on_scroll({
                let list_for_scroll_lock = list_entity.clone();
                move |_ev, _window, cx| {
                    list_for_scroll_lock.update(cx, |this, cx| {
                        if this.inline_locked_item_id().is_some() {
                            cx.stop_propagation();
                        }
                    });
                }
            })
            .pt(px(4.))
            .pb(px(8.))
            .when(!empty_state, |el| {
                el.relative()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .when(self.inline_locked_item_id().is_none(), |el| {
                        el.child(self.wheel_scroll.overlay())
                    })
                    .child(
                        v_virtual_list(
                            view.clone(),
                            "clippi-clipboard-list",
                            item_sizes,
                            move |this, range, window, cx| {
                                this.refresh_pointer_hover(window, cx);
                                let selected_count = this.selected_count;
                                // One pass for the whole visible range. Both the
                                // selected test and the badge order used to scan
                                // `selected_ids` once per row, so a Ctrl+A with a
                                // long history cost O(visible rows × selection)
                                // on every frame.
                                let selection_order_by_id: HashMap<i64, usize> = this
                                    .selected_ids
                                    .iter()
                                    .enumerate()
                                    .map(|(order, id)| (*id, order + 1))
                                    .collect();
                                let can_merge_selection =
                                    this.state.read(cx).can_merge_selected_items();
                                let hovered_index = this.hovered_index;
                                let editing_note_id = this.editing_note_id;
                                let recording_hotkey_id = this.recording_hotkey_id;
                                let recording_hotkey_format =
                                    this.recording_hotkey_format.clone();
                                let inline_locked_item_id = this.inline_locked_item_id();
                                let note_input = this.note_input.clone();
                                let (
                                    show_source_app,
                                    detect_links,
                                    show_original_on_hover,
                                    show_page_title,
                                    search_terms,
                                    pending_transfer_uploads,
                                ) = {
                                    let state = this.state.read(cx);
                                    (
                                        state.settings.show_source_app,
                                        state.settings.auto_detect_links,
                                        state.settings.show_original_on_hover,
                                        state.settings.auto_fetch_url_title,
                                        state.filters.keyword_terms(),
                                        state.pending_transfer_uploads.clone(),
                                    )
                                };
                                range
                                    .filter_map(|i| {
                                        let item = this.items.get(i)?;
                                        let item_id = item.id;
                                        // 工具条小菜单开着时鼠标已不在卡片上，
                                        // 但这一行的工具条要保持展开。
                                        let card_more_open = this.context_menu_visible
                                            && this.context_menu_card_menu.is_some()
                                            && this
                                                .context_menu_item
                                                .as_ref()
                                                .is_some_and(|menu_item| menu_item.id == item_id);
                                        let inline_locked = inline_locked_item_id == Some(item_id);
                                        let selected = inline_locked
                                            || selection_order_by_id.contains_key(&item_id);
                                        let is_hovered = inline_locked_item_id.is_none()
                                            && hovered_index == Some(i);
                                        let list_view = list_entity.clone();
                                        let focus_handle = this.focus_handle.clone();
                                        let item_clone = item.clone();
                                        let source_is_uploading = !pending_transfer_uploads
                                            .is_empty()
                                            && item_clone.content_type == ContentType::File
                                            && FileData::from_json(&item_clone.file_data)
                                                .files
                                                .iter()
                                                .any(|file| {
                                                    pending_transfer_uploads.contains(&file.path)
                                                });
                                        let hotkey_format = if recording_hotkey_id == item_id {
                                            recording_hotkey_format.clone()
                                        } else {
                                            item_clone.custom_hotkey_format.clone()
                                        };

                                        let click_handler = Rc::new(
                                            move |idx: usize,
                                                  modifiers: Modifiers,
                                                  position: Point<Pixels>,
                                                  window: &mut Window,
                                                  cx: &mut App| {
                                                focus_handle.focus(window, cx);
                                                list_view.update(cx, move |this, cx| {
                                                    // 记下按下点，供「按住移动」判断是否已成拖出。
                                                    this.drag_origin = Some((idx, position));
                                                    this.handle_card_click(idx, modifiers, window, cx);
                                                });
                                            },
                                        );

                                        let list_for_right = list_entity.clone();
                                        let list_for_hover = list_entity.clone();
                                        let list_for_toolbar = list_entity.clone();
                                        let list_for_more = list_entity.clone();
                                        let list_for_note_commit = list_entity.clone();

                                        // Compute 1-based selection order for badge display
                                        let selection_order =
                                            selection_order_by_id.get(&item_id).copied().unwrap_or(0);

                                        Some(
                                            div()
                                                .id(("clipboard-row", i))
                                                .role(Role::ListItem)
                                                .w_full()
                                                .h_full()
                                                .px(px(CLIPBOARD_ROW_HORIZONTAL_PADDING))
                                                .py(px(4.))
                                                .on_scroll({
                                                    let list_for_scroll_lock =
                                                        list_entity.clone();
                                                    move |_ev, _window, cx| {
                                                        list_for_scroll_lock.update(
                                                            cx,
                                                            |this, cx| {
                                                                if this
                                                                    .inline_locked_item_id()
                                                                    .is_some()
                                                                {
                                                                    cx.stop_propagation();
                                                                }
                                                            },
                                                        );
                                                    }
                                                })
                                                .on_mouse_move({
                                                    move |ev, window, cx| {
                                                        cx.stop_propagation();
                                                        let modifiers = ev.modifiers;
                                                        list_for_hover.update(cx, |this, cx| {
                                                            this.refresh_pointer_hover(window, cx);
                                                            if this
                                                                .inline_locked_item_id()
                                                                .is_some()
                                                            {
                                                                return;
                                                            }
                                                            if this.hovered_index == Some(i)
                                                                && (this.selected_index != Some(i)
                                                                    || !this.selected_ids.contains(&item_id)) {
                                                                // --- Hover-to-select: when ≤1 item ---
                                                                // --- is selected and no multi-select ---
                                                                // --- modifier is held, hover drives  ---
                                                                // --- selection automatically.         ---
                                                                if this.selected_ids.len() <= 1
                                                                    && !additive_selection_modifier(modifiers)
                                                                    && !modifiers.shift
                                                                {
                                                                    if let Some(item) =
                                                                        this.items.get(i)
                                                                    {
                                                                        if item_is_pending(item) {
                                                                            return;
                                                                        }
                                                                        this.selected_ids.clear();
                                                                        this.selected_ids
                                                                            .push(item.id);
                                                                        this.selected_index =
                                                                            Some(i);
                                                                        this.anchor_index = Some(i);
                                                                        this.selected_count = 1;
                                                                        this.modified_double_click_candidate = None;
                                                                        let item_id = item.id;
                                                                        this.state.update(
                                                                            cx,
                                                                            |state, _cx| {
                                                                                state.select_single(
                                                                                    item_id,
                                                                                );
                                                                            },
                                                                        );
                                                                    }
                                                                }
                                                                cx.notify();
                                                            }
                                                            this.last_hover_pos = Some(ev.position);
                                                        });
                                                    }
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    move |ev: &MouseDownEvent, _window, cx| {
                                                        list_for_right.update(cx, |this, cx| {
                                                            this.modified_double_click_candidate = None;
                                                            #[cfg(target_os = "macos")]
                                                            if macos_control_modifier_pressed() {
                                                                this.toggle_index(i, cx);
                                                                return;
                                                            }

                                                            if let Some(item) = this.items.get(i) {
                                                                if item_is_pending(item) {
                                                                    return;
                                                                }
                                                                let already_selected = this
                                                                    .selected_ids
                                                                    .contains(&item.id);
                                                                let is_batch =
                                                                    this.selected_ids.len() > 1
                                                                        && already_selected;
                                                                if !already_selected {
                                                                    // --- Right-click on ---
                                                                    // unselected item →                                                                        // select it first
                                                                    this.selected_ids.clear();
                                                                    this.selected_ids.push(item.id);
                                                                    this.selected_index = Some(i);
                                                                    this.anchor_index = Some(i);
                                                                    this.selected_count = 1;
                                                                    let item_id = item.id;
                                                                    this.state.update(
                                                                        cx,
                                                                        move |state, _cx| {
                                                                            state.select_single(
                                                                                item_id,
                                                                            );
                                                                        },
                                                                    );
                                                                }
                                                                this.context_menu_visible = true;
                                                                this.context_menu_index = 0;
                                                                this.context_menu_x =
                                                                    f32::from(ev.position.x);
                                                                this.context_menu_y =
                                                                    f32::from(ev.position.y);
                                                                this.context_menu_item =
                                                                    Some(item.as_ref().clone());
                                                                this.context_menu_is_batch =
                                                                    is_batch;
                                                                this.context_menu_card_menu = None;
                                                                cx.notify();
                                                            }
                                                        });
                                                    },
                                                )
                                                .child({
                                                    let card = ClipboardCard::new(
                                                        item_clone,
                                                        selected,
                                                        i,
                                                    )
                                                                                                        .hovered(is_hovered)
                                                    .toolbar_pinned(card_more_open)
                                                    .toolbar_bounds(this.toolbar_bounds.clone())
                                                    .show_source_app(show_source_app)
                                                    .detect_links(detect_links)
                                                    .privacy_types(this.state.read(cx).settings.privacy_protection_types.clone())
                                                    .show_original_on_hover(show_original_on_hover)
                                                    .show_page_title(show_page_title)
                                                    .plain_content_preview(
                                                        this.state
                                                            .read(cx)
                                                            .settings
                                                            .plain_content_preview,
                                                    )
                                                    .source_is_uploading(source_is_uploading)
                                                    .image_cache(image_cache.clone())
                                                    .search_terms(search_terms.clone())
                                                    .selected_count(selected_count)
                                                    .can_merge_selection(can_merge_selection)
                                                    .selection_order(selection_order)
                                                    .editing(editing_note_id == item_id)
                                                    .recording_hotkey(recording_hotkey_id == item_id)
                                                    .hotkey_paste_format(hotkey_format)
                                                    .on_hotkey_format_change({
                                                        let list_for_format =
                                                            list_for_note_commit.clone();
                                                        move |format, _window, cx| {
                                                            list_for_format.update(
                                                                cx,
                                                                |this, cx| {
                                                                    this.update_recording_hotkey_format(
                                                                        format, cx,
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    })
                                                    .on_commit_note({
                                                        let list_for_commit =
                                                            list_for_note_commit.clone();
                                                        move |window, cx| {
                                                            list_for_commit.update(
                                                                cx,
                                                                |this, cx| {
                                                                    this.commit_note_edit(
                                                                        window, cx,
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    })
                                                    .on_toolbar_action(move |action, window, cx| {
                                                        list_for_toolbar.update(cx, |this, cx| {
                                                            this.handle_toolbar_action(
                                                                item_id, action, window, cx,
                                                            );
                                                        });
                                                    })
                                                    .on_toolbar_more(move |kind, position, window, cx| {
                                                        let menu = match kind {
                                                            "clean" => CardMenu::Clean,
                                                            _ => CardMenu::More,
                                                        };
                                                        list_for_more.update(cx, |this, cx| {
                                                            this.open_card_menu(
                                                                menu, item_id, position, window, cx,
                                                            );
                                                        });
                                                    })
                                                    .on_double_click({
                                                        let list_for_dbl = list_entity.clone();
                                                        Rc::new(move |idx, modifiers, _window, cx| {
                                                            list_for_dbl.update(cx, |this, cx| {
                                                                this.handle_double_click(idx, modifiers, cx);
                                                            });
                                                        })
                                                    })
                                                    .on_middle_click({
                                                        let list_for_middle = list_entity.clone();
                                                        Rc::new(move |idx, _window, cx| {
                                                            list_for_middle.update(cx, |this, cx| {
                                                                this.handle_middle_click(idx, cx);
                                                            });
                                                        })
                                                    })
                                                    .on_drag_out({
                                                        let list_for_drag = list_entity.clone();
                                                        Rc::new(move |idx, position, window, cx| {
                                                            list_for_drag.update(cx, |this, cx| {
                                                                this.handle_card_drag_move(
                                                                    idx, position, window, cx,
                                                                );
                                                            });
                                                        })
                                                    });

                                                    // --- Editing card: no click handler → Input receives clicks directly ---
                                                    // --- Normal card: full click handler + edit-commit check ---
                                                    if editing_note_id == item_id {
                                                        card.note_input(note_input.clone())
                                                    } else {
                                                        card.on_click(click_handler)
                                                    }
                                                    .on_commit_hotkey({
                                                        let lst = list_for_note_commit.clone();
                                                        move |_window, cx| {
                                                            lst.update(cx, |this, cx| {
                                                                this.cancel_hotkey_recording(cx);
                                                            });
                                                        }
                                                    })
                                                    .on_cancel_hotkey({
                                                        let lst = list_for_note_commit.clone();
                                                        move |_window, cx| {
                                                            lst.update(cx, |this, cx| {
                                                                this.cancel_hotkey_recording(cx);
                                                            });
                                                        }
                                                    })
                                                })
                                                .into_any_element(),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            },
                        )
                        .track_scroll(&self.scroll_handle)
                        .overflow_x_hidden(),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .right(px(0.))
                            .bottom(px(10.))
                            .w(px(CLIPBOARD_SCROLLBAR_WIDTH))
                            .when(self.inline_locked_item_id().is_none(), |el| {
                                el.child(
                                    Scrollbar::vertical(&self.scroll_handle)
                                        .mode(ScrollbarMode::Scrolling),
                                )
                            }),
                    )
            })
            .child(
                canvas(
                    move |_, window, cx| {
                        let _ = hover_view.update(cx, |this, cx| this.refresh_pointer_hover(window, cx));
                    },
                    move |_, _, window, _cx| {
                        let exit_view = hover_events_view.clone();
                        window.on_mouse_event(move |_event: &MouseExitEvent, phase, _window, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = exit_view.update(cx, |this, cx| {
                                    if this.hovered_index.take().is_some() {
                                        this.toolbar_bounds.set(None);
                                        cx.notify();
                                    }
                                });
                            }
                        });
                        let view = hover_events_view.clone();
                        window.on_mouse_event(move |_event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = view.update(cx, |this, cx| this.refresh_pointer_hover(window, cx));
                            }
                        });
                    },
                ).absolute().inset_0().size_full(),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        can_incrementally_sync_usage, classify_card_modifier, collect_selectable_ids, item_id_at,
        item_index, item_is_pending, reorder_usage_pairs, resolve_card_click_action,
        resolve_row_heights, row_offsets, CardClickAction, CardModifier, PasteClickMode,
        RowGeometry,
    };
    use clippi_core::core::types::{ClipboardItem, ContentType};
    use gpui::{point, px, size, Bounds, Modifiers, Pixels};

    /// `super::pointer_hover_index` with the prefix sums derived from the rows.
    ///
    /// Production keeps the offsets cached alongside the sizes; the tests pass
    /// only the rows, so this wrapper rebuilds them for every call.
    fn pointer_hover_index(
        pointer: gpui::Point<Pixels>,
        viewport: Bounds<Pixels>,
        scroll_y: Pixels,
        rows: &[gpui::Size<Pixels>],
        item_count: usize,
        previous: Option<usize>,
        toolbar: Option<Bounds<Pixels>>,
    ) -> Option<usize> {
        let offsets = row_offsets(rows);
        super::pointer_hover_index(
            pointer,
            viewport,
            scroll_y,
            RowGeometry {
                sizes: rows,
                offsets: &offsets,
                item_count,
            },
            previous,
            toolbar,
        )
    }

    /// The binary search must land on the first row intersecting the viewport,
    /// not on row 0 — a deep scroll pays O(log n), not O(depth).
    #[test]
    fn pointer_hover_skips_rows_above_the_viewport_via_binary_search() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(160.)));
        let rows: Vec<_> = (0..5000usize)
            .map(|i| size(px(300.), px(if i.is_multiple_of(7) { 120. } else { 80. })))
            .collect();
        let offsets = row_offsets(&rows);
        // Scrolled 40 000px down: rows 0..~499 are above the fold.
        let scroll_y = px(-40_000.);
        // Pointer inside the viewport hits whatever row lands there.
        let pointer = point(px(100.), px(180.));
        let index = super::pointer_hover_index(
            pointer,
            viewport,
            scroll_y,
            RowGeometry {
                sizes: &rows,
                offsets: &offsets,
                item_count: rows.len(),
            },
            Option::None,
            Option::None,
        )
        .expect("a row is under the pointer");
        // The hit must sit geometrically under the pointer: the prefix sums put
        // the card exactly where the old top-accumulating walk would have.
        let card_top = 100. + (-40_000.) + offsets[index] + 4.;
        let card_height = f32::from(rows[index].height) - 8.;
        assert!(
            card_top <= 180. && 180. < card_top + card_height,
            "card [{card_top}, {}] must contain pointer y=180",
            card_top + card_height
        );
        // …and the hit must be deep in the list, not row 0: the binary search
        // skipped the ~470 rows above the fold instead of walking them.
        assert!(index > 100, "the hit must be deep in the list, got {index}");
    }

    #[test]
    fn row_offsets_accumulate_every_height_and_end_with_the_total() {
        let rows = vec![size(px(300.), px(80.)), size(px(300.), px(120.))];
        assert_eq!(row_offsets(&rows), vec![0., 80., 200.]);
        assert!(row_offsets(&[]).len() == 1);
    }

    #[test]
    fn cached_height_is_reused_while_the_row_is_unchanged() {
        let item = ClipboardItem::new_text(
            7,
            "hello",
            ContentType::PlainText,
            Option::None,
            Option::None,
        );
        let mut cache = std::collections::HashMap::new();
        cache.insert(7, (item.updated_at, 4242.0));

        let heights = resolve_row_heights(&mut cache, std::slice::from_ref(&item), "auto");

        // The sentinel height only survives if the parse was skipped entirely.
        assert_eq!(heights, vec![4242.0]);
    }

    #[test]
    fn stale_height_entry_is_recomputed_after_the_row_changes() {
        let mut item = ClipboardItem::new_text(
            7,
            "hello",
            ContentType::PlainText,
            Option::None,
            Option::None,
        );
        let stale = item.updated_at - chrono::Duration::days(1);
        item.updated_at += chrono::Duration::days(1);
        let mut cache = std::collections::HashMap::new();
        cache.insert(7, (stale, 4242.0));

        let heights = resolve_row_heights(&mut cache, std::slice::from_ref(&item), "auto");

        assert_ne!(heights[0], 4242.0);
        assert_eq!(cache[&7].0, item.updated_at);
        assert_eq!(cache[&7].1, heights[0]);
    }

    #[test]
    fn pointer_hover_follows_stationary_mouse_after_scroll() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(200.)));
        let rows = vec![size(px(300.), px(80.)); 5];
        let pointer = point(px(100.), px(145.));
        assert_eq!(
            pointer_hover_index(
                pointer,
                viewport,
                px(0.),
                &rows,
                5,
                Option::None,
                Option::None
            ),
            Some(0)
        );
        assert_eq!(
            pointer_hover_index(pointer, viewport, px(-80.), &rows, 5, Some(0), Option::None),
            Some(1)
        );
        assert_eq!(
            pointer_hover_index(
                pointer,
                viewport,
                px(-160.),
                &rows,
                5,
                Some(1),
                Option::None
            ),
            Some(2)
        );
    }

    #[test]
    fn pointer_hover_excludes_header_footer_gaps_and_scroll_spacer() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(260.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        for pointer in [
            point(px(100.), px(90.)),
            point(px(100.), px(365.)),
            point(px(0.), px(145.)),
            point(px(305.), px(145.)),
            point(px(100.), px(102.)),
            point(px(100.), px(178.)),
            point(px(100.), px(300.)),
        ] {
            assert_eq!(
                pointer_hover_index(pointer, viewport, px(0.), &rows, 2, Some(0), Option::None),
                Option::None
            );
        }
    }

    #[test]
    fn pointer_on_toolbar_keeps_its_owner_instead_of_underlying_row() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(200.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        let toolbar = Bounds::new(point(px(100.), px(164.)), size(px(180.), px(20.)));
        let pointer = point(px(120.), px(170.));
        assert_eq!(
            pointer_hover_index(pointer, viewport, px(0.), &rows, 3, Some(1), Some(toolbar)),
            Some(1)
        );
        assert_eq!(
            pointer_hover_index(pointer, viewport, px(0.), &rows, 3, Some(1), Option::None),
            Some(0)
        );
    }

    #[test]
    fn diagonal_approach_uses_full_width_corridor_above_and_below_card() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(240.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        let above = Bounds::new(point(px(150.), px(164.)), size(px(130.), px(20.)));
        // Left of the first tab, in the preceding row or the inter-row gap.
        for y in [170., 180.] {
            assert_eq!(
                pointer_hover_index(
                    point(px(100.), px(y)),
                    viewport,
                    px(0.),
                    &rows,
                    3,
                    Some(1),
                    Some(above)
                ),
                Some(1)
            );
        }
        let below = Bounds::new(point(px(150.), px(176.)), size(px(130.), px(20.)));
        assert_eq!(
            pointer_hover_index(
                point(px(100.), px(190.)),
                viewport,
                px(0.),
                &rows,
                3,
                Some(0),
                Some(below)
            ),
            Some(0)
        );
        // Moving past the corridor still transfers hover to the next card.
        assert_eq!(
            pointer_hover_index(
                point(px(100.), px(220.)),
                viewport,
                px(0.),
                &rows,
                3,
                Some(0),
                Some(below)
            ),
            Some(1)
        );
    }

    #[test]
    fn toolbar_right_edge_keeps_hover_across_card_padding() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(240.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        let toolbar = Bounds::new(point(px(150.), px(164.)), size(px(150.), px(20.)));
        for x in [302., 310., 314.] {
            assert_eq!(
                pointer_hover_index(
                    point(px(x), px(180.)),
                    viewport,
                    px(0.),
                    &rows,
                    3,
                    Some(1),
                    Some(toolbar)
                ),
                Some(1)
            );
        }
        assert_eq!(
            pointer_hover_index(
                point(px(330.), px(180.)),
                viewport,
                px(0.),
                &rows,
                3,
                Some(1),
                Some(toolbar)
            ),
            Option::None
        );
    }

    #[test]
    fn offscreen_or_deleted_toolbar_cannot_keep_hover() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(200.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        let toolbar = Bounds::new(point(px(100.), px(70.)), size(px(180.), px(20.)));
        let pointer = point(px(120.), px(80.));
        assert_eq!(
            pointer_hover_index(
                pointer,
                viewport,
                px(-80.),
                &rows,
                3,
                Some(0),
                Some(toolbar)
            ),
            Option::None
        );
        assert_eq!(
            pointer_hover_index(pointer, viewport, px(0.), &rows, 0, Some(0), Some(toolbar)),
            Option::None
        );
    }

    #[test]
    fn selection_alone_does_not_keep_toolbar_hovered() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(200.)));
        let rows = vec![size(px(300.), px(80.)); 3];
        assert_eq!(
            pointer_hover_index(
                point(px(120.), px(50.)),
                viewport,
                px(0.),
                &rows,
                3,
                Some(1),
                Option::None
            ),
            Option::None
        );
        assert_eq!(
            pointer_hover_index(
                point(px(120.), px(145.)),
                viewport,
                px(0.),
                &rows,
                3,
                Some(1),
                Option::None
            ),
            Some(0)
        );
    }

    #[test]
    fn pointer_hover_handles_variable_heights_zoom_and_partial_rows() {
        let viewport = Bounds::new(point(px(10.), px(100.)), size(px(300.), px(200.)));
        let rows = vec![size(px(300.), px(120.)), size(px(300.), px(180.))];
        assert_eq!(
            pointer_hover_index(
                point(px(120.), px(105.)),
                viewport,
                px(-90.),
                &rows,
                2,
                Option::None,
                Option::None
            ),
            Some(0)
        );
        assert_eq!(
            pointer_hover_index(
                point(px(120.), px(145.)),
                viewport,
                px(-90.),
                &rows,
                2,
                Some(0),
                Option::None
            ),
            Some(1)
        );
        let empty = Bounds::default();
        assert_eq!(
            pointer_hover_index(
                point(px(120.), px(145.)),
                empty,
                px(0.),
                &rows,
                2,
                Some(1),
                Option::None
            ),
            Option::None
        );
    }

    fn test_item(id: i64, updated_secs: i64, favorite: bool) -> ClipboardItem {
        let ts = chrono::Utc::now() - chrono::Duration::seconds(updated_secs);
        ClipboardItem {
            id,
            content_type: ContentType::PlainText,
            full_text: format!("item {id}"),
            content_hash: 0x100 + id as u64,
            created_at: ts,
            updated_at: ts,
            image_path: String::new(),
            image_width: 0,
            image_height: 0,
            rich_data: String::new(),
            file_data: String::new(),
            is_favorite: favorite,
            note: String::new(),
            source_app_name: String::new(),
            source_app_icon: String::new(),
            size: 0,
            tags: Vec::new(),
            meta_type: String::new(),
            custom_hotkey: String::new(),
            custom_hotkey_format: String::new(),
            existence_observed_at: String::new(),
            pinned: false,
        }
    }

    fn height(px: f32) -> gpui::Size<gpui::Pixels> {
        gpui::Size::new(Pixels::from(px), Pixels::from(px))
    }

    #[test]
    fn item_is_pending_distinguishes_pending_placeholders_from_transfer_items() {
        let mut transfer = test_item(1, 0, false);
        transfer.id = -1;
        transfer.meta_type = "transfer".to_string();
        assert!(!item_is_pending(&transfer));

        let mut pending = test_item(2, 0, false);
        pending.id = -2;
        pending.meta_type = "pending-image".to_string();
        assert!(item_is_pending(&pending));

        let regular = test_item(3, 0, false);
        assert!(!item_is_pending(&regular));
    }

    #[test]
    fn usage_reorder_moves_items_together_with_their_sizes() {
        let mut pairs = vec![
            (test_item(1, 100, false), height(100.0)),
            (test_item(2, 50, false), height(50.0)),
            (test_item(3, 10, false), height(10.0)),
        ];
        // Touch item 1: newest now, must move to the front.
        pairs[0].0.updated_at = chrono::Utc::now();
        reorder_usage_pairs(&mut pairs, false, false);

        let ids: Vec<i64> = pairs.iter().map(|(item, _)| item.id).collect();
        let sizes: Vec<Pixels> = pairs.iter().map(|(_, size)| size.width).collect();
        assert_eq!(ids, vec![1, 3, 2]);
        // Cached heights followed their items: id 1 keeps height 100.0.
        assert_eq!(
            sizes,
            vec![Pixels::from(100.0), Pixels::from(10.0), Pixels::from(50.0)]
        );
    }

    #[test]
    fn usage_reorder_keeps_positions_for_created_at_order() {
        let mut pairs = vec![
            (test_item(1, 100, false), height(100.0)),
            (test_item(2, 50, false), height(50.0)),
            (test_item(3, 10, false), height(10.0)),
        ];
        pairs[0].0.updated_at = chrono::Utc::now();
        reorder_usage_pairs(&mut pairs, true, false);

        let ids: Vec<i64> = pairs.iter().map(|(item, _)| item.id).collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn usage_reorder_moves_only_within_favorites_first_groups() {
        let mut pairs = vec![
            (test_item(1, 100, true), height(100.0)),
            (test_item(2, 50, true), height(50.0)),
            (test_item(3, 10, false), height(10.0)),
            (test_item(4, 200, false), height(200.0)),
        ];
        // Touch the oldest favorite: moves inside the favorite group only.
        pairs[0].0.updated_at = chrono::Utc::now();
        reorder_usage_pairs(&mut pairs, false, true);

        let ids: Vec<i64> = pairs.iter().map(|(item, _)| item.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
        let sizes: Vec<Pixels> = pairs.iter().map(|(_, size)| size.width).collect();
        assert_eq!(
            sizes,
            vec![
                Pixels::from(100.0),
                Pixels::from(50.0),
                Pixels::from(10.0),
                Pixels::from(200.0)
            ]
        );
    }

    #[test]
    fn usage_reorder_restores_interaction_indices_by_item_id() {
        let mut pairs = vec![
            (test_item(1, 100, false), height(100.0)),
            (test_item(2, 50, false), height(50.0)),
            (test_item(3, 10, false), height(10.0)),
        ];
        let items_before: Vec<ClipboardItem> = pairs.iter().map(|(item, _)| item.clone()).collect();
        let selected_id = item_id_at(&items_before, Some(1));
        let anchor_id = item_id_at(&items_before, Some(0));
        let hovered_id = item_id_at(&items_before, Some(2));

        pairs[0].0.updated_at = chrono::Utc::now();
        reorder_usage_pairs(&mut pairs, false, false);
        let items_after: Vec<ClipboardItem> = pairs.into_iter().map(|(item, _)| item).collect();

        assert_eq!(item_index(&items_after, selected_id), Some(2));
        assert_eq!(item_index(&items_after, anchor_id), Some(0));
        assert_eq!(item_index(&items_after, hovered_id), Some(1));
    }

    #[test]
    fn usage_incremental_sync_requires_exact_ids_and_size_cache() {
        let local = vec![test_item(1, 20, false), test_item(2, 10, false)];
        assert!(can_incrementally_sync_usage(
            &local,
            2,
            &local,
            &[1],
            false,
            false
        ));

        let different_ids = vec![test_item(1, 20, false), test_item(3, 10, false)];
        assert!(!can_incrementally_sync_usage(
            &local,
            2,
            &different_ids,
            &[1],
            false,
            false
        ));
        assert!(!can_incrementally_sync_usage(
            &local,
            1,
            &local,
            &[1],
            false,
            false
        ));
    }

    #[test]
    fn usage_incremental_sync_rejects_forced_or_unmatched_updates() {
        let items = vec![test_item(1, 20, false), test_item(2, 10, false)];
        assert!(!can_incrementally_sync_usage(
            &items,
            2,
            &items,
            &[1],
            false,
            true
        ));
        assert!(!can_incrementally_sync_usage(
            &items,
            2,
            &items,
            &[99],
            false,
            false
        ));
    }

    fn pending_item(id: i64) -> ClipboardItem {
        let mut item = test_item(id, 0, false);
        item.id = -id;
        item.meta_type = "pending-image".to_string();
        item
    }

    #[test]
    fn select_all_collects_non_pending_ids_and_excludes_pending_placeholders() {
        // Pending placeholder sits at the top of self.items; regular items follow.
        let items = vec![
            pending_item(1),
            test_item(10, 30, false),
            test_item(20, 20, true),
            pending_item(2),
            test_item(30, 10, false),
        ];
        let ids = collect_selectable_ids(&items);
        assert_eq!(ids, vec![10, 20, 30]);
    }

    #[test]
    fn select_all_empty_list_returns_empty_without_side_effect() {
        assert!(collect_selectable_ids::<ClipboardItem>(&[]).is_empty());
    }

    #[test]
    fn select_all_all_pending_returns_empty() {
        let items = vec![pending_item(1), pending_item(2), pending_item(3)];
        assert!(collect_selectable_ids(&items).is_empty());
    }

    #[test]
    fn select_all_is_idempotent() {
        let items = vec![
            pending_item(1),
            test_item(10, 30, false),
            test_item(20, 20, false),
            test_item(30, 10, true),
        ];
        let first = collect_selectable_ids(&items);
        let second = collect_selectable_ids(&items);
        assert_eq!(first, second);
        assert_eq!(first, vec![10, 20, 30]);
    }

    // --- Pure click-dispatch smoke tests (main §2.3 matrix is Justice j2). ---
    // `resolve_card_click_action` is table-driven and GPUI-Context-free; these
    // cover every §2.3 row and the §2.4 contracts so the pure function has a
    // self-contained behavioral proof even before the dedicated matrix tests.

    use CardClickAction::*;
    use CardModifier::*;

    /// Shorthand for `resolve_card_click_action`, avoiding repeated 5-arg calls in
    /// the sweep tests below.
    fn dispatch(
        mode: PasteClickMode,
        selected: bool,
        count: usize,
        modifier: CardModifier,
        is_image: bool,
    ) -> CardClickAction {
        resolve_card_click_action(mode, selected, count, modifier, is_image)
    }

    /// Exhaustive match over the closed `CardClickAction` variant set: `true` only
    /// for a paste arm, `false` for a selection/Noop arm. Because the variant list
    /// is closed, this compiles ONLY while `PasteBatch` is absent from the enum —
    /// a hard, compile-time guarantee that the click dispatcher no longer builds a
    /// batch-paste arm (batch paste is reachable through the hover-toolbar float
    /// button `batch_paste`, a widget-outer path that never routes here).
    fn paste_arm(action: CardClickAction) -> bool {
        match action {
            CardClickAction::PasteDefault
            | CardClickAction::PastePlain
            | CardClickAction::PasteBitmap => true,
            CardClickAction::Noop
            | CardClickAction::SelectSingle
            | CardClickAction::ToggleSelect
            | CardClickAction::RangeSelect => false,
        }
    }

    #[test]
    fn classify_card_modifier_buckets_match_legacy_routing() {
        assert_eq!(classify_card_modifier(Modifiers::none()), None);
        // Bare Ctrl on Windows/Linux = additive selection + bitmap intent.
        assert_eq!(
            classify_card_modifier(Modifiers {
                control: true,
                ..Default::default()
            }),
            Primary
        );
        // Bare Shift = range + plain-text intent.
        assert_eq!(
            classify_card_modifier(Modifiers {
                shift: true,
                ..Default::default()
            }),
            Shift
        );
        // Ctrl+Shift = additive combo (never a paste).
        assert_eq!(
            classify_card_modifier(Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            }),
            AdditiveCombo
        );
        // Shift+Alt = range combo (never a paste in single mode).
        assert_eq!(
            classify_card_modifier(Modifiers {
                shift: true,
                alt: true,
                ..Default::default()
            }),
            ShiftCombo
        );
        // Alt / Fn / Win-Super alone → Other (no action).
        assert_eq!(
            classify_card_modifier(Modifiers {
                alt: true,
                ..Default::default()
            }),
            Other
        );
        assert_eq!(
            classify_card_modifier(Modifiers {
                function: true,
                ..Default::default()
            }),
            Other
        );
        assert_eq!(
            classify_card_modifier(Modifiers {
                platform: true,
                ..Default::default()
            }),
            if cfg!(target_os = "macos") {
                Primary
            } else {
                Other
            }
        );
    }

    #[test]
    fn single_click_selected_paste_matrix() {
        let single = PasteClickMode::SingleClick;
        // No modifier pastes from single-selection state; multi-selection is
        // reduced to the clicked item without pasting.
        assert_eq!(
            resolve_card_click_action(single, true, 1, None, true),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, true, 3, None, false),
            SelectSingle
        );
        // Selected + Shift: single (=1) → plain paste; multi (>1) → range select.
        assert_eq!(
            resolve_card_click_action(single, true, 1, Shift, false),
            PastePlain
        );
        assert_eq!(
            resolve_card_click_action(single, true, 3, Shift, false),
            RangeSelect
        );
        // Selected + Ctrl/Cmd: bitmap only for images.
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, true),
            PasteBitmap
        );
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, false),
            Noop
        );
    }

    #[test]
    fn single_click_unselected_plain_click_pastes_but_modifiers_select() {
        let single = PasteClickMode::SingleClick;
        // Unselected + no modifier pastes unless a multi-selection is active.
        assert_eq!(
            resolve_card_click_action(single, false, 1, None, false),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, false, 4, None, false),
            SelectSingle
        );
        // Unselected + Ctrl/Cmd → toggle add; Unselected + Shift → range select.
        assert_eq!(
            resolve_card_click_action(single, false, 1, Primary, true),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(single, false, 1, Shift, false),
            RangeSelect
        );
    }

    #[test]
    fn single_click_other_combos_are_noop_and_never_candidate() {
        let single = PasteClickMode::SingleClick;
        // Ctrl+Shift, Shift+Alt, Alt/Fn/Win-Super → no action in either state.
        for (selected, card_mod) in [
            (true, AdditiveCombo),
            (true, ShiftCombo),
            (true, Other),
            (false, AdditiveCombo),
            (false, ShiftCombo),
            (false, Other),
        ] {
            assert_eq!(
                resolve_card_click_action(single, selected, 2, card_mod, true),
                Noop
            );
        }
    }

    #[test]
    fn double_click_mode_preserves_legacy_single_click_selection() {
        let dbl = PasteClickMode::DoubleClick;
        // Legacy single-click selection semantics: additive toggles, shift
        // ranges, everything else single-selects. Paste is only on the paired
        // double-click event, so no paste action ever escapes here.
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, None, false),
            SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, Primary, false),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, Shift, false),
            RangeSelect
        );
        // Ctrl+Shift stays on the additive toggle branch (legacy precedence).
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, AdditiveCombo, false),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, ShiftCombo, false),
            RangeSelect
        );
        // Alt / Fn / Win-Super alone fall to single-select (legacy else branch).
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, Other, false),
            SelectSingle
        );
    }

    // ─── Justice j2: 分派矩阵 / 跨模式契约 / 双击回归对照 ───────────────────
    // `resolve_card_click_action` is the observable, GPUI-context-free dispatcher.
    // These cover 04-spec §2.3 (single-click matrix), §2.4 (cross-mode contracts)
    // and §2.2 (double-click mode regression). They complement, never replace,
    // the War w2 smoke tests above.

    /// §2.3 full single-click grid: selected/unselected × None/Shift/Primary ×
    /// single(vs multi) × image/text. Every row is asserted explicitly.
    #[test]
    fn single_click_matrix_2_3_full_grid() {
        let single = PasteClickMode::SingleClick;
        // No modifier pastes the clicked id outside multi-select. With an
        // existing multi-selection it only selects the clicked item.
        assert_eq!(
            resolve_card_click_action(single, true, 1, None, true),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, true, 1, None, false),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, true, 3, None, true),
            SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(single, true, 3, None, false),
            SelectSingle
        );
        // Selected + Shift: single (=1) → plain-text paste; multi (>1) → range.
        assert_eq!(
            resolve_card_click_action(single, true, 1, Shift, true),
            PastePlain
        );
        assert_eq!(
            resolve_card_click_action(single, true, 3, Shift, false),
            RangeSelect
        );
        // Selected + Ctrl/Cmd: single (=1) → bitmap (image) or Noop (text);
        // multi (>1) → toggle select (never paste).
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, true),
            PasteBitmap
        );
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, false),
            Noop
        );
        assert_eq!(
            resolve_card_click_action(single, true, 4, Primary, true),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(single, true, 4, Primary, false),
            ToggleSelect
        );
        // Unselected + no modifier targets the clicked id unless multi-select
        // is active, in which case it only exits multi-select.
        assert_eq!(
            resolve_card_click_action(single, false, 1, None, true),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, false, 4, None, false),
            SelectSingle
        );
        // Unselected + Ctrl/Cmd → toggle add; Unselected + Shift → range select.
        assert_eq!(
            resolve_card_click_action(single, false, 1, Primary, true),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(single, false, 3, Shift, false),
            RangeSelect
        );
    }

    /// §2.4: a modified (Shift/Ctrl) gesture on a multi-selected item is
    /// selection management only — never a paste in any format (batch is
    /// float-button only).
    #[test]
    fn single_click_modifier_plus_multi_select_never_batches() {
        let single = PasteClickMode::SingleClick;
        // Shift + selected + multi (>1) → range select (regardless of format).
        assert_eq!(
            resolve_card_click_action(single, true, 4, Shift, true),
            RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(single, true, 4, Shift, false),
            RangeSelect
        );
        // Ctrl/Cmd + selected + multi (>1) → toggle select (regardless of format).
        assert_eq!(
            resolve_card_click_action(single, true, 4, Primary, true),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(single, true, 4, Primary, false),
            ToggleSelect
        );
    }

    /// §2.4 / §5: Ctrl/Cmd bitmap paste applies only to image items in the
    /// single-select (=1) state; a non-image single item resolves to `Noop`
    /// (never an empty paste). In a multi-selection (>1) Ctrl/Cmd is selection
    /// management only and never pastes (toggle select).
    #[test]
    fn single_click_bitmap_only_for_image_items() {
        let single = PasteClickMode::SingleClick;
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, true),
            PasteBitmap
        );
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, false),
            Noop
        );
        assert_eq!(
            resolve_card_click_action(single, true, 5, Primary, true),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(single, true, 5, Primary, false),
            ToggleSelect
        );
    }

    /// An unmodified click on an unselected item pastes that clicked id unless
    /// multi-select is active. Modified clicks remain selection management.
    #[test]
    fn single_click_unselected_plain_pastes_modified_clicks_do_not() {
        let single = PasteClickMode::SingleClick;
        for (count, is_image) in [
            (1usize, false),
            (1, true),
            (2, false),
            (2, true),
            (5, false),
        ] {
            assert_eq!(
                resolve_card_click_action(single, false, count, None, is_image),
                if count > 1 {
                    SelectSingle
                } else {
                    PasteDefault
                }
            );
            assert_eq!(
                resolve_card_click_action(single, false, count, Primary, is_image),
                ToggleSelect
            );
            assert_eq!(
                resolve_card_click_action(single, false, count, Shift, is_image),
                RangeSelect
            );
            assert_eq!(
                resolve_card_click_action(single, false, count, AdditiveCombo, is_image),
                Noop
            );
            assert_eq!(
                resolve_card_click_action(single, false, count, ShiftCombo, is_image),
                Noop
            );
            assert_eq!(
                resolve_card_click_action(single, false, count, Other, is_image),
                Noop
            );
        }
    }

    /// §2.4 / §5: other modifier combinations (Ctrl+Shift, Shift+Alt, Alt, Fn,
    /// Win/Super alone, Ctrl+Alt) classify into the combo/Other buckets and never
    /// resolve to a paste arm in single-click mode, in either selection state.
    #[test]
    fn classify_and_resolve_other_modifier_combos_never_paste() {
        let single = PasteClickMode::SingleClick;
        for modifiers in [
            Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            }, // Ctrl+Shift → AdditiveCombo
            Modifiers {
                control: true,
                alt: true,
                ..Default::default()
            }, // Ctrl+Alt → AdditiveCombo
            Modifiers {
                shift: true,
                alt: true,
                ..Default::default()
            }, // Shift+Alt → ShiftCombo
            Modifiers {
                alt: true,
                ..Default::default()
            }, // Alt alone → Other
            Modifiers {
                function: true,
                ..Default::default()
            }, // Fn alone → Other
            Modifiers {
                platform: true,
                // Command is the primary modifier on macOS, not an unused
                // Windows/Super key. Command+Option must never paste.
                alt: cfg!(target_os = "macos"),
                ..Default::default()
            }, // Win/Super alone → Other
        ] {
            let bucket = classify_card_modifier(modifiers);
            // Selected (single and multi) and unselected all resolve to Noop.
            assert_eq!(
                resolve_card_click_action(single, true, 1, bucket, true),
                Noop
            );
            assert_eq!(
                resolve_card_click_action(single, true, 3, bucket, false),
                Noop
            );
            assert_eq!(
                resolve_card_click_action(single, false, 1, bucket, true),
                Noop
            );
            assert!(!matches!(
                bucket,
                CardModifier::None | CardModifier::Primary | CardModifier::Shift
            ));
        }
    }

    /// §2.4 single-paste-per-gesture: one click on the (single) already-selected
    /// item resolves to exactly one paste action, deterministically. Two fast
    /// clicks replay the identical input tuple, so they cannot fan out to two
    /// different pastes; `handle_double_click` is a no-op in single-click mode.
    #[test]
    fn single_click_single_paste_per_gesture() {
        let single = PasteClickMode::SingleClick;
        assert_eq!(
            resolve_card_click_action(single, true, 1, None, true),
            PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(single, true, 1, None, false),
            PasteDefault
        );
        let first = resolve_card_click_action(single, true, 1, None, false);
        let second = resolve_card_click_action(single, true, 1, None, false);
        assert_eq!(first, second);
        assert_eq!(second, PasteDefault);
    }

    /// §2.4 short-judge non-perturbation: for a clicked item that is already
    /// selected, the resolution is a paste or a clean Noop — never a selection
    /// mutation (SelectSingle would re-select; a Toggle would deselect the sole
    /// item) that could undo the click-time decision.
    #[test]
    fn single_click_short_judge_never_mutates_selection_for_selected() {
        let single = PasteClickMode::SingleClick;
        for (modifier, is_image) in [
            (None, false),
            (None, true),
            (Shift, false),
            (Shift, true),
            (Primary, true),
        ] {
            let action = resolve_card_click_action(single, true, 1, modifier, is_image);
            assert!(
                matches!(action, PasteDefault | PastePlain | PasteBitmap),
                "selected+single should paste, got {action:?} (modifier={modifier:?}, is_image={is_image})"
            );
        }
        // Ctrl/Cmd on a selected non-image item is a clean Noop, not a deselect.
        assert_eq!(
            resolve_card_click_action(single, true, 1, Primary, false),
            Noop
        );
    }

    /// §2.2 double-click mode regression: the pure dispatcher models the legacy
    /// single-click *selection* semantics (04-spec §2.2 para 2) — additive
    /// toggles, shift ranges, else single-select. Paste is delivered on the
    /// paired double-click event (`handle_double_click` / `double_click_paste_default`),
    /// which is GPUI-context-bound and out of scope for this pure function, so
    /// the dispatcher MUST never emit a Paste* arm here (no accidental
    /// single-click paste regression), and the selection routing must match the
    /// legacy behavior one-by-one.
    #[test]
    fn double_click_mode_dispatcher_is_selection_only_and_matches_legacy() {
        let dbl = PasteClickMode::DoubleClick;
        let single = PasteClickMode::SingleClick;
        for (selected, count, is_image) in [
            (true, 1usize, false),
            (true, 1, true),
            (true, 3, false),
            (false, 1, false),
        ] {
            for modifier in [None, Primary, Shift, AdditiveCombo, ShiftCombo, Other] {
                let action = resolve_card_click_action(dbl, selected, count, modifier, is_image);
                assert!(
                    !matches!(action, PasteDefault | PastePlain | PasteBitmap),
                    "double-click dispatcher must never paste on a single click, got {action:?} (selected={selected}, count={count}, modifier={modifier:?})"
                );
            }
        }
        // Legacy routing, one-by-one.
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, None, false),
            SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, Primary, false),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, Shift, false),
            RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, AdditiveCombo, false),
            ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, ShiftCombo, false),
            RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(dbl, true, 1, Other, false),
            SelectSingle
        );
        // Modified selection routing remains identical between modes.
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, Primary, false),
            resolve_card_click_action(single, false, 1, Primary, true)
        );
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, Shift, false),
            resolve_card_click_action(single, false, 1, Shift, false)
        );
        // The unmodified gesture intentionally differs: double-click mode
        // selects, while single-click mode pastes the clicked id.
        assert_eq!(
            resolve_card_click_action(dbl, false, 1, None, false),
            SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(single, false, 1, None, false),
            PasteDefault
        );
    }

    /// §2.4 pending/transfer exemption: pending placeholders are excluded from
    /// the selectable/paste route (the per-card guard in `handle_card_click`
    /// returns before dispatch), while a transfer entry is *not* pending — it
    /// reaches the dispatcher, where the no-modifier default gesture redirects
    /// to open/download instead of pasting (in `double_click_paste_default`).
    #[test]
    fn pending_and_transfer_exemptions_before_dispatch() {
        let mut transfer = test_item(9, 0, false);
        transfer.id = -9;
        transfer.meta_type = "transfer".to_string();
        let items = vec![
            pending_item(1),
            test_item(10, 0, false),
            transfer,
            test_item(20, 0, false),
        ];
        let selectable = collect_selectable_ids(&items);
        assert!(
            !selectable.contains(&-1),
            "pending placeholder must be excluded"
        );
        assert!(
            selectable.contains(&-9),
            "transfer entry is selectable, not pending"
        );
        assert!(selectable.contains(&10));
        assert!(selectable.contains(&20));
        assert!(item_is_pending(&items[0]));
        assert!(!item_is_pending(&items[2]));
    }

    // ─── Justice j3: v2 多选态收紧验证（04-spec v2 §2.3 单选态+多选态、§2.4 多选态点击不粘贴） ───
    // 这些是对兵部 w3 已校正既有断言的**补全**，不删除 w3 修复的测试；每个测试提供
    // `resolve_card_click_action`（GPUI-Context-free 纯分派器）的独立机器保证。

    /// With an existing multi-selection, every click is selection management:
    /// an ordinary click exits multi-select; modified clicks never batch.
    #[test]
    fn multi_select_clicks_only_manage_selection() {
        let single = PasteClickMode::SingleClick;
        for &selected in &[true, false] {
            for &count in &[2usize, 3, 4, 5] {
                for &is_image in &[true, false] {
                    for modifier in [Primary, Shift, AdditiveCombo, ShiftCombo, Other] {
                        let action = dispatch(single, selected, count, modifier, is_image);
                        assert!(
                            !paste_arm(action),
                            "modified multi-select click must never paste, got {action:?} (selected={selected}, count={count}, is_image={is_image}, modifier={modifier:?})"
                        );
                    }
                    assert_eq!(
                        dispatch(single, selected, count, None, is_image),
                        SelectSingle
                    );
                    assert_eq!(
                        dispatch(single, selected, count, Primary, is_image),
                        ToggleSelect
                    );
                    assert_eq!(
                        dispatch(single, selected, count, Shift, is_image),
                        RangeSelect
                    );
                    assert_eq!(
                        dispatch(single, selected, count, AdditiveCombo, is_image),
                        Noop
                    );
                    assert_eq!(
                        dispatch(single, selected, count, ShiftCombo, is_image),
                        Noop
                    );
                    assert_eq!(dispatch(single, selected, count, Other, is_image), Noop);
                }
            }
        }
    }

    /// The ordinary gesture pastes the clicked id outside multi-select. Modified
    /// paste formats require the clicked item to be the sole selected item.
    #[test]
    fn modified_paste_requires_clicked_selected_and_count_one() {
        let single = PasteClickMode::SingleClick;
        for &selected in &[true, false] {
            for &count in &[1usize, 2, 3, 5] {
                for &is_image in &[true, false] {
                    for modifier in [None, Primary, Shift, AdditiveCombo, ShiftCombo, Other] {
                        let action = dispatch(single, selected, count, modifier, is_image);
                        let expects_paste = match modifier {
                            None => count <= 1,
                            Shift => selected && count == 1,
                            Primary => selected && count == 1 && is_image,
                            AdditiveCombo | ShiftCombo | Other => false,
                        };
                        assert_eq!(
                            paste_arm(action),
                            expects_paste,
                            "unexpected paste routing: {action:?} (selected={selected}, count={count}, is_image={is_image}, modifier={modifier:?})"
                        );
                    }
                }
            }
        }
        // The single-select selected rows that must paste, spelled out.
        assert_eq!(dispatch(single, true, 1, None, false), PasteDefault);
        assert_eq!(dispatch(single, true, 1, Shift, false), PastePlain);
        assert_eq!(dispatch(single, true, 1, Primary, true), PasteBitmap);
        assert_eq!(dispatch(single, true, 1, Primary, false), Noop);
    }

    /// v2 §2.2 double-click mode regression: the pure dispatcher models the legacy
    /// single-click *selection* routing only — additive toggles, shift ranges, else
    /// single-select — and NEVER emits a Paste* arm (paste is delivered on the
    /// paired double-click event in `handle_double_click`/`double_click_paste_default`).
    /// Sweeping selection-state × count × modifier × image proves no single-click
    /// paste regression, and the legacy routing is matched one-by-one.
    #[test]
    fn double_click_dispatcher_selection_only_no_regression() {
        let dbl = PasteClickMode::DoubleClick;
        for &selected in &[true, false] {
            for &count in &[1usize, 2, 3, 5] {
                for &is_image in &[true, false] {
                    for modifier in [None, Primary, Shift, AdditiveCombo, ShiftCombo, Other] {
                        let action = dispatch(dbl, selected, count, modifier, is_image);
                        assert!(
                            !paste_arm(action),
                            "double-click dispatcher must be selection-only, got {action:?} (selected={selected}, count={count}, is_image={is_image}, modifier={modifier:?})"
                        );
                    }
                }
            }
        }
        // Legacy routing, one-by-one (bare and combo buckets).
        assert_eq!(dispatch(dbl, true, 1, None, false), SelectSingle);
        assert_eq!(dispatch(dbl, true, 1, Primary, false), ToggleSelect);
        assert_eq!(dispatch(dbl, true, 1, Shift, false), RangeSelect);
        assert_eq!(dispatch(dbl, true, 1, AdditiveCombo, false), ToggleSelect);
        assert_eq!(dispatch(dbl, true, 1, ShiftCombo, false), RangeSelect);
        assert_eq!(dispatch(dbl, true, 1, Other, false), SelectSingle);
        // Multi-select in double-click mode stays selection-only (no batch here).
        assert_eq!(dispatch(dbl, true, 3, None, false), SelectSingle);
    }

    /// v2 §2.4/§5: the combo/Other `CardModifier` buckets (Ctrl+Shift, Shift+Alt,
    /// Alt, Fn, Win/Super, and any combination) resolve to `Noop` for every
    /// selection-state × count × image combination in single-click mode — never a
    /// paste, never a candidate. Pure-resolve-layer complement to
    /// `classify_and_resolve_other_modifier_combos_never_paste`.
    #[test]
    fn combo_other_modifiers_resolve_noop_in_single_click() {
        let single = PasteClickMode::SingleClick;
        for bucket in [AdditiveCombo, ShiftCombo, Other] {
            for &(selected, count, is_image) in &[
                (true, 1usize, false),
                (true, 1, true),
                (true, 3, false),
                (true, 2, true),
                (false, 1, false),
                (false, 4, true),
            ] {
                let action = dispatch(single, selected, count, bucket, is_image);
                assert_eq!(action, Noop);
                assert!(!paste_arm(action));
            }
        }
    }

    /// v2 §2.4 exemption: a pending placeholder is excluded from the selectable
    /// set (the only click-dispatch candidates), so it never reaches the paste
    /// dispatcher and cannot be pasted. A transfer entry is NOT pending — it is
    /// selectable, reaches the dispatcher, and (being single) routes to
    /// open/download instead of paste under a no-modifier default gesture
    /// (`double_click_paste_default`).
    #[test]
    fn pending_placeholder_never_pastes_and_transfer_reaches_dispatch() {
        let mut transfer = test_item(9, 0, false);
        transfer.id = -9;
        transfer.meta_type = "transfer".to_string();
        let items = vec![pending_item(1), test_item(10, 20, false), transfer];
        let pending_flags: Vec<bool> = items.iter().map(item_is_pending).collect();
        assert_eq!(pending_flags, vec![true, false, false]);
        // Pending is excluded from the selectable/dispatch set → cannot be pasted.
        assert!(!collect_selectable_ids(&items).contains(&-1));
        // Transfer is selectable → reaches dispatch; it is not pending.
        assert!(collect_selectable_ids(&items).contains(&-9));
        assert!(item_is_pending(&items[0]));
        assert!(!item_is_pending(&items[2]));
        // No click may produce a paste arm in double-click mode (selection only).
        let dbl = PasteClickMode::DoubleClick;
        for &selected in &[true, false] {
            for &count in &[1usize, 2, 3] {
                for modifier in [None, Primary, Shift, AdditiveCombo, ShiftCombo, Other] {
                    assert!(!paste_arm(dispatch(dbl, selected, count, modifier, false)));
                }
            }
        }
    }
}
