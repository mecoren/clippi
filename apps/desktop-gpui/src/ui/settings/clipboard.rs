//! Clipboard settings tab — sort, card height, source app, scroll, copy, hover, OCR, QR.

use crate::ui::font::fs;
use gpui::*;

use super::SettingsPanel;
use crate::ui::components::slider::{SliderDetent, SteppedSlider};
use crate::ui::components::wait_switch::WaitToggleSwitch;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::services::copy_sound::{preview_sound, SOUND_LIST};

/// Height of the collapsed copy-sound card (header only).
const SOUND_CARD_COLLAPSED: f32 = 52.0;
/// Height of the sound slider footer (track band + label band + padding).
const SOUND_FOOTER_HEIGHT: f32 = 58.0;
/// Height of the expanded copy-sound card: header + divider + slider footer.
const SOUND_CARD_EXPANDED: f32 = SOUND_CARD_COLLAPSED + 1.0 + SOUND_FOOTER_HEIGHT;

impl SettingsPanel {
    pub fn render_clipboard_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self.state.clone();
        let this = cx.entity().clone();
        let window_manager = self.window_manager.clone();

        // --- Snapshot current values from AppState ---
        let app = self.state.read(cx);
        let sort_by_created = app.settings.sort_by_created;
        let record_images = app.settings.record_images;
        let record_files = app.settings.record_files;
        let search_favorites_first = app.settings.search_favorites_first;
        let card_height_mode = app.settings.card_height_mode.clone();
        let plain_content_preview = app.settings.plain_content_preview;
        let merge_separator = app.settings.merge_separator_mode().to_string();
        let click_actions = app.settings.click_actions();
        let left_click_single = click_actions.single.id().to_string();
        let left_click_double = click_actions.double.id().to_string();
        let middle_click = click_actions.middle.id().to_string();
        let show_source_app = app.settings.show_source_app;
        let auto_scroll_to_top = app.settings.auto_scroll_to_top;
        let copy_as_plain_text = app.settings.copy_as_plain_text;
        let edit_auto_save = app.settings.edit_auto_save;
        let show_original_on_hover = app.settings.show_original_on_hover;
        let preview_hover_enabled = app.settings.preview_hover_enabled;
        let preview_hover_delay = app.settings.preview_hover_delay_normalized();
        let ocr_enabled = app.settings.ocr_enabled;
        let qr_enabled = app.settings.qr_enabled;
        let auto_detect_links = app.settings.auto_detect_links;
        let delete_link_source = app.settings.delete_source_after_link_extraction;
        let auto_focus_search = app.settings.auto_focus_search;
        let clear_search_on_show = app.settings.clear_search_on_show;
        let confirm_delete = app.settings.confirm_delete;
        let auto_fetch_url_title = app.settings.auto_fetch_url_title;
        let filter_foreign_paths = app.settings.filter_foreign_paths;
        let copy_sound_enabled = app.settings.copy_sound_enabled;
        let copy_sound_file = app.settings.copy_sound_file.clone();
        // --- borrow released here — `app` is a &AppState reference ---

        let p = self.palette;
        let divider = p.stroke;
        let text_1 = p.ink;
        let text_3 = p.ink_3;

        let mut container = div().flex().flex_col().gap(px(12.)).pt(px(8.));

        let capture_rows: Vec<AnyElement> = vec![
            self.render_toggle_row(
                I18nKey::SettingRecordImages,
                I18nKey::DescRecordImagesOn,
                I18nKey::DescRecordImagesOff,
                record_images,
                window,
                cx,
                {
                    let window_manager = window_manager.clone();
                    move |state, _this, _window, cx| {
                        let enabled = state.update(cx, |s, _cx| {
                            s.settings.record_images = !s.settings.record_images;
                            s.settings.save();
                            s.settings.record_images
                        });
                        window_manager.update(cx, |wm, _cx| wm.set_record_images(enabled));
                    }
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingRecordFiles,
                I18nKey::DescRecordFilesOn,
                I18nKey::DescRecordFilesOff,
                record_files,
                window,
                cx,
                move |state, _this, _window, cx| {
                    let enabled = state.update(cx, |s, _cx| {
                        s.settings.record_files = !s.settings.record_files;
                        s.settings.save();
                        s.settings.record_files
                    });
                    window_manager.update(cx, |wm, _cx| wm.set_record_files(enabled));
                },
            )
            .into_any_element(),
        ];
        container =
            container.child(self.settings_group(I18nKey::TabClipboard.text(), capture_rows));
        let edit_rows = vec![self
            .render_toggle_row(
                I18nKey::SettingEditAutoSave,
                I18nKey::DescEditAutoSaveOn,
                I18nKey::DescEditAutoSaveOff,
                edit_auto_save,
                window,
                cx,
                |state, _this, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.settings.edit_auto_save = !s.settings.edit_auto_save;
                        s.settings.save();
                        cx.notify();
                    });
                },
            )
            .into_any_element()];
        container = container.child(self.settings_group(I18nKey::EditPanelTitle.text(), edit_rows));

        // --- List & display ---
        let mut source_rows = vec![self
            .render_toggle_row(
                I18nKey::SettingShowSource,
                I18nKey::DescShowSourceOn,
                I18nKey::DescShowSourceOff,
                show_source_app,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.toggle_show_source_app();
                        _cx.notify();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: true,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element()];
        if show_source_app {
            let source_row = self
                .render_toggle_row(
                    I18nKey::SourceAppFilterEnable,
                    I18nKey::SourceAppFilterDesc,
                    I18nKey::SourceAppFilterDesc,
                    self.state.read(cx).settings.source_app_filter_enabled,
                    window,
                    cx,
                    |state, this, _window, cx| {
                        state.update(cx, |state, cx| {
                            state.toggle_source_app_filter_enabled();
                            cx.notify();
                        });
                        this.update(cx, |_, cx| {
                            cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                                reload_items: true,
                                scroll_to_top: true,
                            });
                        });
                    },
                )
                .into_any_element();

            source_rows.push(source_row);
            if self.state.read(cx).settings.source_app_filter_enabled {
                source_rows.push(
                    self.render_toggle_row(
                        I18nKey::SourceAppResetOnShow,
                        I18nKey::SourceAppResetOnShowDesc,
                        I18nKey::SourceAppResetOnShowDesc,
                        self.state.read(cx).settings.reset_source_filter_on_show,
                        window,
                        cx,
                        |state, _, _, cx| {
                            state.update(cx, |state, cx| {
                                state.settings.reset_source_filter_on_show =
                                    !state.settings.reset_source_filter_on_show;
                                state.settings.save();
                                cx.notify();
                            });
                        },
                    )
                    .into_any_element(),
                );
            }
        }
        container =
            container.child(self.settings_group(I18nKey::GroupSourceApp.text(), source_rows));

        let list_rows: Vec<AnyElement> = vec![
            self.render_toggle_row(
                I18nKey::SettingSortCreated,
                I18nKey::DescSortFirst,
                I18nKey::DescSortLast,
                sort_by_created,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.sort_by_created = !s.settings.sort_by_created;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: true,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingSearchFavoritesFirst,
                I18nKey::DescSearchFavoritesFirstOn,
                I18nKey::DescSearchFavoritesFirstOff,
                search_favorites_first,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.search_favorites_first = !s.settings.search_favorites_first;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: true,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingScrollTop,
                I18nKey::DescScrollTopOn,
                I18nKey::DescScrollTopOff,
                auto_scroll_to_top,
                window,
                cx,
                |state, this, _window, _cx| {
                    let scroll_to_top = state.update(_cx, |s, _cx| {
                        s.settings.auto_scroll_to_top = !s.settings.auto_scroll_to_top;
                        s.settings.save();
                        s.settings.auto_scroll_to_top
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top,
                        });
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingAutoFocusSearch,
                I18nKey::DescAutoFocusSearchOn,
                I18nKey::DescAutoFocusSearchOff,
                auto_focus_search,
                window,
                cx,
                |state, _this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.auto_focus_search = !s.settings.auto_focus_search;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingConfirmDelete,
                I18nKey::DescConfirmDeleteOn,
                I18nKey::DescConfirmDeleteOff,
                confirm_delete,
                window,
                cx,
                |state, _this, _window, cx| {
                    state.update(cx, |s, _cx| {
                        s.settings.confirm_delete = !s.settings.confirm_delete;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingClearSearchOnShow,
                I18nKey::DescClearSearchOnShowOn,
                I18nKey::DescClearSearchOnShowOff,
                clear_search_on_show,
                window,
                cx,
                |state, _this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.clear_search_on_show = !s.settings.clear_search_on_show;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
        ];
        container =
            container.child(self.settings_group(I18nKey::GroupListDisplay.text(), list_rows));

        // --- Card layout ---
        let mut card_rows: Vec<AnyElement> = vec![{
            let state = state.clone();
            let this = this.clone();
            self.setting_row_with_tabs(
                I18nKey::SettingCardHeight.text(),
                I18nKey::DescCardHeight.text(),
                "settings-card-height",
                &[
                    ("high", I18nKey::CardHeightTall.text()),
                    ("medium", I18nKey::CardHeightMed.text()),
                    ("low", I18nKey::CardHeightShort.text()),
                    ("auto", I18nKey::CardHeightAuto.text()),
                ],
                &card_height_mode,
                move |key, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.card_height_mode = key.to_string();
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top: false,
                        });
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        }
        .into_any_element()];
        card_rows.push(
            {
                let this = this.clone();
                self.render_toggle_row(
                    I18nKey::SettingPlainContent,
                    I18nKey::DescPlainContentOn,
                    I18nKey::DescPlainContentOff,
                    plain_content_preview,
                    window,
                    cx,
                    move |state, _this, _window, cx| {
                        state.update(cx, |s, _s_cx| {
                            s.settings.plain_content_preview = !s.settings.plain_content_preview;
                            s.settings.save();
                        });
                        this.update(cx, |_panel, cx| {
                            cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                                reload_items: false,
                                scroll_to_top: false,
                            });
                            cx.notify();
                        });
                    },
                )
            }
            .into_any_element(),
        );
        container =
            container.child(self.settings_group(I18nKey::GroupCardLayout.text(), card_rows));

        // --- Merge & batch paste ---
        let merge_rows: Vec<AnyElement> = vec![{
            let state = state.clone();
            self.setting_row_with_tabs(
                I18nKey::SettingMergeSeparator.text(),
                I18nKey::DescMergeSeparator.text(),
                "settings-merge-separator",
                &[
                    ("newline", I18nKey::MergeSepNewline.text()),
                    ("space", I18nKey::MergeSepSpace.text()),
                    ("comma", I18nKey::MergeSepComma.text()),
                    ("none", I18nKey::MergeSepNone.text()),
                ],
                &merge_separator,
                move |key, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.merge_separator = key.to_string();
                        s.settings.save();
                    });
                },
                window,
                cx,
            )
        }
        .into_any_element()];
        container =
            container.child(self.settings_group(I18nKey::GroupMergePaste.text(), merge_rows));

        // --- Hover preview ---
        let mut preview_rows: Vec<AnyElement> = vec![self
            .render_toggle_row(
                I18nKey::SettingPreviewHover,
                I18nKey::DescPreviewHoverOn,
                I18nKey::DescPreviewHoverOff,
                preview_hover_enabled,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.preview_hover_enabled = !s.settings.preview_hover_enabled;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top: false,
                        });
                        cx.notify();
                    });
                },
            )
            .into_any_element()];
        if preview_hover_enabled {
            let delay_key = match preview_hover_delay {
                300 => "300",
                1000 => "1000",
                _ => "500",
            };
            preview_rows.push(
                self.setting_row_with_tabs(
                    I18nKey::SettingPreviewDelay.text(),
                    I18nKey::DescPreviewDelay.text(),
                    "settings-preview-delay",
                    &[
                        ("300", I18nKey::PreviewDelayFast.text()),
                        ("500", I18nKey::PreviewDelayNormal.text()),
                        ("1000", I18nKey::PreviewDelaySlow.text()),
                    ],
                    delay_key,
                    {
                        let state = state.clone();
                        let this = this.clone();
                        move |key, _window, _cx| {
                            let delay = key.parse::<u32>().unwrap_or(500);
                            state.update(_cx, |s, _cx| {
                                s.settings.preview_hover_delay_ms = delay;
                                s.settings.save();
                            });
                            this.update(_cx, |_panel, cx| {
                                cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                                    reload_items: false,
                                    scroll_to_top: false,
                                });
                                cx.notify();
                            });
                        }
                    },
                    window,
                    cx,
                )
                .into_any_element(),
            );
        }
        container =
            container.child(self.settings_group(I18nKey::GroupPreview.text(), preview_rows));

        // --- Pointer actions ---
        let pointer_rows: Vec<AnyElement> = vec![
            self.render_click_action_row(
                I18nKey::SettingLeftClickSingle.text(),
                "settings-left-click-single",
                &left_click_single,
                ClickActionSlot::Single,
                window,
                cx,
            ),
            self.render_click_action_row(
                I18nKey::SettingLeftClickDouble.text(),
                "settings-left-click-double",
                &left_click_double,
                ClickActionSlot::Double,
                window,
                cx,
            ),
            self.render_click_action_row(
                I18nKey::SettingMiddleClick.text(),
                "settings-middle-click",
                &middle_click,
                ClickActionSlot::Middle,
                window,
                cx,
            ),
        ];
        container =
            container.child(self.settings_group(I18nKey::GroupPointerActions.text(), pointer_rows));

        // --- Copy & paste ---
        let paste_rows: Vec<AnyElement> = vec![
            self.render_toggle_row(
                I18nKey::SettingCopyPlain,
                I18nKey::DescCopyPlainOn,
                I18nKey::DescCopyPlainOff,
                copy_as_plain_text,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.copy_as_plain_text = !s.settings.copy_as_plain_text;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingShowOriginal,
                I18nKey::DescShowOriginalOn,
                I18nKey::DescShowOriginalOff,
                show_original_on_hover,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.show_original_on_hover = !s.settings.show_original_on_hover;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
        ];
        container =
            container.child(self.settings_group(I18nKey::GroupCopyPaste.text(), paste_rows));

        // --- Content detection ---
        let mut detect_rows: Vec<AnyElement> = vec![
            self.render_toggle_row(
                I18nKey::SettingDetectLinks,
                I18nKey::DescDetectLinksOn,
                I18nKey::DescDetectLinksOff,
                auto_detect_links,
                window,
                cx,
                |state, _this, _window, cx| {
                    state.update(cx, |s, _cx| {
                        s.settings.auto_detect_links = !s.settings.auto_detect_links;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingOcr,
                I18nKey::DescOcrOn,
                I18nKey::DescOcrOff,
                ocr_enabled,
                window,
                cx,
                |state, _this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.ocr_enabled = !s.settings.ocr_enabled;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingQr,
                I18nKey::DescQrOn,
                I18nKey::DescQrOff,
                qr_enabled,
                window,
                cx,
                |state, _this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.qr_enabled = !s.settings.qr_enabled;
                        s.settings.save();
                    });
                },
            )
            .into_any_element(),
            self.render_toggle_row(
                I18nKey::SettingAutoFetchUrlTitle,
                I18nKey::DescFetchUrlTitleOn,
                I18nKey::DescFetchUrlTitleOff,
                auto_fetch_url_title,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.auto_fetch_url_title = !s.settings.auto_fetch_url_title;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: false,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
        ];
        if auto_detect_links {
            detect_rows.insert(
                1,
                self.render_toggle_row(
                    I18nKey::SettingDeleteLinkSource,
                    I18nKey::DescDeleteLinkSourceOn,
                    I18nKey::DescDeleteLinkSourceOff,
                    delete_link_source,
                    window,
                    cx,
                    |state, _this, _window, cx| {
                        state.update(cx, |s, _| {
                            s.settings.delete_source_after_link_extraction =
                                !s.settings.delete_source_after_link_extraction;
                            s.settings.save();
                        });
                    },
                )
                .into_any_element(),
            );
        }
        container =
            container.child(self.settings_group(I18nKey::GroupContentDetect.text(), detect_rows));

        // --- Sound ---
        let sound_rows: Vec<AnyElement> = vec![{
            let state = state.clone();
            let this = this.clone();
            let this_preview = this.clone();
            let enabled = copy_sound_enabled;
            let current = copy_sound_file.clone();
            // Plain digits: the label already sits inside a filled badge, so
            // the circled "①" forms would read as a circle inside a circle.
            let nums = ["1", "2", "3", "4", "5", "6"];
            let active_sound = SOUND_LIST
                .iter()
                .position(|(filename, _)| *filename == current)
                .unwrap_or(0);
            let gen = self.copy_sound_anim_gen;
            let key = gen.wrapping_add(if enabled { 1 } else { 0 } << 32);
            let card_h = Self::transition_f32(
                window,
                cx,
                ("copy-sound-h", key),
                if enabled {
                    SOUND_CARD_COLLAPSED
                } else {
                    SOUND_CARD_EXPANDED
                },
                if enabled {
                    SOUND_CARD_EXPANDED
                } else {
                    SOUND_CARD_COLLAPSED
                },
            );
            let footer_opacity = Self::transition_f32(
                window,
                cx,
                ("copy-sound-fo", key),
                if enabled { 0.0 } else { 1.0 },
                if enabled { 1.0 } else { 0.0 },
            );
            let drag = self.slider_drag("copy-sound-slider", active_sound);
            let colors = self.slider_colors();
            let detents: Vec<SliderDetent> = SOUND_LIST
                .iter()
                .enumerate()
                .map(|(i, _)| SliderDetent::major(nums.get(i).copied().unwrap_or("●")))
                .collect();

            div()
                .h(px(card_h))
                .overflow_hidden()
                .flex()
                .flex_col()
                // Header: label + toggle
                .child(
                    div()
                        .h(px(52.))
                        .flex_shrink_0()
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .max_w_full()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_size(fs(12.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(text_1)
                                        .child(I18nKey::SettingCopySound.text()),
                                )
                                .child(
                                    div()
                                        .max_w_full()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_size(fs(10.))
                                        .text_color(text_3)
                                        .child(if enabled {
                                            I18nKey::DescCopySoundOn.text()
                                        } else {
                                            I18nKey::DescCopySoundOff.text()
                                        }),
                                ),
                        )
                        .child(
                            div().flex_shrink_0().child(
                                WaitToggleSwitch::new(
                                    "copy-sound",
                                    I18nKey::SettingCopySound.text(),
                                )
                                .value(enabled)
                                .on_change({
                                    let state = state.clone();
                                    let this = this.clone();
                                    move |_window, cx| {
                                        state.update(cx, |s, _cx| {
                                            s.settings.copy_sound_enabled =
                                                !s.settings.copy_sound_enabled;
                                            s.settings.save();
                                        });
                                        this.update(cx, |panel, cx| {
                                            panel.copy_sound_anim_gen =
                                                panel.copy_sound_anim_gen.wrapping_add(1);
                                            cx.emit(
                                                super::SettingsEvent::ClipboardSettingsChanged {
                                                    reload_items: false,
                                                    scroll_to_top: false,
                                                },
                                            );
                                        });
                                    }
                                }),
                            ),
                        ),
                )
                // Footer: bare detent slider — no fill, the knob rides the
                // six numbered stops and each stop previews its sound.
                .child(
                    div()
                        .h(px(SOUND_FOOTER_HEIGHT))
                        .flex_shrink_0()
                        .opacity(footer_opacity)
                        .border_t(px(1.))
                        .border_color(divider)
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .child(
                            SteppedSlider::new("copy-sound-slider", detents)
                                .value(active_sound)
                                .show_fill(false)
                                .badge_labels(true)
                                .label_inset(14.)
                                .drag_state(drag)
                                .colors(colors)
                                .on_change(move |index, _window, cx| {
                                    let Some(&(filename, _)) = SOUND_LIST.get(index) else {
                                        return;
                                    };
                                    preview_sound(filename);
                                    state.update(cx, |s, _cx| {
                                        s.settings.copy_sound_file = filename.to_string();
                                        s.settings.save();
                                    });
                                    this.update(cx, |_panel, cx| cx.notify());
                                })
                                .on_preview(move |_window, cx| {
                                    this_preview.update(cx, |_panel, cx| cx.notify());
                                }),
                        ),
                )
        }
        .into_any_element()];
        container = container.child(self.settings_group(I18nKey::GroupSound.text(), sound_rows));

        // --- Filtering ---
        let filter_rows: Vec<AnyElement> = vec![
            {
                let this = this.clone();
                let selected = &self.state.read(cx).settings.privacy_protection_types;
                let count = ["secret", "phone", "email", "link"]
                    .into_iter()
                    .filter(|kind| selected.iter().any(|value| value == kind))
                    .count();
                self.setting_row_opener(
                    "settings-privacy-types",
                    I18nKey::PrivacyTypes.text(),
                    &I18nKey::PrivacyTypesDesc.fmt(&[&count.to_string()]),
                    move |_window, cx| {
                        this.update(cx, |panel, cx| {
                            let open = !panel.privacy_types_popup_open;
                            panel.close_app_list_popups();
                            panel.latest_hotkeys_popup_open = false;
                            panel.privacy_types_popup_open = open;
                            cx.notify();
                        });
                    },
                )
                .into_any_element()
            },
            self.render_toggle_row(
                I18nKey::SettingFilterForeignPaths,
                I18nKey::DescFilterForeignPathsOn,
                I18nKey::DescFilterForeignPathsOff,
                filter_foreign_paths,
                window,
                cx,
                |state, this, _window, _cx| {
                    state.update(_cx, |s, _cx| {
                        s.settings.filter_foreign_paths = !s.settings.filter_foreign_paths;
                        s.settings.save();
                    });
                    this.update(_cx, |_panel, cx| {
                        cx.emit(super::SettingsEvent::ClipboardSettingsChanged {
                            reload_items: true,
                            scroll_to_top: false,
                        });
                    });
                },
            )
            .into_any_element(),
            {
                let this_click = this.clone();
                let count = self.state.read(cx).settings.clipboard_app_blacklist.len();
                let desc = I18nKey::ClipboardAppBlacklistCount.fmt(&[&count.to_string()]);
                self.setting_row_opener(
                    "settings-clipboard-blacklist",
                    I18nKey::ClipboardAppBlacklistTitle.text(),
                    &desc,
                    move |_window, cx| {
                        this_click.update(cx, |panel, cx| {
                            panel.toggle_app_blacklist_popup();
                            cx.notify();
                        });
                    },
                )
            }
            .into_any_element(),
        ];
        container =
            container.child(self.settings_group(I18nKey::GroupFiltering.text(), filter_rows));

        container
    }

    /// 一行「手势 → 动作」三选一（无动作 / 仅复制 / 粘贴）。
    ///
    /// 三行共用同一个数据源：`AppSettings::click_actions` 的解析结果。选中后
    /// 写回对应字段的显式值，从此不再回看旧的 `paste_click_mode`。
    fn render_click_action_row(
        &self,
        label: &str,
        id: &'static str,
        current: &str,
        slot: ClickActionSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.state.clone();
        // 「顺序即展示顺序」由 `ClickAction::ALL` 保证，新增动作只需改那一处。
        let options: Vec<(&'static str, &'static str)> =
            clippi_core::core::click_action::ClickAction::ALL
                .iter()
                .map(|action| {
                    (
                        action.id(),
                        clippi_core::core::i18n_keys::click_action_label(*action),
                    )
                })
                .collect();
        self.setting_row_with_tabs(
            label,
            I18nKey::DescPointerActions.text(),
            id,
            &options,
            current,
            move |key, _window, _cx| {
                state.update(_cx, |s, _cx| {
                    match slot {
                        ClickActionSlot::Single => s.settings.left_click_single = key.to_string(),
                        ClickActionSlot::Double => s.settings.left_click_double = key.to_string(),
                        ClickActionSlot::Middle => s.settings.middle_click = key.to_string(),
                    }
                    s.settings.save();
                });
            },
            window,
            cx,
        )
        .into_any_element()
    }
}

/// 指针动作设置行对应哪个字段。
#[derive(Debug, Clone, Copy)]
enum ClickActionSlot {
    Single,
    Double,
    Middle,
}
