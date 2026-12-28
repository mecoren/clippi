//! --- Data settings tab — database path, max items, retention days. ---
//!
//! --- Mirrors the original Slint `SettingsTabData.slint` layout. ---
//! Includes the reset-data-directory dialog for portable mode.

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::ui::components::confirm_dialog::{start_hold_countdown, ConfirmDialog, ConfirmStep};
use crate::ui::design::palette::Palette;
use crate::ui::design::size::{Ctrl, Radius};
use crate::ui::font::fs;
use crate::ui::settings::SettingsEvent;
use crate::ui::widgets;
use crate::ui::widgets::ButtonExt;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::migrate_database;

use super::SettingsPanel;
use crate::ui::components::app_list_dialog::{render_app_list_dialog, AppListDialogParams};
use clippi_core::core::backup::{BackupContents, PreparedRestore};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct LocalBackupDialog {
    selected: BackupContents,
    prepared: Option<Arc<PreparedRestore>>,
}

/// Which storage mode the reset dialog should target.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    /// Exe directory (portable / "green" mode).
    Portable,
    /// Platform data directory (system default).
    System,
}

/// State for the reset-data-directory dialog.
#[derive(Clone)]
pub struct ResetDataDirState {
    /// Currently selected storage mode.
    pub selected: StorageMode,
    /// Resolved portable path (exe_dir / clippi.db).
    pub portable_path: String,
    /// Resolved system path (app_data_dir / Clippi / clippi.db).
    pub system_path: String,
}

impl SettingsPanel {
    fn start_local_backup(&mut self, restore: bool, cx: &mut Context<Self>) {
        if self.local_backup_busy || self.window_manager.read(cx).is_maintenance_running() {
            return;
        }
        self.close_app_list_popups();
        if !restore {
            self.local_backup_dialog = Some(LocalBackupDialog {
                selected: BackupContents::default(),
                prepared: None,
            });
            cx.notify();
            return;
        }
        self.local_backup_busy = true;
        let generation = self.local_backup_dialog_generation;
        let guard = self.window_manager.read(cx).suspend_auto_hide_for_dialog();
        cx.notify();
        self._local_backup_task = Some(cx.spawn(async move |weak, cx| {
            let selected = rfd::AsyncFileDialog::new()
                .add_filter("Clippi ZIP", &["zip"])
                .set_title(I18nKey::BtnLocalRestore.text())
                .pick_file()
                .await;
            drop(guard);
            let result = if let Some(file) = selected {
                let path = file.path().to_path_buf();
                Some(
                    cx.background_spawn(async move {
                        clippi_core::core::backup::prepare_restore(&path)
                    })
                    .await,
                )
            } else {
                None
            };
            if let Some(panel) = weak.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.local_backup_busy = false;
                    match result {
                        Some(Ok(prepared))
                            if panel.local_backup_dialog_generation == generation
                                && panel.active_tab() == 3 =>
                        {
                            panel.local_backup_dialog = Some(LocalBackupDialog {
                                selected: prepared.contents(),
                                prepared: Some(Arc::new(prepared)),
                            });
                        }
                        Some(Err(error)) => {
                            log::error!("Read local backup failed: {error}");
                            cx.emit(SettingsEvent::DataError(
                                if error == clippi_core::core::backup::PLATFORM_MISMATCH {
                                    I18nKey::LocalRestorePlatformMismatch.text()
                                } else {
                                    I18nKey::LocalRestoreFailed.text()
                                }
                                .to_owned(),
                            ));
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            }
        }));
    }

    fn confirm_local_backup(&mut self, cx: &mut Context<Self>) {
        if self.local_backup_busy || self.window_manager.read(cx).is_maintenance_running() {
            return;
        }
        let Some(dialog) = self.local_backup_dialog.as_ref() else {
            return;
        };
        if dialog.selected.is_empty() {
            cx.emit(SettingsEvent::DataToast(
                I18nKey::BackupSelectRequired.text().to_owned(),
            ));
            return;
        }
        let Some(operation_guard) = self.window_manager.read(cx).try_start_data_operation() else {
            return;
        };
        let dialog = self
            .local_backup_dialog
            .take()
            .expect("backup dialog exists");
        self.close_app_list_popups();
        self.local_backup_busy = true;
        let settings = self.state.read(cx).settings.clone();
        let restore = dialog.prepared.is_some();
        let selected = dialog.selected;
        let guard = if restore {
            None
        } else {
            Some(self.window_manager.read(cx).suspend_auto_hide_for_dialog())
        };
        cx.notify();
        self._local_backup_task = Some(cx.spawn(async move |weak, cx| {
            let result = if let Some(prepared) = dialog.prepared {
                let background_guard = operation_guard.clone();
                Some(
                    cx.background_spawn(async move {
                        let _guard = background_guard;
                        prepared.restore(&settings, selected).map(Some)
                    })
                    .await,
                )
            } else {
                let file = rfd::AsyncFileDialog::new()
                    .add_filter("Clippi ZIP", &["zip"])
                    .set_title(I18nKey::BtnLocalBackup.text())
                    .set_file_name(format!(
                        "clippi-backup-{}.zip",
                        chrono::Local::now().format("%Y%m%d-%H%M%S")
                    ))
                    .save_file()
                    .await;
                drop(guard);
                if let Some(file) = file {
                    let path = file.path().to_path_buf();
                    let background_guard = operation_guard.clone();
                    Some(
                        cx.background_spawn(async move {
                            let _guard = background_guard;
                            clippi_core::core::backup::create_selected(
                                &settings,
                                &path,
                                dialog.selected,
                            )
                            .map(|()| None)
                        })
                        .await,
                    )
                } else {
                    None
                }
            };
            if let Some(panel) = weak.upgrade() {
                panel.update(cx, |panel, cx| {
                    panel.local_backup_busy = false;
                    match result {
                        Some(Ok(Some(mut settings))) => {
                            let previous = panel.state.read(cx).settings.clone();
                            // Preserve unselected settings as they are at commit time,
                            // including changes made while the archive was restored.
                            if !selected.settings {
                                let restored_path = settings.db_path;
                                settings = previous.clone();
                                settings.db_path = restored_path;
                            } else if !selected.data {
                                settings.db_path = previous.db_path.clone();
                            }
                            let commit =
                                settings.save_atomic_to(&clippi_core::core::paths::config_path());
                            match commit
                                .and_then(|()| clippi_core::core::settings::spawn_new_process())
                            {
                                Ok(()) => {
                                    panel.state.update(cx, |state, _| state.settings = settings);
                                    cx.quit();
                                }
                                Err(error) => {
                                    log::error!("Local restore commit/restart failed: {error}");
                                    if let Err(rollback) = previous
                                        .save_atomic_to(&clippi_core::core::paths::config_path())
                                    {
                                        log::error!("Restore settings rollback failed: {rollback}");
                                    }
                                    cx.emit(SettingsEvent::DataError(
                                        I18nKey::LocalRestoreFailed.text().to_owned(),
                                    ));
                                }
                            }
                        }
                        Some(Ok(None)) => cx.emit(SettingsEvent::DataToast(
                            I18nKey::LocalBackupDone.text().to_owned(),
                        )),
                        Some(Err(error)) => {
                            log::error!("Local backup/restore failed: {error}");
                            cx.emit(SettingsEvent::DataError(
                                if restore {
                                    I18nKey::LocalRestoreFailed.text()
                                } else {
                                    I18nKey::LocalBackupFailed.text()
                                }
                                .to_owned(),
                            ));
                        }
                        None => {}
                    }
                    cx.notify();
                });
            }
            drop(operation_guard);
        }));
    }

    /// 内容选择弹窗点了「恢复并重启」：进入两步危险确认（第 1 步）。
    /// 恢复载荷（`prepared`）仍留在 `local_backup_dialog`，最终确认时消费。
    pub fn open_restore_confirm(&mut self, cx: &mut Context<Self>) {
        if self.restore_data_confirm.is_some() {
            return;
        }
        self.restore_data_confirm = Some(ConfirmStep::Scope);
        self.restore_confirm_gen = self.restore_confirm_gen.wrapping_add(1);
        start_hold_countdown(self, cx, |panel| &mut panel.restore_data_hold);
        cx.notify();
    }

    /// 本地备份恢复的两步危险确认（6.9）：盖在内容选择弹窗之上。
    /// 第 1 步复述恢复范围与后果，第 2 步最终确认；每步各一次冷静期。
    pub fn render_restore_confirm_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(step) = self.restore_data_confirm else {
            return div().into_any_element();
        };
        let final_step = step == ConfirmStep::Final;
        let hold = self.restore_data_hold.as_ref().map_or(0, |h| h.remaining());
        let message = if final_step {
            I18nKey::RestoreConfirmStep2Msg.text().to_string()
        } else {
            let mut msg = I18nKey::RestoreConfirmStep1Msg.text().to_string();
            if let Some(dialog) = self.local_backup_dialog.as_ref() {
                if dialog.selected.settings {
                    msg.push_str(&format!("\n· {}", I18nKey::BackupSettings.text()));
                }
                if dialog.selected.data {
                    msg.push_str(&format!("\n· {}", I18nKey::BackupData.text()));
                }
            }
            msg
        };

        let this = cx.entity().clone();
        let dialog_focus = cx.focus_handle();

        ConfirmDialog::new()
            .title(if final_step {
                I18nKey::RestoreConfirmStep2Title.text()
            } else {
                I18nKey::RestoreConfirmStep1Title.text()
            })
            .message(message)
            .confirm_label(if final_step {
                I18nKey::RestoreConfirmFinalLabel.text()
            } else {
                I18nKey::DialogStepContinue.text()
            })
            .danger(true)
            .hold_seconds(hold)
            .on_confirm({
                let this = this.clone();
                move |_window, cx| {
                    this.update(cx, |panel, cx| {
                        if panel.restore_data_confirm == Some(ConfirmStep::Final) {
                            panel.restore_data_confirm = None;
                            panel.restore_data_hold = None;
                            // 恢复载荷在内容选择弹窗里，交给既有执行路径。
                            panel.confirm_local_backup(cx);
                        } else if panel
                            .restore_data_hold
                            .as_ref()
                            .is_none_or(|h| h.remaining() == 0)
                        {
                            // 冷静期内确认钮已禁用，这里再挡一次兜底。
                            panel.restore_data_confirm = Some(ConfirmStep::Final);
                            panel.restore_confirm_gen += 1;
                            start_hold_countdown(panel, cx, |p| &mut p.restore_data_hold);
                        }
                        cx.notify();
                    });
                }
            })
            .on_cancel({
                let this = this.clone();
                move |_window, cx| {
                    this.update(cx, |panel, cx| {
                        panel.restore_data_confirm = None;
                        panel.restore_data_hold = None;
                        cx.notify();
                    });
                }
            })
            .focus_handle(dialog_focus)
            .render_animated(window, cx, self.restore_confirm_gen)
            .into_any_element()
    }

    /// 存储位置重置第 1 步（选择弹窗）点了确认：关闭第 1 步，进入第 2 步。
    pub fn advance_reset_data_dir(&mut self, cx: &mut Context<Self>) {
        if self
            .reset_data_hold
            .as_ref()
            .is_some_and(|h| h.remaining() > 0)
        {
            return;
        }
        if self.reset_data_dialog.is_none() {
            return;
        }
        self.reset_data_dialog = None;
        self.reset_data_confirm = true;
        self.reset_confirm_gen += 1;
        start_hold_countdown(self, cx, |panel| &mut panel.reset_data_hold);
        cx.notify();
    }

    /// 存储位置重置的第 2 步确认（6.9）：复述迁移/合并后果后执行。
    pub fn render_reset_confirm_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.reset_data_confirm {
            return div().into_any_element();
        }
        let hold = self.reset_data_hold.as_ref().map_or(0, |h| h.remaining());
        let this = cx.entity().clone();
        let dialog_focus = cx.focus_handle();

        ConfirmDialog::new()
            .title(I18nKey::ResetDataDirStep2Title.text())
            .message(I18nKey::ResetDataDirStep2Msg.text())
            .confirm_label(I18nKey::ResetDataDirFinalLabel.text())
            .danger(true)
            .hold_seconds(hold)
            .on_confirm({
                let this = this.clone();
                move |_window, cx| {
                    this.update(cx, |panel, cx| {
                        if panel
                            .reset_data_hold
                            .as_ref()
                            .is_some_and(|h| h.remaining() > 0)
                        {
                            return;
                        }
                        panel.reset_data_confirm = false;
                        panel.reset_data_hold = None;
                        panel.apply_reset_data_dir(cx);
                    });
                }
            })
            .on_cancel({
                let this = this.clone();
                move |_window, cx| {
                    this.update(cx, |panel, cx| {
                        panel.reset_data_confirm = false;
                        panel.reset_data_hold = None;
                        cx.notify();
                    });
                }
            })
            .focus_handle(dialog_focus)
            .render_animated(window, cx, self.reset_confirm_gen)
            .into_any_element()
    }

    pub fn render_local_backup_dialog_overlay(
        panel: Entity<Self>,
        layout: (f32, f32, f32, f32, f32),
        cx: &App,
    ) -> impl IntoElement {
        let Some(dialog) = panel.read(cx).local_backup_dialog.clone() else {
            return div().into_any_element();
        };
        let p = Palette::current(cx);
        let available = dialog
            .prepared
            .as_ref()
            .map_or(BackupContents::default(), |prepared| prepared.contents());
        let restore = dialog.prepared.is_some();
        let mut rows = Vec::new();
        for (settings, enabled, checked, label) in [
            (
                true,
                available.settings,
                dialog.selected.settings,
                I18nKey::BackupSettings,
            ),
            (
                false,
                available.data,
                dialog.selected.data,
                I18nKey::BackupData,
            ),
        ] {
            if !enabled {
                continue;
            }
            let action_panel = panel.clone();
            let hover = p.on_card("hover");
            rows.push(
                crate::ui::type_filter_config::selectable_type_row(
                    "",
                    label.text().to_owned(),
                    checked,
                    &p,
                    Some(gpui::SharedString::from(if settings {
                        "backup-settings"
                    } else {
                        "backup-data"
                    })),
                )
                .id(if settings {
                    "backup-settings"
                } else {
                    "backup-data"
                })
                .h(px(32. * layout.1))
                .cursor(CursorStyle::PointingHand)
                .hover(move |style| style.bg(hover))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    action_panel.update(cx, |panel, cx| {
                        if let Some(dialog) = panel.local_backup_dialog.as_mut() {
                            if settings {
                                dialog.selected.settings = !dialog.selected.settings;
                            } else {
                                dialog.selected.data = !dialog.selected.data;
                            }
                        }
                        cx.notify();
                    });
                })
                .into_any_element(),
            );
        }
        let close_panel = panel.clone();
        render_app_list_dialog(AppListDialogParams {
            title: if restore {
                I18nKey::RestoreContents.text()
            } else {
                I18nKey::BackupContents.text()
            }
            .to_owned(),
            empty_hint: String::new(),
            entries: Vec::new(),
            custom_rows: Some(rows),
            configured_count: Some(dialog.selected.count()),
            badge_label: None,
            scroll_key: "local-backup-popup",
            recording_app: None,
            show_shortcut_column: false,
            help_text: None,
            add_button_label: Some(
                if restore {
                    I18nKey::RestoreSelectedAction.text()
                } else {
                    I18nKey::BtnLocalBackup.text()
                }
                .to_owned(),
            ),
            add_button_recording: false,
            fixed_height: None,
            theme: p,
            layout,
            on_close: Rc::new(move |_, cx| {
                close_panel.update(cx, |panel, cx| {
                    panel.close_app_list_popups();
                    cx.notify();
                })
            }),
            on_delete: Rc::new(|_, _, _| {}),
            on_shortcut_click: None,
            on_cancel_recording: None,
            on_add: Some(Rc::new(move |_, cx| {
                panel.update(cx, |panel, cx| {
                    // 恢复覆盖现有数据（6.9）：先走两步危险确认；纯备份直接执行。
                    if panel
                        .local_backup_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.prepared.is_some())
                    {
                        panel.open_restore_confirm(cx);
                    } else {
                        panel.confirm_local_backup(cx);
                    }
                })
            })),
        })
        .into_any_element()
    }
    /// Enter editing mode for the max-items field.
    fn start_edit_max_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.state.read(cx).settings.max_items;
        let text = if current == 0 {
            String::new()
        } else {
            current.to_string()
        };
        self.max_items_input.update(cx, |input, cx| {
            input.set_value(&text, window, cx);
        });
        self.editing_max_items = true;
        cx.notify();
    }

    /// Save the max-items value and exit editing mode.
    fn save_max_items(&mut self, cx: &mut Context<Self>) {
        let text = self.max_items_input.read(cx).value().to_string();
        let n = clippi_core::core::settings::clamp_max_items(text.trim().parse().unwrap_or(0));
        self.state.update(cx, |s, _cx| {
            s.settings.max_items = n;
            s.settings.save();
        });
        self.editing_max_items = false;
        cx.notify();
    }

    /// Enter editing mode for the retention-days field.
    fn start_edit_retention_days(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.state.read(cx).settings.retention_days;
        let text = if current == 0 {
            String::new()
        } else {
            current.to_string()
        };
        self.retention_days_input.update(cx, |input, cx| {
            input.set_value(&text, window, cx);
        });
        self.editing_retention_days = true;
        cx.notify();
    }

    /// Save the retention-days value and exit editing mode.
    fn save_retention_days(&mut self, cx: &mut Context<Self>) {
        let text = self.retention_days_input.read(cx).value().to_string();
        let n: u32 = text.trim().parse().unwrap_or(0);
        self.state.update(cx, |s, _cx| {
            s.settings.retention_days = n;
            s.settings.save();
        });
        self.editing_retention_days = false;
        cx.notify();
    }

    /// Render the Data settings tab content.
    pub fn render_data_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let state = self.state.clone();
        let this = cx.entity().clone();

        // --- Snapshot current values. ---
        let app = self.state.read(cx);
        let db_path_display = app.settings.resolve_db_path();
        let db_path_str = clippi_core::core::paths::without_verbatim_prefix(&db_path_display)
            .to_string_lossy()
            .to_string();
        let maintenance_running = self.window_manager.read(cx).is_maintenance_running();
        let storage_operation_running = self.window_manager.read(cx).is_data_operation_running();
        // --- borrow released ---

        let mut container = div().flex().flex_col().gap(px(12.)).pt(px(8.));

        // --- Storage location (single row, no section title) ---
        let storage_rows: Vec<AnyElement> = vec![{
            let state = state.clone();
            let this = this.clone();
            let db_path_str = db_path_str.clone();

            let text_1 = p.ink;
            let text_2 = p.ink_2;

            div()
                .h(px(76.))
                .px(px(12.))
                .pt(px(12.))
                .flex()
                .flex_col()
                .gap(px(6.))
                // --- Title ---
                .child(
                    div()
                        .text_size(fs(12.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text_1)
                        .child(I18nKey::SettingDbPath.text()),
                )
                // --- Path display + buttons row ---
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        // --- Path display (flex_1, right-clipped via overflow; full path on hover) ---
                        .child({
                            let db_path_str = db_path_str.clone();
                            let db_path_tip = db_path_str.clone();
                            div()
                                .id("db-path-display")
                                .flex_1()
                                .h(px(28.))
                                .rounded(Radius::Md.scaled())
                                .bg(p.control_face)
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .tooltip(move |window, cx| {
                                    widgets::wrapping_tooltip(
                                        db_path_tip.clone(),
                                        px(420.),
                                        window,
                                        cx,
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(fs(10.))
                                        .text_color(text_2)
                                        .whitespace_nowrap()
                                        .child(db_path_str.clone()),
                                )
                        })
                        // --- Change button ---
                        .child({
                            let state = state.clone();
                            let this = this.clone();
                            widgets::btn_small(
                                &p,
                                "db-path-change",
                                I18nKey::BtnChange.text(),
                                None,
                                widgets::Tone::Accent,
                            )
                            .inert_dimmed(maintenance_running)
                            .on_click(move |_, _window, _cx| {
                                let Some(storage_guard) = this
                                    .read(_cx)
                                    .window_manager
                                    .read(_cx)
                                    .try_start_data_operation()
                                else {
                                    return;
                                };
                                let dialog_guard = this
                                    .read(_cx)
                                    .window_manager
                                    .read(_cx)
                                    .suspend_auto_hide_for_dialog();
                                let dialog = rfd::AsyncFileDialog::new()
                                    .set_file_name("clippi.db")
                                    .save_file();
                                let state = state.clone();
                                let task_panel = this.clone();
                                let task = _cx.spawn(async move |cx| {
                                    let _storage_guard = storage_guard;
                                    let selected = dialog.await;
                                    drop(dialog_guard);
                                    let Some(new_path) = selected else {
                                        return;
                                    };
                                    let new_path = new_path.path().to_path_buf();
                                    let path_str = new_path.to_string_lossy().to_string();
                                    let old = cx
                                        .read_entity(&state, |s, _cx| s.settings.resolve_db_path());
                                    if old == new_path {
                                        return;
                                    }
                                    // AppState mutations run on this thread; drain usage jobs
                                    // before checkpointing and copying, with no await in between.
                                    if !clippi_core::services::usage_touch::flush() {
                                        task_panel.update(cx, |_panel, cx| {
                                            cx.emit(SettingsEvent::DataError(
                                                I18nKey::ErrUsagePending.text().into(),
                                            ));
                                        });
                                        return;
                                    }
                                    if let Err(e) = cx.read_entity(&state, |s, _cx| {
                                        s.db.checkpoint_for_migration()
                                    }) {
                                        log::error!("checkpoint failed before migration: {e}");
                                        task_panel.update(cx, |_panel, cx| {
                                            cx.emit(SettingsEvent::DataError(format!(
                                                "{}: {e}",
                                                I18nKey::ErrDataOp.text()
                                            )));
                                        });
                                        return;
                                    }
                                    match migrate_database(&old, &new_path) {
                                        Ok(()) => {
                                            let previous =
                                                cx.read_entity(&state, |s, _cx| s.settings.clone());
                                            let mut migrated = previous.clone();
                                            migrated.db_path = path_str;
                                            if let Err(e) = migrated.save_result() {
                                                task_panel.update(cx, |_panel, cx| {
                                                    cx.emit(SettingsEvent::DataError(format!(
                                                        "{}: {e}",
                                                        I18nKey::ErrDataOp.text()
                                                    )));
                                                });
                                                return;
                                            }
                                            match clippi_core::core::settings::spawn_new_process() {
                                                Ok(()) => {
                                                    state.update(cx, |s, _cx| {
                                                        s.settings = migrated;
                                                    });
                                                    cx.update(|cx| cx.quit());
                                                }
                                                Err(e) => {
                                                    log::error!(
                                                        "restart after database migration failed: {e}"
                                                    );
                                                    if let Err(e) = previous.save_result() {
                                                        log::error!(
                                                            "database migration rollback failed: {e}"
                                                        );
                                                    }
                                                    task_panel.update(cx, |_panel, cx| {
                                                        cx.emit(SettingsEvent::DataToast(
                                                            I18nKey::ToastRestartFailed
                                                                .text()
                                                                .to_owned(),
                                                        ));
                                                    });
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            task_panel.update(cx, |_panel, cx| {
                                                cx.emit(SettingsEvent::DataError(e));
                                            });
                                        }
                                    }
                                });
                                this.update(_cx, |panel, _cx| {
                                    panel._db_path_dialog_task = Some(task);
                                });
                            })
                        })
                        // --- Reset button ---
                        .child({
                            let this = this.clone();
                            widgets::btn_small(
                                &p,
                                "db-path-reset",
                                I18nKey::BtnReset.text(),
                                None,
                                widgets::Tone::Plain,
                            )
                            .inert_dimmed(maintenance_running)
                            .on_click(move |_, _window, _cx| {
                                this.update(_cx, |panel, cx| {
                                    panel.show_reset_data_dialog(cx);
                                });
                            })
                        }),
                )
        }
        .into_any_element()];
        container =
            container.child(self.settings_group(I18nKey::GroupStorage.text(), storage_rows));

        let busy = self.local_backup_busy || maintenance_running;
        let backup_panel = this.clone();
        let backup_row = div()
            .opacity(if busy { 0.55 } else { 1.0 })
            .child(self.setting_row_with_options(
                I18nKey::GroupLocalBackup.text(),
                if self.local_backup_busy {
                    I18nKey::LocalBackupBusy.text()
                } else {
                    I18nKey::DescLocalBackup.text()
                },
                &[
                    ("backup", I18nKey::BtnLocalBackup.text()),
                    ("restore", I18nKey::BtnLocalRestore.text()),
                ],
                "backup",
                move |key, _, cx| {
                    if !busy {
                        backup_panel.update(cx, |panel, cx| {
                            panel.start_local_backup(key == "restore", cx)
                        });
                    }
                },
            ))
            .into_any_element();
        container = container
            .child(self.settings_group(I18nKey::GroupLocalBackup.text(), vec![backup_row]));

        let export_state = state.clone();
        let export_row = self
            .setting_row_with_options(
                I18nKey::GroupExportImport.text(),
                I18nKey::DescExportImport.text(),
                &[
                    ("export_json", I18nKey::BtnExportJson.text()),
                    ("export_csv", I18nKey::BtnExportCsv.text()),
                    ("export_md", I18nKey::BtnExportMarkdown.text()),
                    ("import_json", I18nKey::BtnImportJson.text()),
                    ("import_csv", I18nKey::BtnImportCsv.text()),
                ],
                "",
                move |key, _, cx| {
                    if key.starts_with("export_") {
                        let records = match export_state.read(cx).export_history_records() {
                            Ok(records) => records,
                            Err(error) => {
                                log::error!("Export history failed: {error}");
                                return;
                            }
                        };
                        let (name, filter, ext, body) = match key {
                            "export_json" => (
                                "clippi-history.json",
                                "JSON",
                                "json",
                                clippi_core::core::history_export::to_json(&records)
                                    .unwrap_or_default(),
                            ),
                            "export_csv" => (
                                "clippi-history.csv",
                                "CSV",
                                "csv",
                                clippi_core::core::history_export::to_csv(&records),
                            ),
                            _ => (
                                "clippi-history.md",
                                "Markdown",
                                "md",
                                clippi_core::core::history_export::to_markdown(&records),
                            ),
                        };
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title(I18nKey::GroupExportImport.text())
                            .add_filter(filter, &[ext])
                            .set_file_name(name)
                            .save_file()
                        {
                            if let Err(error) = std::fs::write(&path, body) {
                                log::error!("Write history export failed: {error}");
                            }
                        }
                    } else {
                        let (filter, ext, parse) = if key == "import_json" {
                            (
                                "JSON",
                                "json",
                                (|s: &str| {
                                    clippi_core::core::history_export::from_json(s)
                                        .map_err(|e| e.to_string())
                                }) as fn(&str) -> Result<_, String>,
                            )
                        } else {
                            (
                                "CSV",
                                "csv",
                                (|s: &str| clippi_core::core::history_export::from_csv(s))
                                    as fn(&str) -> Result<_, String>,
                            )
                        };
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title(I18nKey::GroupExportImport.text())
                            .add_filter(filter, &[ext])
                            .pick_file()
                        {
                            let content = match std::fs::read_to_string(&path) {
                                Ok(content) => content,
                                Err(error) => {
                                    log::error!("Read history import failed: {error}");
                                    return;
                                }
                            };
                            let records = match parse(&content) {
                                Ok(records) => records,
                                Err(error) => {
                                    log::error!("Parse history import failed: {error}");
                                    return;
                                }
                            };
                            let count = export_state
                                .update(cx, |app, _| app.import_history_records(&records));
                            log::info!("Imported history records: {count:?}");
                        }
                    }
                },
            )
            .into_any_element();
        container = container
            .child(self.settings_group(I18nKey::GroupExportImport.text(), vec![export_row]));

        let onboarding_state = state.clone();
        let onboarding_row = self
            .setting_row_with_options(
                I18nKey::OnboardingTitle.text(),
                I18nKey::OnbHotkeyDesc.text(),
                &[("replay", I18nKey::BtnReopenOnboarding.text())],
                "",
                move |_, _, cx| {
                    onboarding_state.update(cx, |app, _| {
                        app.settings.onboarding_completed = false;
                        app.settings.save();
                    });
                },
            )
            .into_any_element();
        container = container
            .child(self.settings_group(I18nKey::OnboardingTitle.text(), vec![onboarding_row]));

        // --- Retention ---
        let retention_rows: Vec<AnyElement> = vec![{
            let divider = p.stroke;
            let text_1 = p.ink;
            let text_3 = p.ink_3;

            div()
                .overflow_hidden()
                .flex()
                .flex_col()
                // --- Max items row ---
                .child({
                    let this = this.clone();
                    div()
                        .h(px(58.))
                        .px(px(12.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(fs(12.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(text_1)
                                        .child(I18nKey::SettingMaxItems.text()),
                                )
                                .child(
                                    div()
                                        .text_size(fs(10.))
                                        .text_color(text_3)
                                        .child(I18nKey::DescMaxItems.text()),
                                ),
                        )
                        .child({
                            let this = this.clone();
                            if self.editing_max_items {
                                div()
                                    .w(px(96.))
                                    .child(widgets::text_field(
                                        &p,
                                        &self.max_items_input,
                                        "",
                                        true,
                                        window,
                                        cx,
                                    ))
                                    .on_key_down({
                                        move |ev: &KeyDownEvent, _window, cx| {
                                            if ev.keystroke.key.as_str() == "enter" {
                                                cx.stop_propagation();
                                                this.update(cx, |panel, cx| {
                                                    panel.save_max_items(cx);
                                                });
                                            }
                                        }
                                    })
                            } else {
                                let val = self.state.read(cx).settings.max_items;
                                div()
                                    .w(px(90.))
                                    .h(Ctrl::Small.scaled())
                                    .rounded(Radius::Md.scaled())
                                    .bg(p.control_face)
                                    .border(px(1.))
                                    .border_color(p.stroke)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |style| {
                                        style.bg(widgets::hover_of(p.control_face, p.ink))
                                    })
                                    .on_mouse_down(MouseButton::Left, {
                                        let this = this.clone();
                                        move |_ev, _window, cx| {
                                            cx.stop_propagation();
                                            this.update(cx, |panel, cx| {
                                                panel.start_edit_max_items(_window, cx);
                                            });
                                        }
                                    })
                                    .child(if val == 0 {
                                        div()
                                            .text_size(fs(12.))
                                            .text_color(text_3)
                                            .child(I18nKey::Unlimited.text())
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(fs(12.))
                                                    .text_color(text_1)
                                                    .child(val.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(fs(12.))
                                                    .text_color(text_3)
                                                    .child(I18nKey::UnitItems.text()),
                                            )
                                            .into_any_element()
                                    })
                            }
                        })
                })
                // --- Separator ---
                .child(div().h(px(1.)).w_full().bg(divider))
                // --- Retention days row ---
                .child({
                    let this = this.clone();
                    div()
                        .h(px(58.))
                        .px(px(12.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(fs(12.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(text_1)
                                        .child(I18nKey::SettingRetentionDays.text()),
                                )
                                .child(
                                    div()
                                        .text_size(fs(10.))
                                        .text_color(text_3)
                                        .child(I18nKey::DescRetentionDays.text()),
                                ),
                        )
                        .child({
                            let this = this.clone();
                            if self.editing_retention_days {
                                div()
                                    .w(px(96.))
                                    .child(widgets::text_field(
                                        &p,
                                        &self.retention_days_input,
                                        "",
                                        true,
                                        window,
                                        cx,
                                    ))
                                    .on_key_down({
                                        move |ev: &KeyDownEvent, _window, cx| {
                                            if ev.keystroke.key.as_str() == "enter" {
                                                cx.stop_propagation();
                                                this.update(cx, |panel, cx| {
                                                    panel.save_retention_days(cx);
                                                });
                                            }
                                        }
                                    })
                            } else {
                                let val = self.state.read(cx).settings.retention_days;
                                div()
                                    .w(px(90.))
                                    .h(Ctrl::Small.scaled())
                                    .rounded(Radius::Md.scaled())
                                    .bg(p.control_face)
                                    .border(px(1.))
                                    .border_color(p.stroke)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(move |style| {
                                        style.bg(widgets::hover_of(p.control_face, p.ink))
                                    })
                                    .on_mouse_down(MouseButton::Left, {
                                        let this = this.clone();
                                        move |_ev, _window, cx| {
                                            cx.stop_propagation();
                                            this.update(cx, |panel, cx| {
                                                panel.start_edit_retention_days(_window, cx);
                                            });
                                        }
                                    })
                                    .child(if val == 0 {
                                        div()
                                            .text_size(fs(12.))
                                            .text_color(text_3)
                                            .child(I18nKey::Unlimited.text())
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(fs(12.))
                                                    .text_color(text_1)
                                                    .child(val.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(fs(12.))
                                                    .text_color(text_3)
                                                    .child(I18nKey::UnitDays.text()),
                                            )
                                            .into_any_element()
                                    })
                            }
                        })
                })
                // --- Exemption hint ---
                .child(
                    div()
                        .px(px(12.))
                        .pb(px(8.))
                        .text_size(fs(10.))
                        .text_color(text_3)
                        .child(I18nKey::DescRetentionExempt.text()),
                )
        }
        .into_any_element()];
        container =
            container.child(self.settings_group(I18nKey::GroupRetention.text(), retention_rows));

        // --- Cache cleanup (the row carries its own heading, so no title) ---
        let cleanup_rows: Vec<AnyElement> = vec![{
            let state = self.state.clone();
            let this = cx.entity().clone();
            let window_manager = self.window_manager.clone();
            let cleanup_interval = self.state.read(cx).settings.cleanup_interval.clone();

            let divider = p.stroke;
            let text_1 = p.ink;
            let text_3 = p.ink_3;
            let accent = p.accent;
            let btn_hover = p.hover;

            div()
                .px(px(12.))
                .pt(px(12.))
                .pb(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                // --- Label + description ---
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(fs(12.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_1)
                                .child(I18nKey::SettingCleanup.text()),
                        )
                        .child(
                            div()
                                .text_size(fs(10.))
                                .text_color(text_3)
                                .child(I18nKey::DescCleanup.text()),
                        ),
                )
                // --- Separator ---
                .child(div().h(px(1.)).w_full().bg(divider))
                // --- Cleanup options ---
                .child({
                    let stale_enabled = self.state.read(cx).settings.cleanup_stale_items;
                    let state = state.clone();

                    div()
                        .relative()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .mx(px(-4.))
                        .px(px(4.))
                        .py(px(2.))
                        .rounded(Radius::Md.scaled())
                        .opacity(if maintenance_running { 0.55 } else { 1.0 })
                        .cursor(if maintenance_running {
                            CursorStyle::Arrow
                        } else {
                            CursorStyle::PointingHand
                        })
                        .when(!maintenance_running, |row| {
                            row.hover(|row| row.bg(btn_hover))
                                .on_mouse_down(MouseButton::Left, move |_ev, _window, cx| {
                                    cx.stop_propagation();
                                    state.update(cx, |state, _cx| {
                                        state.settings.cleanup_stale_items =
                                            !state.settings.cleanup_stale_items;
                                        state.settings.save();
                                    });
                                })
                                .child(widgets::icon_probe(
                                    "settings-cleanup-stale",
                                    CursorStyle::PointingHand,
                                ))
                        })
                        .child(widgets::icon_moving(
                            "settings-cleanup-stale",
                            if stale_enabled {
                                "CircleCheckIcon"
                            } else {
                                "CircleIcon"
                            },
                            fs(12.),
                            if stale_enabled { accent } else { text_3 },
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .text_size(fs(12.))
                                        .text_color(text_1)
                                        .child(I18nKey::SettingCleanupStaleItems.text()),
                                )
                                .child(
                                    div()
                                        .id("cleanup-stale-items-help")
                                        .w(px(14.))
                                        .h(px(14.))
                                        .rounded_full()
                                        .border(px(1.))
                                        .border_color(text_3)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(fs(10.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(text_3)
                                        .cursor(CursorStyle::Arrow)
                                        .tooltip(|window, cx| {
                                            widgets::tooltip_lines(
                                                [
                                                    I18nKey::DescCleanupStaleItems.text(),
                                                    I18nKey::DescRetentionExempt.text(),
                                                ],
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_mouse_down(MouseButton::Left, |_ev, _window, cx| {
                                            cx.stop_propagation()
                                        })
                                        .child("?"),
                                ),
                        )
                })
                // --- Separator ---
                .child(div().h(px(1.)).w_full().bg(divider))
                // --- Frequency buttons + clean-now button (bottom action row) ---
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        // Frequency selector buttons
                        .child({
                            let state = state.clone();
                            let options: &[(&str, &str)] = &[
                                ("never", I18nKey::CleanupIntervalNever.text()),
                                ("daily", I18nKey::CleanupIntervalDaily.text()),
                                ("weekly", I18nKey::CleanupIntervalWeekly.text()),
                            ];
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(4.))
                                .children(options.iter().map({
                                    let cleanup_interval = cleanup_interval.clone();
                                    move |(key, label)| {
                                        let selected = *key == cleanup_interval;
                                        let key = *key;
                                        let state = state.clone();
                                        let tone = if selected {
                                            widgets::Tone::Accent
                                        } else {
                                            widgets::Tone::Plain
                                        };

                                        widgets::btn_small(
                                            &p,
                                            ElementId::Name(
                                                format!("cleanup-interval:{key}").into(),
                                            ),
                                            *label,
                                            None,
                                            tone,
                                        )
                                        .inert_dimmed(maintenance_running)
                                        .on_click(
                                            move |_, _window, cx| {
                                                state.update(cx, |s, _cx| {
                                                    s.settings.cleanup_interval = key.to_string();
                                                    s.settings.save();
                                                });
                                            },
                                        )
                                    }
                                }))
                        })
                        // Clean now button
                        .child({
                            let this = this.clone();
                            let window_manager = window_manager.clone();
                            let label = if storage_operation_running {
                                I18nKey::LocalBackupBusy.text()
                            } else if maintenance_running {
                                I18nKey::BtnCleaning.text()
                            } else {
                                I18nKey::BtnCleanupNow.text()
                            };
                            widgets::btn_small(
                                &p,
                                "cleanup-now",
                                label,
                                None,
                                widgets::Tone::Accent,
                            )
                            // 清理进行中直接压暗并挡住点击：以前是灰底白字，
                            // 字几乎看不见，也和同页的主行动按钮不同族。
                            .when(maintenance_running, |button| {
                                button.disabled(true).opacity(0.5)
                            })
                            .on_click(move |_, _window, cx| {
                                let accepted =
                                    window_manager.update(cx, |wm, cx| wm.request_cleanup(cx));
                                if accepted {
                                    this.update(cx, |_panel, cx| {
                                        cx.emit(SettingsEvent::DataToast(
                                            I18nKey::BtnCleaning.text().to_string(),
                                        ));
                                    });
                                }
                            })
                        }),
                )
        }
        .into_any_element()];
        container =
            container.child(self.settings_group(I18nKey::GroupCleanup.text(), cleanup_rows));

        // --- Danger zone (single row, no section title) ---
        let danger_rows: Vec<AnyElement> = vec![{
            let this = cx.entity().clone();
            let item_count = self.state.read(cx).clearable_history_count();

            let text_1 = p.ink;
            let text_3 = p.ink_3;

            div()
                .h(px(58.))
                .px(px(12.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                // --- Title + description (left) ---
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(fs(12.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text_1)
                                .child(I18nKey::SettingClearData.text()),
                        )
                        .child(
                            div()
                                .text_size(fs(10.))
                                .text_color(text_3)
                                .child(I18nKey::DescClearData.text()),
                        ),
                )
                // --- Clear data button (right) ---
                .child({
                    let this = this.clone();
                    let label = if storage_operation_running {
                        I18nKey::LocalBackupBusy.text()
                    } else if maintenance_running {
                        I18nKey::BtnClearingData.text()
                    } else {
                        I18nKey::BtnClearData.text()
                    };
                    // 与同页「立即清理」同档：走 btn_small（24 高），
                    // 不再自绘一个 26 高、字号与内边距都不一样的红底按钮。
                    widgets::btn_small(&p, "clear-data", label, None, widgets::Tone::Danger)
                        .inert_dimmed(maintenance_running)
                        .on_click(move |_, _window, cx| {
                            if item_count == 0 {
                                this.update(cx, |_panel, cx| {
                                    cx.emit(SettingsEvent::DataToast(
                                        I18nKey::ToastClearDataEmpty.text().to_string(),
                                    ));
                                });
                                return;
                            }
                            this.update(cx, |_panel, cx| {
                                cx.emit(SettingsEvent::ShowClearDataConfirm);
                            });
                        })
                })
        }
        .into_any_element()];
        container = container.child(self.settings_group(I18nKey::GroupDanger.text(), danger_rows));

        container
    }

    /// Show the reset-data-directory dialog. Available regardless of portable mode.
    pub fn show_reset_data_dialog(&mut self, cx: &mut Context<Self>) {
        if self.window_manager.read(cx).is_maintenance_running() {
            return;
        }
        let portable_path = clippi_core::core::paths::portable_db_path()
            .to_string_lossy()
            .to_string();
        let system_path = clippi_core::core::paths::system_data_dir()
            .join("clippi.db")
            .to_string_lossy()
            .to_string();

        let currently_portable = clippi_core::core::paths::is_portable_mode();

        self.reset_data_dialog = Some(ResetDataDirState {
            selected: if currently_portable {
                StorageMode::Portable
            } else {
                StorageMode::System
            },
            portable_path,
            system_path,
        });
        // 第 1 步的确认钮同样吃时停（6.9）；第 2 步在 advance_reset_data_dir 里重算。
        start_hold_countdown(self, cx, |panel| &mut panel.reset_data_hold);
        cx.notify();
    }

    /// Dismiss the reset-data-directory dialog.
    pub fn dismiss_reset_dialog(&mut self, cx: &mut Context<Self>) {
        self.reset_data_dialog = None;
        self.reset_data_hold = None;
        cx.notify();
    }

    /// Apply the selected reset target: migrate DB, save config to target
    /// location, and restart.
    ///
    /// When the target database already exists, smart-merges data instead of
    /// overwriting — this prevents data loss when both locations have
    /// accumulated clipboard history.
    ///
    /// Saves the config file explicitly to the chosen directory rather than
    /// delegating to `AppSettings::save()`, because `config_path()` depends on
    /// `is_portable_mode()` which may not reflect the user's new choice yet
    /// (e.g. switching TO portable when `is_portable_mode()` is still false).
    pub fn apply_reset_data_dir(&mut self, cx: &mut Context<Self>) {
        let Some(_storage_guard) = self.window_manager.read(cx).try_start_data_operation() else {
            return;
        };
        let dialog = match self.reset_data_dialog.take() {
            Some(d) => d,
            None => return,
        };

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let sys_data = clippi_core::core::paths::system_data_dir();

        let (target_db, target_config, new_db_path) = match dialog.selected {
            StorageMode::Portable => (
                exe_dir.join("clippi.db"),
                exe_dir.join("clippi.toml"),
                String::new(),
            ),
            StorageMode::System => {
                let db = sys_data.join("clippi.db");
                let cfg = sys_data.join("clippi.toml");
                (db.clone(), cfg, db.to_string_lossy().to_string())
            }
        };

        let old_path = self.state.read(cx).settings.resolve_db_path();
        if old_path == target_db {
            cx.notify();
            return;
        }

        // Drain usage writes before checkpointing. This handler runs on the UI
        // thread without yielding until the migration and restart are requested.
        if !clippi_core::services::usage_touch::flush() {
            cx.emit(SettingsEvent::DataError(
                I18nKey::ErrUsagePending.text().into(),
            ));
            return;
        }
        // Checkpoint the current WAL so we have a consistent DB file to work with.
        {
            let s = self.state.read(cx);
            if let Err(e) = s.db.checkpoint_for_migration() {
                log::error!("checkpoint failed before reset: {e}");
                cx.emit(SettingsEvent::DataError(format!(
                    "{}: {e}",
                    I18nKey::ErrDataOp.text()
                )));
                return;
            }
        }

        // ── Determine merge vs. fresh-migrate ──
        if target_db.exists() {
            // ── Smart merge: target already has data ──
            self.apply_reset_with_merge(
                &old_path,
                &target_db,
                &target_config,
                &new_db_path,
                &exe_dir,
                dialog.selected,
                cx,
            );
        } else {
            // ── Fresh migration: target is empty ──
            match migrate_database(&old_path, &target_db) {
                Ok(()) => {
                    // The merge branch copies images too; keep both paths in
                    // sync so the new directory owns its cache and thumbnails.
                    let copied = clippi_core::core::paths::merge_cache_dirs(&old_path, &target_db);
                    if copied > 0 {
                        log::info!("reset: copied {copied} cached files");
                    }
                    // The copied database still stores absolute paths into the
                    // old data directory; rewrite them to the new one.
                    match remap_migrated_paths(&old_path, &target_db) {
                        Ok(changed) => {
                            if changed > 0 {
                                log::info!("reset: rewrote {changed} cached paths");
                            }
                        }
                        Err(e) => {
                            log::error!("reset: {e}");
                            cx.emit(SettingsEvent::DataError(format!(
                                "{}: {e}",
                                I18nKey::ErrDataOp.text()
                            )));
                            return;
                        }
                    }
                    let mut settings = self.state.read(cx).settings.clone();
                    settings.db_path = new_db_path.to_string();
                    self.finalize_reset(&target_config, settings, &exe_dir, dialog.selected, cx);
                }
                Err(e) => {
                    cx.emit(SettingsEvent::DataError(e));
                }
            }
        }
    }

    /// Merge the current database + config into an already-existing target.
    #[allow(clippy::too_many_arguments)]
    fn apply_reset_with_merge(
        &mut self,
        old_path: &std::path::Path,
        target_db: &std::path::Path,
        target_config: &std::path::Path,
        new_db_path: &str,
        exe_dir: &std::path::Path,
        selected: StorageMode,
        cx: &mut Context<Self>,
    ) {
        // ── 1. Open the target database and merge the current DB into it. ──
        // A failed merge must never fall back to copying the source over the
        // target: the target already holds its own history, and the user chose
        // "merge" on that promise. Abort and leave both databases untouched.
        let target = match clippi_core::core::db::Database::open(&target_db.to_string_lossy()) {
            Ok(target) => target,
            Err(e) => {
                log::error!("reset: failed to open target DB: {e}");
                cx.emit(SettingsEvent::DataError(format!(
                    "{}: {e}",
                    I18nKey::ErrDataOp.text()
                )));
                return;
            }
        };
        match target.merge_from(old_path) {
            Ok(stats) => {
                log::info!(
                    "reset: merged DB — items +{}/~{} tags +{}/~{}",
                    stats.items_added,
                    stats.items_updated,
                    stats.tags_added,
                    stats.tags_updated,
                );
            }
            Err(e) => {
                log::error!("reset: DB merge failed: {e}");
                cx.emit(SettingsEvent::DataError(format!(
                    "{}: {e}",
                    I18nKey::ErrDataOp.text()
                )));
                return;
            }
        }

        // ── 2. Merge config files if the target already has one. ──
        let source_settings = self.state.read(cx).settings.clone();
        let merged = if target_config.exists() {
            match std::fs::read_to_string(target_config) {
                Ok(content) => {
                    match toml::from_str::<clippi_core::core::settings::AppSettings>(&content) {
                        Ok(target_settings) => clippi_core::core::settings::merge_configs(
                            &source_settings,
                            &target_settings,
                            new_db_path,
                        ),
                        Err(e) => {
                            log::warn!("reset: failed to parse target config, using source: {e}");
                            let mut s = source_settings.clone();
                            s.db_path = new_db_path.to_string();
                            s
                        }
                    }
                }
                Err(e) => {
                    log::warn!("reset: failed to read target config, using source: {e}");
                    let mut s = source_settings.clone();
                    s.db_path = new_db_path.to_string();
                    s
                }
            }
        } else {
            let mut s = source_settings;
            s.db_path = new_db_path.to_string();
            s
        };
        // ── 3. Merge cached files (images + file cache). ──
        let copied = clippi_core::core::paths::merge_cache_dirs(old_path, target_db);
        if copied > 0 {
            log::info!("reset: copied {copied} cached files");
        }
        // ── 4. Rewrite cached absolute paths to the new directory. ──
        match remap_migrated_paths(old_path, target_db) {
            Ok(changed) => {
                if changed > 0 {
                    log::info!("reset: rewrote {changed} cached paths");
                }
            }
            Err(e) => {
                log::error!("reset: {e}");
                cx.emit(SettingsEvent::DataError(format!(
                    "{}: {e}",
                    I18nKey::ErrDataOp.text()
                )));
                return;
            }
        }

        self.finalize_reset(target_config, merged, exe_dir, selected, cx);
    }

    /// Save config to target location, clean up exe-dir config if switching to
    /// system mode, spawn new process, and quit.
    fn finalize_reset(
        &mut self,
        target_config: &std::path::Path,
        settings: clippi_core::core::settings::AppSettings,
        exe_dir: &std::path::Path,
        selected: StorageMode,
        cx: &mut Context<Self>,
    ) {
        // Save config to the target location explicitly. Use the same atomic
        // temp+rename path as normal settings saves: a crash mid-write must not
        // leave a truncated `clippi.toml` for the restarted process.
        if let Some(parent) = target_config.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = settings.save_atomic_to(target_config) {
            log::error!("reset: failed to save target config: {e}");
            cx.emit(SettingsEvent::DataError(e));
            return;
        }

        // When switching to system mode, remove the old config from the
        // exe dir so that is_portable_mode() returns false on next startup.
        if selected == StorageMode::System {
            if let Err(e) = std::fs::remove_file(exe_dir.join("clippi.toml")) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::error!("reset: failed to remove portable config: {e}");
                    cx.emit(SettingsEvent::DataError(format!(
                        "{}: {e}",
                        I18nKey::ErrDataOp.text()
                    )));
                    return;
                }
            }
        }

        match clippi_core::core::settings::spawn_new_process() {
            Ok(()) => {
                self.state.update(cx, |s, _cx| s.settings = settings);
            }
            Err(e) => {
                // The target config/database are already in place; a manual
                // restart will pick them up. Quit as before instead of leaving
                // a process whose in-memory settings and open DB disagree.
                log::error!("reset: failed to start the restarted process: {e}");
            }
        }
        cx.quit();
    }

    /// Render the reset-data-directory dialog overlay.
    pub fn render_reset_data_dialog(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let dialog = match &self.reset_data_dialog {
            Some(d) => d.clone(),
            None => return div().into_any_element(),
        };

        let p = self.palette;
        // 对话框是不透底浮层，不能用半透明的卡片面 `layer`。
        let surface = p.flyout;
        let accent = p.accent;
        let accent_soft = p.accent_soft();
        let text_1 = p.ink;
        let text_3 = p.ink_3;
        let divider = p.stroke;

        let this = cx.entity().clone();

        crate::ui::components::modal_overlay::modal_overlay()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, {
                let this = this.clone();
                move |_ev, _window, cx| {
                    cx.stop_propagation();
                    this.update(cx, |panel, cx| {
                        panel.dismiss_reset_dialog(cx);
                    });
                }
            })
            .child(
                div()
                    .w(px(300.))
                    .bg(surface)
                    .rounded(Radius::Card.scaled())
                    .border(px(1.))
                    .border_color(divider)
                    .p(px(16.))
                    .occlude()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    // --- Title ---
                    .child(
                        div()
                            .text_size(fs(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(text_1)
                            .child(I18nKey::ResetDataDirStep1Title.text()),
                    )
                    // --- Description ---
                    .child(
                        div()
                            .text_size(fs(12.))
                            .text_color(text_3)
                            .child(I18nKey::DescStorageChoose.text()),
                    )
                    // --- Option: Portable ---
                    .child({
                        let selected = dialog.selected == StorageMode::Portable;
                        let this = this.clone();
                        div()
                            .rounded(px(8.))
                            .border(px(1.))
                            .border_color(if selected { accent } else { divider })
                            .bg(if selected {
                                accent_soft
                            } else {
                                p.background.opacity(0.)
                            })
                            .p(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .cursor(CursorStyle::PointingHand)
                            .on_mouse_down(MouseButton::Left, move |_ev, _window, cx| {
                                cx.stop_propagation();
                                this.update(cx, |panel, cx| {
                                    if let Some(ref mut d) = panel.reset_data_dialog {
                                        d.selected = StorageMode::Portable;
                                    }
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .text_size(fs(12.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(text_1)
                                    .child(I18nKey::StoragePortable.text()),
                            )
                            .child(
                                div()
                                    .text_size(fs(10.))
                                    .text_color(text_3)
                                    .child(dialog.portable_path.clone()),
                            )
                    })
                    // --- Option: System ---
                    .child({
                        let selected = dialog.selected == StorageMode::System;
                        let this = this.clone();
                        div()
                            .rounded(px(8.))
                            .border(px(1.))
                            .border_color(if selected { accent } else { divider })
                            .bg(if selected {
                                accent_soft
                            } else {
                                p.background.opacity(0.)
                            })
                            .p(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .cursor(CursorStyle::PointingHand)
                            .on_mouse_down(MouseButton::Left, move |_ev, _window, cx| {
                                cx.stop_propagation();
                                this.update(cx, |panel, cx| {
                                    if let Some(ref mut d) = panel.reset_data_dialog {
                                        d.selected = StorageMode::System;
                                    }
                                    cx.notify();
                                });
                            })
                            .child(
                                div()
                                    .text_size(fs(12.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(text_1)
                                    .child(I18nKey::SystemDefault.text()),
                            )
                            .child(
                                div()
                                    .text_size(fs(10.))
                                    .text_color(text_3)
                                    .child(dialog.system_path.clone()),
                            )
                    })
                    // --- Button row ---
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.))
                            .mt(px(4.))
                            // --- Cancel ---
                            .child({
                                let this = this.clone();
                                widgets::btn_small(
                                    &p,
                                    "reset-data-cancel",
                                    I18nKey::BtnCancel.text(),
                                    None,
                                    widgets::Tone::Plain,
                                )
                                .on_click(move |_, _window, cx| {
                                    cx.stop_propagation();
                                    this.update(cx, |panel, cx| {
                                        panel.dismiss_reset_dialog(cx);
                                    });
                                })
                            })
                            // --- Apply ---
                            .child({
                                let this = this.clone();
                                // 第 1 步的确认钮：冷静期未走完时禁用，原文案后接秒数。
                                let holding = self
                                    .reset_data_hold
                                    .as_ref()
                                    .is_some_and(|h| h.remaining() > 0);
                                let label: String = if holding {
                                    I18nKey::DialogHoldLabel.fmt(&[
                                        I18nKey::DialogStepContinue.text(),
                                        &self
                                            .reset_data_hold
                                            .as_ref()
                                            .map_or(0, |h| h.remaining())
                                            .to_string(),
                                    ])
                                } else {
                                    I18nKey::DialogStepContinue.text().into()
                                };
                                widgets::btn_small(
                                    &p,
                                    "reset-data-apply",
                                    label,
                                    None,
                                    widgets::Tone::Danger,
                                )
                                .inert_dimmed(holding)
                                .on_click(move |_, _window, cx| {
                                    cx.stop_propagation();
                                    this.update(cx, |panel, cx| {
                                        panel.advance_reset_data_dir(cx);
                                    });
                                })
                            }),
                    ),
            )
            .into_any_element()
    }
}

/// Rewrite cached absolute paths in a database that was just copied or merged
/// into a new data directory, so image previews and file entries keep working
/// after the old directory is gone.
fn remap_migrated_paths(
    old_db: &std::path::Path,
    new_db: &std::path::Path,
) -> Result<usize, String> {
    let old_dir = old_db
        .parent()
        .ok_or_else(|| "source database has no parent directory".to_string())?;
    let new_dir = new_db
        .parent()
        .ok_or_else(|| "target database has no parent directory".to_string())?;
    let db = clippi_core::core::db::Database::open_for_job(&new_db.to_string_lossy())
        .map_err(|e| format!("open migrated database: {e}"))?;
    db.remap_cached_paths(old_dir, new_dir)
        .map_err(|e| format!("rewrite cached paths: {e}"))
}
