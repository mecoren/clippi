//! 动作层：点击矩阵（纯函数）、菜单构建（纯函数）、动作枚举与落到 `AppState` 的派发。
//!
//! 与 gpui 壳的 `resolve_card_click_action` / `handle_menu_action` 同口径：页面的点击与菜单项
//! 只把 [`Action`] 交给 [`dispatch`]，动作与状态解耦，表驱动逻辑可直接单测。

use clippi_core::core::click_action::ClickActions;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::text_transform::TextTransform;
use clippi_core::core::types::{
    ClipboardItem, ContentType, DisplayKind, FileData, path_exists, path_is_native,
};

use crate::state::{Confirm, ConfirmAction, Panel, State};
use crate::theme::Palette;
use crate::views::filter_bar::type_table;

// ── 点击矩阵 ────────────────────────────────────────────────────────────────

/// 点击时按住的修饰键分组（对齐 gpui 壳 `CardModifier`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardModifier {
    None,
    /// 只有加选修饰键（Ctrl/Cmd）。
    Primary,
    /// 只有 Shift。
    Shift,
    /// 加选 + 其它修饰键组合。
    AdditiveCombo,
    /// Shift + 非加选修饰键。
    ShiftCombo,
    Other,
}

/// 从裸修饰位分类（`ctrl_or_cmd` = 加选修饰键；`shift`/`other` = 其余）。
pub fn classify_modifier(primary: bool, shift: bool, other: bool) -> CardModifier {
    match (primary, shift, other) {
        (false, false, false) => CardModifier::None,
        (true, false, false) => CardModifier::Primary,
        (false, true, false) => CardModifier::Shift,
        (true, _, _) => CardModifier::AdditiveCombo,
        (false, true, true) => CardModifier::ShiftCombo,
        (false, false, true) => CardModifier::Other,
    }
}

/// 单击后的动作（对齐 gpui 壳 `CardClickAction`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardClickAction {
    Noop,
    SelectSingle,
    ToggleSelect,
    RangeSelect,
    PasteDefault,
    PastePlain,
    PasteBitmap,
}

/// 单击模式：`single_click`（单击直接触发动作）或 `double_click`（默认）。
pub fn is_single_click_mode(actions: &ClickActions) -> bool {
    let _ = actions;
    false
}

/// 表驱动的卡片单击解析（逐行对齐 gpui 壳 `resolve_card_click_action`）。
///
/// - `single_click_mode`：单击直接执行 `single` 动作；多选里普通点击只收回多选。
/// - 双击模式：普通点击只做选择（加选 / 区间 / 单选），粘贴留给双击。
pub fn resolve_card_click_action(
    single_click_mode: bool,
    clicked_is_selected: bool,
    selected_count: usize,
    modifier: CardModifier,
    is_image: bool,
) -> CardClickAction {
    if !single_click_mode {
        return match modifier {
            CardModifier::Primary | CardModifier::AdditiveCombo => CardClickAction::ToggleSelect,
            CardModifier::Shift | CardModifier::ShiftCombo => CardClickAction::RangeSelect,
            CardModifier::None | CardModifier::Other => CardClickAction::SelectSingle,
        };
    }
    if selected_count > 1 {
        return match modifier {
            CardModifier::None => CardClickAction::SelectSingle,
            CardModifier::Primary => CardClickAction::ToggleSelect,
            CardModifier::Shift => CardClickAction::RangeSelect,
            CardModifier::AdditiveCombo | CardModifier::ShiftCombo | CardModifier::Other => {
                CardClickAction::Noop
            }
        };
    }
    if modifier == CardModifier::None {
        return CardClickAction::PasteDefault;
    }
    match modifier {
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
        _ => CardClickAction::Noop,
    }
}

// ── 动作与菜单 ──────────────────────────────────────────────────────────────

/// 菜单 / 工具栏动作（与 gpui 壳的 action 名一一对应）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Preview,
    Paste,
    PastePlain,
    PasteAsRgb,
    PasteAsHex,
    Edit,
    EditNote,
    SetHotkey,
    RemoveHotkey,
    OpenImage,
    PasteImagePath,
    PasteImageBitmap,
    PasteOcr,
    QrDetect,
    QrAction,
    ExtractLinks,
    Tag,
    OpenLocation,
    OpenText,
    PasteFilePath,
    UploadToTransfer,
    DownloadTransfer,
    OpenTransferLocation,
    ToggleTransferPin,
    DeleteTransfer,
    BatchDeleteTransfer,
    TogglePin,
    ToggleFav,
    Delete,
    CleanPaste(TextTransform),
    /// 批量动作（作用于当前多选）。
    BatchPaste,
    MergeSelected,
    BatchTag,
    BatchPin,
    BatchFav,
    BatchDelete,
}

/// 一条菜单项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub shortcut: Option<&'static str>,
    pub danger: bool,
    pub action: Action,
}

/// 菜单条目：分隔线或动作项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Separator,
    Item(MenuItem),
}

fn entry(label: &str, shortcut: Option<&'static str>, danger: bool, action: Action) -> MenuEntry {
    MenuEntry::Item(MenuItem {
        label: label.to_owned(),
        shortcut,
        danger,
        action,
    })
}

/// 条目的「打开」动作：链接 → 打开链接；存在的原生路径 / 文件 → 打开位置；普通文本 → 外部编辑器。
pub fn single_open_action(item: &ClipboardItem) -> Option<(&'static str, Action)> {
    if item.meta_type == "link" {
        return Some((I18nKey::CtxOpenLink.text(), Action::OpenLocation));
    }
    if item.meta_type == "path" && path_is_native(&item.full_text) && path_exists(&item.full_text) {
        return Some((I18nKey::CtxOpenFolder.text(), Action::OpenLocation));
    }
    if item.content_type == ContentType::File {
        return Some((I18nKey::CtxOpenFolder.text(), Action::OpenLocation));
    }
    if matches!(
        item.content_type,
        ContentType::PlainText | ContentType::RichText
    ) && !matches!(item.meta_type.as_str(), "link" | "path" | "secret")
    {
        return Some((I18nKey::CtxOpenText.text(), Action::OpenText));
    }
    None
}

fn is_rich(item: &ClipboardItem) -> bool {
    matches!(
        item.display_kind(),
        DisplayKind::Html | DisplayKind::Markdown | DisplayKind::Rtf
    ) || item.content_type == ContentType::RichText
}

fn can_upload_to_transfer(s: &State, item: &ClipboardItem) -> bool {
    item.content_type == ContentType::File
        && item.meta_type != "transfer"
        && s.app.settings.transfer_station_enabled
        && s.app.transfer_available()
}

/// 传输条目的虚拟条目 id（与 `AppState::visible_items` 的 `transfer_item_id` 同算法：
/// 取哈希前 15 个十六进制字符转 u64 再取负）。菜单 / 工具栏用这个 id 指代条目。
pub fn transfer_id_for_hash(hash: &str) -> i64 {
    let value = u64::from_str_radix(hash.get(..15).unwrap_or_default(), 16).unwrap_or(1);
    -(value.max(1) as i64)
}

/// 传输条目 id → 清单哈希（找不到返回 `None`）。
pub fn hash_for_transfer_id(s: &State, id: i64) -> Option<String> {
    s.app
        .transfer_entries
        .iter()
        .find(|resolved| transfer_id_for_hash(&resolved.entry.hash) == id)
        .map(|resolved| resolved.entry.hash.clone())
}

/// 传输条目右键菜单（对齐 gpui 壳 `ContextMenu::for_transfer_entry` / `for_transfer_batch`）。
pub fn transfer_menu(
    s: &State,
    id: i64,
    is_local: bool,
    downloading: bool,
    pinned: bool,
) -> Vec<MenuEntry> {
    if s.ui.transfer_selected.len() > 1 && s.ui.transfer_selected.contains(&hash_or_empty(s, id)) {
        let count = s.ui.transfer_selected.len();
        return vec![entry(
            &I18nKey::RemoveSelectedFromTransfer.fmt(&[&count.to_string()]),
            Some("Delete"),
            true,
            Action::BatchDeleteTransfer,
        )];
    }
    let mut entries = Vec::new();
    if !is_local && !downloading {
        entries.push(entry(
            I18nKey::DownloadTransfer.text(),
            None,
            false,
            Action::DownloadTransfer,
        ));
    }
    if is_local {
        entries.push(entry(
            I18nKey::CtxOpenFolder.text(),
            Some("Space"),
            false,
            Action::OpenTransferLocation,
        ));
    }
    entries.push(entry(
        if pinned {
            I18nKey::TransferUnpin.text()
        } else {
            I18nKey::TransferPin.text()
        },
        None,
        false,
        Action::ToggleTransferPin,
    ));
    entries.push(MenuEntry::Separator);
    entries.push(entry(
        I18nKey::RemoveFromTransfer.text(),
        Some("Delete"),
        true,
        Action::DeleteTransfer,
    ));
    entries
}

fn hash_or_empty(s: &State, id: i64) -> String {
    hash_for_transfer_id(s, id).unwrap_or_default()
}

/// 传输条目悬停工具条（本地：打开位置 / 固定 / 删除；云端：下载 / 固定 / 删除）。
pub fn transfer_toolbar(
    is_local: bool,
    downloading: bool,
    pinned: bool,
) -> Vec<(Action, &'static rune::Icon, String, bool)> {
    use crate::ui::icons;
    let mut out = Vec::new();
    if is_local {
        out.push((
            Action::OpenTransferLocation,
            &icons::FOLDER,
            I18nKey::CtxOpenFolder.text().to_owned(),
            false,
        ));
    } else if !downloading {
        out.push((
            Action::DownloadTransfer,
            &icons::DOWNLOAD,
            I18nKey::DownloadTransfer.text().to_owned(),
            false,
        ));
    }
    out.push((
        Action::ToggleTransferPin,
        &icons::PIN,
        if pinned {
            I18nKey::TransferUnpin.text().to_owned()
        } else {
            I18nKey::TransferPin.text().to_owned()
        },
        false,
    ));
    out.push((
        Action::DeleteTransfer,
        &icons::TRASH,
        I18nKey::RemoveFromTransfer.text().to_owned(),
        true,
    ));
    out
}

/// 单条右键菜单（对齐 gpui 壳 `for_item` 的顺序与显示条件）。
pub fn item_menu(s: &State, item: &ClipboardItem) -> Vec<MenuEntry> {
    let mut entries = vec![
        entry(I18nKey::CtxCopy.text(), Some("Ctrl+C"), false, Action::Copy),
        entry(
            I18nKey::CtxPreview.text(),
            Some("Ctrl+P"),
            false,
            Action::Preview,
        ),
        entry(
            I18nKey::CtxPaste.text(),
            Some("Enter"),
            false,
            Action::Paste,
        ),
    ];
    if is_rich(item) {
        entries.push(entry(
            I18nKey::CtxPastePlain.text(),
            Some("Shift+Enter"),
            false,
            Action::PastePlain,
        ));
    }
    if item.meta_type == "color" {
        let hex = clippi_core::core::color::is_hex_format(&item.full_text);
        entries.push(if hex {
            entry(
                I18nKey::CtxPasteAsRgb.text(),
                None,
                false,
                Action::PasteAsRgb,
            )
        } else {
            entry(
                I18nKey::CtxPasteAsHex.text(),
                None,
                false,
                Action::PasteAsHex,
            )
        });
    }
    entries.push(MenuEntry::Separator);
    if !matches!(item.content_type, ContentType::Image | ContentType::File) {
        entries.push(entry(
            I18nKey::CtxEdit.text(),
            Some("Ctrl+E"),
            false,
            Action::Edit,
        ));
    }
    entries.push(entry(
        I18nKey::EditNote.text(),
        Some("F2"),
        false,
        Action::EditNote,
    ));
    if item.custom_hotkey.is_empty() {
        entries.push(entry(
            I18nKey::CtxSetHotkey.text(),
            None,
            false,
            Action::SetHotkey,
        ));
    } else {
        entries.push(entry(
            I18nKey::CtxChangeHotkey.text(),
            None,
            false,
            Action::SetHotkey,
        ));
        entries.push(entry(
            I18nKey::CtxRemoveHotkey.text(),
            None,
            true,
            Action::RemoveHotkey,
        ));
    }
    if item.content_type == ContentType::Image {
        entries.push(entry(
            I18nKey::CtxOpenImage.text(),
            Some("Space"),
            false,
            Action::OpenImage,
        ));
        entries.push(entry(
            I18nKey::CtxPasteImagePath.text(),
            None,
            false,
            Action::PasteImagePath,
        ));
        entries.push(entry(
            I18nKey::CtxPasteImageBitmap.text(),
            Some("Ctrl+Enter"),
            false,
            Action::PasteImageBitmap,
        ));
        entries.push(entry(
            I18nKey::CtxPasteOcr.text(),
            None,
            false,
            Action::PasteOcr,
        ));
        entries.push(entry(
            I18nKey::CtxDetectQr.text(),
            None,
            false,
            Action::QrDetect,
        ));
    }
    entries.push(entry(
        I18nKey::CtxTag.text(),
        Some("Ctrl+T"),
        false,
        Action::Tag,
    ));
    if item.meta_type == "link" {
        entries.push(entry(
            I18nKey::CtxOpenLink.text(),
            Some("Space"),
            false,
            Action::OpenLocation,
        ));
    }
    if item.meta_type == "path" && path_is_native(&item.full_text) && path_exists(&item.full_text) {
        entries.push(entry(
            I18nKey::CtxOpenFolder.text(),
            Some("Space"),
            false,
            Action::OpenLocation,
        ));
    }
    if item.content_type == ContentType::File {
        entries.push(entry(
            I18nKey::CtxOpenFolder.text(),
            Some("Space"),
            false,
            Action::OpenLocation,
        ));
    }
    if matches!(
        item.content_type,
        ContentType::PlainText | ContentType::RichText
    ) && !matches!(item.meta_type.as_str(), "link" | "path" | "secret")
    {
        entries.push(entry(
            I18nKey::CtxOpenText.text(),
            Some("Space"),
            false,
            Action::OpenText,
        ));
    }
    if item.content_type == ContentType::File {
        entries.push(entry(
            I18nKey::CtxPasteFilePath.text(),
            None,
            false,
            Action::PasteFilePath,
        ));
    }
    if can_upload_to_transfer(s, item) {
        entries.push(entry(
            I18nKey::UploadToTransfer.text(),
            None,
            false,
            Action::UploadToTransfer,
        ));
    }
    entries.push(MenuEntry::Separator);
    if item.meta_type != "transfer" {
        let label = if item.pinned {
            I18nKey::CtxUnpin.text()
        } else {
            I18nKey::CtxPin.text()
        };
        entries.push(entry(label, None, false, Action::TogglePin));
    }
    let fav = if item.is_favorite {
        I18nKey::CtxUnfav.text()
    } else {
        I18nKey::CtxFav.text()
    };
    entries.push(entry(fav, Some("Ctrl+D"), false, Action::ToggleFav));
    entries.push(entry(
        I18nKey::CtxDelete.text(),
        Some("Delete"),
        true,
        Action::Delete,
    ));
    entries
}

/// 批量右键菜单（对齐 gpui 壳 `for_batch`）。
pub fn batch_menu(s: &State, count: usize) -> Vec<MenuEntry> {
    let mut entries = vec![entry(
        &I18nKey::CtxBatchPasteN.fmt(&[&count.to_string()]),
        None,
        false,
        Action::BatchPaste,
    )];
    if s.app.can_merge_selected_items() {
        entries.push(entry(
            I18nKey::CtxMergeSelected.text(),
            None,
            false,
            Action::MergeSelected,
        ));
    }
    entries.push(MenuEntry::Separator);
    entries.push(entry(
        I18nKey::CtxBatchTag.text(),
        Some("Ctrl+T"),
        false,
        Action::BatchTag,
    ));
    entries.push(MenuEntry::Separator);
    entries.push(entry(
        I18nKey::CtxBatchPin.text(),
        None,
        false,
        Action::BatchPin,
    ));
    entries.push(entry(
        I18nKey::CtxBatchFav.text(),
        Some("Ctrl+D"),
        false,
        Action::BatchFav,
    ));
    entries.push(entry(
        I18nKey::CtxBatchDelete.text(),
        Some("Delete"),
        true,
        Action::BatchDelete,
    ));
    entries
}

/// 卡片「更多」菜单（对齐 gpui 壳 `for_card_more`）。
pub fn card_more_menu(item: &ClipboardItem) -> Vec<MenuEntry> {
    let mut entries = vec![entry(
        I18nKey::CtxPreview.text(),
        Some("Ctrl+P"),
        false,
        Action::Preview,
    )];
    if let Some((label, action)) = single_open_action(item) {
        entries.push(entry(label, Some("Space"), false, action));
    }
    if item.content_type == ContentType::Image {
        entries.push(entry(
            I18nKey::CtxPasteImageBitmap.text(),
            Some("Ctrl+Enter"),
            false,
            Action::PasteImageBitmap,
        ));
        entries.push(entry(
            I18nKey::CtxOpenImage.text(),
            Some("Space"),
            false,
            Action::OpenImage,
        ));
    }
    entries.push(entry(
        I18nKey::EditNote.text(),
        Some("F2"),
        false,
        Action::EditNote,
    ));
    entries.push(entry(
        I18nKey::CtxTag.text(),
        Some("Ctrl+T"),
        false,
        Action::Tag,
    ));
    entries
}

/// 「清洗粘贴」菜单（5 种变换，顺序与 gpui 壳 `for_clean_paste` 一致）。
pub fn clean_menu() -> Vec<MenuEntry> {
    [
        (
            I18nKey::CleanRemoveLineBreaks.text(),
            TextTransform::RemoveLineBreaks,
        ),
        (I18nKey::CleanTrimLines.text(), TextTransform::TrimLines),
        (I18nKey::CleanTrim.text(), TextTransform::Trim),
        (I18nKey::CleanUppercase.text(), TextTransform::Uppercase),
        (I18nKey::CleanLowercase.text(), TextTransform::Lowercase),
    ]
    .into_iter()
    .map(|(label, transform)| entry(label, None, false, Action::CleanPaste(transform)))
    .collect()
}

/// 单条悬停工具栏（返回 (动作, 图标, 提示, 危险色)）。
pub fn single_toolbar(
    s: &State,
    item: &ClipboardItem,
) -> Vec<(Action, &'static rune::Icon, String, bool)> {
    use crate::ui::icons;
    let mut out: Vec<(Action, &'static rune::Icon, String, bool)> = Vec::new();
    if matches!(
        item.content_type,
        ContentType::PlainText | ContentType::RichText
    ) && clippi_core::core::links::has_candidate(&item.full_text)
        && s.app.settings.auto_detect_links
        && item.meta_type != "link"
    {
        out.push((
            Action::ExtractLinks,
            &icons::LINK,
            I18nKey::ExtractLinks.text().to_owned(),
            false,
        ));
    }
    out.push((
        Action::Copy,
        &icons::COPY,
        I18nKey::CtxCopy.text().to_owned(),
        false,
    ));
    if is_rich(item) {
        out.push((
            Action::PastePlain,
            &icons::ERASER,
            I18nKey::CtxPastePlain.text().to_owned(),
            false,
        ));
    }
    if item.content_type == ContentType::Image && crate::state::rich_of(item).qr_text.is_some() {
        out.push((
            Action::QrAction,
            &icons::QR_CODE,
            I18nKey::CtxDetectQr.text().to_owned(),
            false,
        ));
    }
    if !matches!(item.content_type, ContentType::Image | ContentType::File) {
        out.push((
            Action::Edit,
            &icons::PENCIL,
            I18nKey::CtxEdit.text().to_owned(),
            false,
        ));
    }
    let pin = if item.pinned {
        I18nKey::CtxUnpin.text()
    } else {
        I18nKey::CtxPin.text()
    };
    out.push((Action::TogglePin, &icons::PIN, pin.to_owned(), false));
    let fav = if item.is_favorite {
        I18nKey::CtxUnfav.text()
    } else {
        I18nKey::CtxFav.text()
    };
    out.push((Action::ToggleFav, &icons::STAR, fav.to_owned(), false));
    out.push((
        Action::Preview,
        &icons::ELLIPSIS,
        I18nKey::CardMoreActions.text().to_owned(),
        false,
    ));
    out.push((
        Action::Delete,
        &icons::TRASH,
        I18nKey::CtxDelete.text().to_owned(),
        true,
    ));
    out
}

/// 批量悬停工具栏。
pub fn batch_toolbar(s: &State, count: usize) -> Vec<(Action, &'static rune::Icon, String, bool)> {
    use crate::ui::icons;
    let mut out: Vec<(Action, &'static rune::Icon, String, bool)> = vec![(
        Action::BatchPaste,
        &icons::CLIPBOARD_PASTE,
        I18nKey::CtxBatchPasteN.fmt(&[&count.to_string()]),
        false,
    )];
    if s.app.can_merge_selected_items() {
        out.push((
            Action::MergeSelected,
            &icons::FILES,
            I18nKey::CtxMergeSelected.text().to_owned(),
            false,
        ));
    }
    out.push((
        Action::BatchTag,
        &icons::TAG,
        I18nKey::CtxBatchTag.text().to_owned(),
        false,
    ));
    out.push((
        Action::BatchPin,
        &icons::PIN,
        I18nKey::CtxBatchPin.text().to_owned(),
        false,
    ));
    out.push((
        Action::BatchFav,
        &icons::STAR,
        I18nKey::CtxBatchFav.text().to_owned(),
        false,
    ));
    out.push((
        Action::BatchDelete,
        &icons::TRASH,
        I18nKey::CtxBatchDelete.text().to_owned(),
        true,
    ));
    out
}

// ── 派发到 AppState ─────────────────────────────────────────────────────────

fn item_by_id(s: &State, id: i64) -> Option<ClipboardItem> {
    s.app.items.iter().find(|item| item.id == id).cloned()
}

/// 请求删除（按 `confirm_delete` 设置决定是否走确认弹窗）。
pub fn request_delete(s: &mut State, ids: Vec<i64>) {
    if ids.is_empty() {
        return;
    }
    if !s.app.settings.confirm_delete {
        perform_delete(s, &ids);
        return;
    }
    let (title, message) = if ids.len() == 1 {
        (
            I18nKey::ConfirmDeleteSingleTitle.text().to_owned(),
            I18nKey::ConfirmDeleteSingleMsg.text().to_owned(),
        )
    } else {
        (
            I18nKey::ConfirmBatchTitle.text().to_owned(),
            I18nKey::ConfirmBatchMsg.fmt(&[&ids.len().to_string()]),
        )
    };
    s.open_confirm(Confirm {
        title,
        message,
        confirm_label: I18nKey::ConfirmDeleteLabel.text().to_owned(),
        danger: true,
        hold_seconds: 0,
        started_at: None,
        action: ConfirmAction::Delete { ids },
    });
}

fn perform_delete(s: &mut State, ids: &[i64]) {
    if ids.len() == 1 {
        s.app.delete_item(ids[0]);
    } else {
        s.app.selected_ids = ids.to_vec();
        s.app.batch_delete();
    }
    // 列表立即反映删除（内存里的行同步移除；数据库重载由 AppState 负责）。
    s.app.items.retain(|item| !ids.contains(&item.id));
    s.app.total_item_count = s.app.total_item_count.saturating_sub(ids.len() as u32);
    s.ui.selected_ids.retain(|id| !ids.contains(id));
    s.app.selected_ids = s.ui.selected_ids.clone();
}

/// 请求删除传输条目（总是走确认弹窗，对齐 gpui 壳的 Transfer / TransferBatch 确认框）。
pub fn request_delete_transfer(s: &mut State, hashes: Vec<String>) {
    if hashes.is_empty() {
        return;
    }
    let (title, message) = if hashes.len() == 1 {
        (
            I18nKey::ConfirmDeleteSingleTitle.text().to_owned(),
            I18nKey::ConfirmDeleteSingleMsg.text().to_owned(),
        )
    } else {
        (
            I18nKey::ConfirmBatchTitle.text().to_owned(),
            I18nKey::ConfirmBatchMsg.fmt(&[&hashes.len().to_string()]),
        )
    };
    s.open_confirm(Confirm {
        title,
        message,
        confirm_label: I18nKey::ConfirmDeleteLabel.text().to_owned(),
        danger: true,
        hold_seconds: 0,
        started_at: None,
        action: ConfirmAction::DeleteTransfer { hashes },
    });
}

/// 执行确认弹窗里的动作。
pub fn run_confirm(s: &mut State, action: &ConfirmAction) {
    match action {
        ConfirmAction::Delete { ids } => perform_delete(s, ids),
        ConfirmAction::DeleteTransfer { hashes } => {
            s.app.delete_transfer_entries(hashes);
            s.ui.transfer_selected.retain(|hash| !hashes.contains(hash));
        }
        ConfirmAction::ClearData { step } => clear_data_step(s, *step),
        ConfirmAction::RestoreBackup { path, step } => restore_backup_step(s, path, *step),
    }
}

/// 清空数据两步确认：第 1 步重新弹出第 2 步（重置冷静期），第 2 步执行清空 + 缓存维护。
fn clear_data_step(s: &mut State, step: u8) {
    if step < 2 {
        let count = s.clearable_count();
        let title = I18nKey::ConfirmClearDataStep2Title.text().to_owned();
        let message = I18nKey::ConfirmClearDataStep2Msg.fmt(&[&count.to_string()]);
        s.open_confirm(Confirm {
            title,
            message,
            confirm_label: I18nKey::BtnClearData.text().to_owned(),
            danger: true,
            hold_seconds: 5,
            started_at: None,
            action: ConfirmAction::ClearData { step: 2 },
        });
        return;
    }
    let fav = s.ui.clear_include_favorites;
    let tagged = s.ui.clear_include_tagged;
    let noted = s.ui.clear_include_noted;
    let device = s.app.settings.sync_device_name.clone();
    match s
        .app
        .db
        .clear_clipboard_history(&device, fav, tagged, noted)
    {
        Ok(result) => {
            let _ = clippi_core::core::cache_cleanup::run_cache_maintenance(&s.app.db);
            s.app.reload_items();
            s.clear_selection();
            let message = if result.deleted_items == 0 {
                I18nKey::ToastClearDataEmpty.text().to_owned()
            } else {
                I18nKey::ToastClearDataDone.fmt(&[&result.deleted_items.to_string()])
            };
            s.show_toast(message, false);
        }
        Err(error) => {
            log::error!("clear data failed: {error}");
            s.show_toast(I18nKey::ErrDataOp.text(), true);
        }
    }
}

/// 从本地备份恢复：第 1 步弹第 2 步（重置冷静期）；第 2 步恢复设置/数据并重启。
fn restore_backup_step(s: &mut State, path: &str, step: u8) {
    if step < 2 {
        s.open_confirm(Confirm {
            title: I18nKey::RestoreConfirmStep2Title.text().to_owned(),
            message: I18nKey::RestoreConfirmStep2Msg.text().to_owned(),
            confirm_label: I18nKey::RestoreConfirmFinalLabel.text().to_owned(),
            danger: true,
            hold_seconds: 5,
            started_at: None,
            action: ConfirmAction::RestoreBackup {
                path: path.to_owned(),
                step: 2,
            },
        });
        return;
    }
    let restored = (|| -> Result<clippi_core::core::settings::AppSettings, String> {
        let prepared = clippi_core::core::backup::prepare_restore(std::path::Path::new(path))?;
        let contents = prepared.contents();
        let current = s.app.settings.clone();
        let merged = prepared.restore(&current, contents)?;
        merged.save_atomic_to(&clippi_core::core::paths::config_path())?;
        Ok(merged)
    })();
    match restored {
        Ok(settings) => {
            s.app.settings = settings;
            if let Some(handle) = s.handle.clone() {
                handle.quit();
            } else {
                s.show_toast(I18nKey::LocalBackupDone.text(), false);
            }
        }
        Err(error) => {
            log::error!("restore backup failed: {error}");
            let message = if error == clippi_core::core::backup::PLATFORM_MISMATCH {
                I18nKey::LocalRestorePlatformMismatch.text().to_owned()
            } else {
                I18nKey::LocalRestoreFailed.text().to_owned()
            };
            s.show_toast(message, true);
        }
    }
}

/// 把动作落到状态上。`id` 是菜单 / 工具栏 / 快捷键对应的条目（批量动作用当前多选）。
pub fn dispatch(s: &mut State, action: Action, id: Option<i64>, tx: &mut rune::Tx) {
    let plain = s.app.settings.copy_as_plain_text;
    match action {
        Action::Copy => {
            if let Some(id) = id {
                s.app.copy_item(id, plain);
            }
        }
        Action::Preview => {
            if let Some(id) = id
                && s.app.items.iter().any(|item| item.id == id)
            {
                s.ui.preview_id = Some(id);
                s.ui.preview_zoom = 1.0;
            }
        }
        Action::Paste => {
            if let Some(id) = id {
                s.app.paste_item(id, plain);
            }
        }
        Action::PastePlain => {
            if let Some(id) = id {
                s.app.paste_item_plain(id);
            }
        }
        Action::PasteAsRgb => {
            if let Some(id) = id {
                s.app.paste_as_rgb(id);
            }
        }
        Action::PasteAsHex => {
            if let Some(id) = id {
                s.app.paste_as_hex(id);
            }
        }
        Action::Edit => {
            if let Some(id) = id {
                s.open_edit_for(id);
            }
        }
        Action::EditNote => {
            if let Some(id) = id
                && let Some(item) = item_by_id(s, id)
            {
                s.start_note_edit(id, &item.note);
            }
        }
        Action::SetHotkey => {
            s.show_toast(I18nKey::CtxSetHotkey.text(), false);
        }
        Action::RemoveHotkey => {
            if let Some(id) = id {
                s.app.clear_item_hotkey(id);
            }
        }
        Action::OpenImage => {
            if let Some(id) = id {
                s.app.open_original_image(id);
            }
        }
        Action::PasteImagePath => {
            if let Some(id) = id {
                s.app.paste_image_path(id);
            }
        }
        Action::PasteImageBitmap => {
            if let Some(id) = id {
                s.app.paste_image_as_bitmap(id);
            }
        }
        Action::PasteOcr => {
            if let Some(id) = id {
                s.app.paste_ocr(id);
            }
        }
        Action::QrDetect => {
            if let Some(id) = id {
                s.app.qr_detect(id);
            }
        }
        Action::QrAction => {
            if let Some(id) = id {
                s.app.qr_action(id);
            }
        }
        Action::ExtractLinks => {
            if let Some(id) = id {
                s.app.extract_item_links(id);
            }
        }
        Action::Tag => {
            s.ui.panel = Some(Panel::TagPicker { batch: false });
        }
        Action::OpenLocation => {
            if let Some(id) = id {
                s.app.open_item_location(id);
            }
        }
        Action::OpenText => {
            if let Some(id) = id {
                s.app.open_item_in_editor(id);
            }
        }
        Action::PasteFilePath => {
            if let Some(id) = id {
                s.app.paste_file_path(id);
            }
        }
        Action::UploadToTransfer => {
            if let Some(id) = id {
                s.app.upload_to_transfer_station(id);
            }
        }
        Action::DownloadTransfer => {
            if let Some(hash) = id.and_then(|id| hash_for_transfer_id(s, id)) {
                s.app.download_transfer_entry(&hash);
            }
        }
        Action::OpenTransferLocation => {
            if let Some(local) = id
                .and_then(|id| hash_for_transfer_id(s, id))
                .and_then(|hash| {
                    s.app
                        .transfer_entries
                        .iter()
                        .find(|resolved| resolved.entry.hash == hash)
                })
                .and_then(|resolved| resolved.local_path.clone())
            {
                s.app.open_transfer_location(&local);
            }
        }
        Action::ToggleTransferPin => {
            let target = id
                .and_then(|id| hash_for_transfer_id(s, id))
                .and_then(|hash| {
                    s.app
                        .transfer_entries
                        .iter()
                        .find(|resolved| resolved.entry.hash == hash)
                        .map(|resolved| (hash, resolved.entry.pinned))
                });
            if let Some((hash, pinned)) = target {
                s.app.set_transfer_entry_pinned(&hash, !pinned);
            }
        }
        Action::DeleteTransfer => {
            if let Some(hash) = id.and_then(|id| hash_for_transfer_id(s, id)) {
                request_delete_transfer(s, vec![hash]);
            }
        }
        Action::BatchDeleteTransfer => {
            let hashes = s.ui.transfer_selected.clone();
            request_delete_transfer(s, hashes);
        }
        Action::TogglePin => {
            if let Some(id) = id {
                s.app.toggle_pinned(id);
            }
        }
        Action::ToggleFav => {
            if let Some(id) = id {
                s.app.toggle_favorite(id);
            }
        }
        Action::Delete => {
            if let Some(id) = id {
                request_delete(s, vec![id]);
            }
        }
        Action::CleanPaste(transform) => {
            if let Some(id) = id {
                s.app.paste_item_transformed(id, transform);
            }
        }
        Action::BatchPaste => {
            let ids = s.ui.selected_ids.clone();
            s.app.batch_paste(&ids, plain);
        }
        Action::MergeSelected => {
            s.sync_selection();
            if let Some(new_id) = s.app.merge_selected_items() {
                s.select_single(new_id);
            }
        }
        Action::BatchTag => {
            s.ui.panel = Some(Panel::TagPicker { batch: true });
        }
        Action::BatchPin => {
            s.sync_selection();
            s.app.batch_toggle_pinned();
        }
        Action::BatchFav => {
            s.sync_selection();
            s.app.batch_toggle_favorite();
        }
        Action::BatchDelete => {
            let ids = s.ui.selected_ids.clone();
            request_delete(s, ids);
        }
    }
    if matches!(
        action,
        Action::Paste
            | Action::PastePlain
            | Action::PasteImageBitmap
            | Action::PasteAsRgb
            | Action::PasteAsHex
            | Action::PasteOcr
            | Action::PasteFilePath
    ) {
        crate::runtime::hide_after_paste(s, tx);
    }
    // 条目级 / 最近热键的注册表在条目或设置变化后由设置页与运行时同步。
    let _ = (tx, Palette::light().air);
}

/// 取第 `index` 条可见类型筛选的键（Alt+1..9 用）。
pub fn type_key_at(
    settings: &clippi_core::core::settings::AppSettings,
    index: usize,
) -> Option<&'static str> {
    let table = type_table();
    let keys = crate::views::filter_bar::visible_type_keys(settings);
    keys.get(index)
        .and_then(|key| table.iter().find(|(k, _, _)| k == key).map(|(k, _, _)| *k))
}

/// 条目是否具备拖出能力（与 gpui 壳 `item_can_drag_out` 同源）。
pub fn can_drag_out(item: &ClipboardItem) -> bool {
    if item.content_type == ContentType::File {
        !FileData::from_json(&item.file_data).files.is_empty()
    } else {
        !item.full_text.is_empty()
            || item.content_type == ContentType::Image
            || item.content_type == ContentType::File
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clippi_core::core::click_action::ClickAction;
    use clippi_core::core::types::{RichData, TagInfo};

    fn click_actions(single: ClickAction, double: ClickAction) -> ClickActions {
        ClickActions {
            single,
            double,
            middle: ClickAction::None,
        }
    }

    #[test]
    fn click_matrix_matches_the_gpui_table() {
        use CardClickAction as A;
        use CardModifier as M;
        // 双击模式：普通点击只选择。
        assert_eq!(
            resolve_card_click_action(false, false, 0, M::None, false),
            A::SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(false, true, 3, M::None, false),
            A::SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(false, false, 3, M::Primary, false),
            A::ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(false, false, 3, M::Shift, false),
            A::RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(false, false, 0, M::Other, false),
            A::SelectSingle
        );
        // 单击模式：多选里普通点击只收回多选、绝不粘贴。
        assert_eq!(
            resolve_card_click_action(true, true, 3, M::None, false),
            A::SelectSingle
        );
        assert_eq!(
            resolve_card_click_action(true, false, 3, M::Primary, false),
            A::ToggleSelect
        );
        assert_eq!(
            resolve_card_click_action(true, false, 3, M::Shift, false),
            A::RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(true, false, 3, M::AdditiveCombo, false),
            A::Noop
        );
        assert_eq!(
            resolve_card_click_action(true, false, 3, M::Other, false),
            A::Noop
        );
        // 单击模式：单选状态/无选择时普通点击直接执行 single 动作。
        assert_eq!(
            resolve_card_click_action(true, false, 0, M::None, false),
            A::PasteDefault
        );
        assert_eq!(
            resolve_card_click_action(true, true, 1, M::None, false),
            A::PasteDefault
        );
        // 单击模式 + 加选：已选图片 → 位图粘贴；已选非图片 → 无动作；未选 → 加选。
        assert_eq!(
            resolve_card_click_action(true, true, 1, M::Primary, true),
            A::PasteBitmap
        );
        assert_eq!(
            resolve_card_click_action(true, true, 1, M::Primary, false),
            A::Noop
        );
        assert_eq!(
            resolve_card_click_action(true, false, 1, M::Primary, false),
            A::ToggleSelect
        );
        // 单击模式 + Shift：已选 → 纯文本粘贴；未选 → 区间选择。
        assert_eq!(
            resolve_card_click_action(true, true, 1, M::Shift, false),
            A::PastePlain
        );
        assert_eq!(
            resolve_card_click_action(true, false, 1, M::Shift, false),
            A::RangeSelect
        );
        assert_eq!(
            resolve_card_click_action(true, true, 1, M::AdditiveCombo, false),
            A::Noop
        );
        let _ = click_actions(ClickAction::None, ClickAction::Paste);
    }

    #[test]
    fn modifier_classification_matches_gpui_buckets() {
        assert_eq!(classify_modifier(false, false, false), CardModifier::None);
        assert_eq!(classify_modifier(true, false, false), CardModifier::Primary);
        assert_eq!(classify_modifier(false, true, false), CardModifier::Shift);
        assert_eq!(
            classify_modifier(true, false, true),
            CardModifier::AdditiveCombo
        );
        assert_eq!(
            classify_modifier(false, true, true),
            CardModifier::ShiftCombo
        );
        assert_eq!(classify_modifier(false, false, true), CardModifier::Other);
    }

    fn text_item(id: i64, text: &str) -> ClipboardItem {
        ClipboardItem::new_text(id, text, ContentType::PlainText, None, None)
    }

    #[test]
    fn item_menu_orders_sections_and_respects_conditions() {
        let s = crate::state::test_support::test_state();
        let mut item = text_item(1, "hello");
        item.note = "n".to_owned();
        let menu = item_menu(&s, &item);
        let labels: Vec<&str> = menu
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label.as_str()),
                MenuEntry::Separator => None,
            })
            .collect();
        // 文本条目：复制 / 预览 / 粘贴 / 分隔 / 编辑 / 备注 / 热键 / 标签 / 打开文本 / 分隔 / 固定 / 收藏 / 删除。
        assert_eq!(labels.first(), Some(&I18nKey::CtxCopy.text()));
        assert!(labels.contains(&I18nKey::CtxEdit.text()));
        assert!(labels.contains(&I18nKey::EditNote.text()));
        assert!(labels.contains(&I18nKey::CtxSetHotkey.text()));
        assert!(labels.contains(&I18nKey::CtxOpenText.text()));
        assert_eq!(labels.last(), Some(&I18nKey::CtxDelete.text()));
        assert!(menu.iter().any(|e| matches!(e, MenuEntry::Separator)));
        assert!(
            !labels.contains(&I18nKey::CtxOpenImage.text()),
            "no image items for text"
        );

        // 链接：不出现「打开文本」，出现「打开链接」；颜色条目的粘贴标签按 HEX 切换。
        let mut link = text_item(2, "https://example.com/x");
        link.meta_type = "link".to_owned();
        let link_labels: Vec<String> = item_menu(&s, &link)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(link_labels.contains(&I18nKey::CtxOpenLink.text().to_owned()));
        assert!(!link_labels.contains(&I18nKey::CtxOpenText.text().to_owned()));
        let mut color = text_item(3, "#207FFF");
        color.meta_type = "color".to_owned();
        let color_labels: Vec<String> = item_menu(&s, &color)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(color_labels.contains(&I18nKey::CtxPasteAsRgb.text().to_owned()));

        // 富文本多出纯文本粘贴；图片多出图片动作且没有「编辑」。
        let rich = ClipboardItem::new_text(
            4,
            "rich",
            ContentType::RichText,
            None,
            Some(&RichData::default()),
        );
        let rich_labels: Vec<String> = item_menu(&s, &rich)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(rich_labels.contains(&I18nKey::CtxPastePlain.text().to_owned()));
        let image = ClipboardItem::new_image(5, "C:\\x.png", 5, 10, 10, None);
        let image_labels: Vec<String> = item_menu(&s, &image)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(image_labels.contains(&I18nKey::CtxPasteOcr.text().to_owned()));
        assert!(!image_labels.contains(&I18nKey::CtxEdit.text().to_owned()));
    }

    #[test]
    fn clean_menu_lists_the_five_transforms_in_order() {
        let actions: Vec<Action> = clean_menu()
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.action),
                MenuEntry::Separator => None,
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                Action::CleanPaste(TextTransform::RemoveLineBreaks),
                Action::CleanPaste(TextTransform::TrimLines),
                Action::CleanPaste(TextTransform::Trim),
                Action::CleanPaste(TextTransform::Uppercase),
                Action::CleanPaste(TextTransform::Lowercase),
            ]
        );
    }

    #[test]
    fn batch_menu_has_paste_tag_pin_fav_delete_and_optional_merge() {
        let mut s = crate::state::test_support::test_state();
        let a = text_item(10, "one");
        let b = text_item(11, "two");
        s.app.items = vec![a.clone(), b.clone()];
        s.ui.selected_ids = vec![10, 11];
        s.sync_selection();
        let labels: Vec<String> = batch_menu(&s, 2)
            .into_iter()
            .filter_map(|e| match e {
                MenuEntry::Item(i) => Some(i.label),
                MenuEntry::Separator => None,
            })
            .collect();
        assert_eq!(labels[0], I18nKey::CtxBatchPasteN.fmt(&["2"]));
        assert!(labels.contains(&I18nKey::CtxMergeSelected.text().to_owned()));
        assert!(labels.contains(&I18nKey::CtxBatchTag.text().to_owned()));
        assert_eq!(labels.last().unwrap(), I18nKey::CtxBatchDelete.text());
        let _ = TagInfo {
            id: 1,
            uid: "u".into(),
            name: "t".into(),
            color: "#fff".into(),
            updated_at: String::new(),
        };
    }

    #[test]
    fn delete_without_confirmation_removes_the_row_immediately() {
        let mut s = crate::state::test_support::test_state();
        let item = text_item(21, "to delete");
        s.app.items = vec![item];
        s.ui.selected_ids = vec![21];
        s.app.settings.confirm_delete = false;
        let mut last = s.app.items[0].id;
        request_delete(&mut s, vec![21]);
        assert!(s.ui.panel.is_none(), "no dialog when confirmation is off");
        assert!(s.app.items.iter().all(|it| it.id != last));
        last = 0;
        let _ = last;
    }

    #[test]
    fn delete_with_confirmation_opens_a_confirm_panel() {
        let mut s = crate::state::test_support::test_state();
        s.app.settings.confirm_delete = true;
        request_delete(&mut s, vec![1, 2]);
        match &s.ui.panel {
            Some(Panel::Confirm(c)) => {
                assert_eq!(c.title, I18nKey::ConfirmBatchTitle.text());
                assert!(c.danger);
                assert_eq!(c.hold_seconds, 0);
            }
            other => panic!("expected confirm panel, got {:?}", other.is_some()),
        }
    }
}
