//! Content host for the native hover flyout.
//!
//! The flyout is one non-activating window. It starts with the compact
//! `PreviewPanelView` and, after the hover dwell (or the "放大查看" button),
//! swaps to the full `PreviewWindowView` **inside the same window**. The native
//! window is a fixed transparent canvas; only the card rect inside it animates,
//! so no second window opens and no native resize happens mid-motion.

use gpui::prelude::FluentBuilder;
use gpui::*;

use clippi_core::core::types::ClipboardItem;
use clippi_core::platform::preview_flyout::LogicalRect;
use clippi_core::state::app::AppState;

use crate::ui::design::motion;
use crate::ui::design::palette::Palette;
use crate::ui::design::size::Radius;
use crate::ui::preview::connector::{panel_aligned_source, resolve_connector, ScreenRect};
use crate::ui::preview::connector_overlay::connector_canvas;
use crate::ui::preview::{PreviewPanelView, PreviewWindowView};
use crate::ui::widgets;

/// Full-preview card size; the prewarm layout and the expand target share it
/// so promotion never changes the TextView's measure width.
pub const EXPANDED_WIDTH: f32 = 760.;
pub const EXPANDED_HEIGHT: f32 = 560.;

pub struct PreviewFlyoutView {
    compact: Entity<PreviewPanelView>,
    expanded: Option<Entity<PreviewWindowView>>,
    /// The expanded view exists and owns the card (growing or at rest).
    revealed: bool,
    /// The expanded view is shrinking back to the compact sheet: it keeps its
    /// full layout size and stays clipped by the shrinking card until the
    /// spring settles, then it is dropped. Prevents the compact sheet from
    /// flashing over a still-large card during the collapse animation.
    closing: bool,
    state: Entity<AppState>,
    /// Logical screen origin of the fixed native canvas and the card's logical
    /// screen rect. The card animates inside the canvas; the window never moves.
    origin: (f32, f32),
    card: Option<LogicalRect>,
    /// Final card size while a grow/shrink animation runs. The content view
    /// is laid out at this size once and revealed by the card's rounded clip:
    /// a per-frame width change would make TextView remeasure every block of
    /// the document on every frame.
    anim_size: Option<(f32, f32)>,
    /// Card size when expansion started; drives the compact→expanded crossfade
    /// purely from the animated card geometry (no extra animation state).
    expand_from: Option<(f32, f32)>,
    /// Hovered source card for the in-canvas connector. `None` when the line
    /// is painted by the separate overlay window (macOS).
    source_card: Option<ScreenRect>,
}

impl PreviewFlyoutView {
    pub fn new(
        compact: Entity<PreviewPanelView>,
        state: Entity<AppState>,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            compact,
            expanded: None,
            revealed: false,
            closing: false,
            state,
            origin: (0., 0.),
            card: None,
            anim_size: None,
            expand_from: None,
            source_card: None,
        }
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.is_some() && !self.closing
    }

    pub fn item_id(&self, cx: &App) -> Option<i64> {
        self.expanded
            .as_ref()
            .and_then(|view| view.read(cx).item_id())
    }

    /// Build (or retarget) the full preview off-canvas during the hover dwell:
    /// its one-time parse and full measure land while the pointer rests, so
    /// promotion only reveals an already-laid-out document.
    pub fn prewarm(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        // Never swap the expanded content while it is growing or shrinking.
        if self.revealed || self.closing {
            return;
        }
        if let Some(view) = &self.expanded {
            let view = view.clone();
            view.update(cx, |view, cx| {
                if view.item_id() != Some(item.id) {
                    view.set_item(item, cx);
                }
            });
        } else {
            let state = self.state.clone();
            self.expanded = Some(cx.new(|cx| PreviewWindowView::new(state, item, None, cx)));
        }
        self.revealed = false;
        cx.notify();
    }

    /// Enter/leave the clip-reveal motion: while animating, the card owns the
    /// rounded clip, stroke and shadow, and the content views keep a fixed
    /// layout size; at rest the active view draws its own frame again.
    pub fn set_anim_size(&mut self, size: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let mut changed = false;
        if size.is_none() && self.closing {
            // Shrink finished: drop the expanded document and hand the frame
            // back to the compact sheet.
            self.closing = false;
            self.revealed = false;
            self.expand_from = None;
            if self.expanded.take().is_some() {
                changed = true;
            }
        }
        if self.anim_size != size {
            self.anim_size = size;
            let draw_frame = size.is_none();
            let compact = self.compact.clone();
            compact.update(cx, |panel, cx| panel.set_draw_frame(draw_frame, cx));
            if let Some(view) = &self.expanded {
                let view = view.clone();
                view.update(cx, |view, cx| view.set_draw_frame(draw_frame, cx));
            }
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Place the card inside the fixed canvas. Called once per animation frame
    /// with the same logical screen rect the connector line is fed.
    pub fn set_card_screen_rect(
        &mut self,
        origin: (f32, f32),
        rect: LogicalRect,
        cx: &mut Context<Self>,
    ) {
        self.origin = origin;
        self.card = Some(rect);
        // The list's cursor watchdog tracks the card (including the enlarged
        // one), not the canvas that spans the work area.
        let bounds = Bounds::new(point(px(rect.0), px(rect.1)), size(px(rect.2), px(rect.3)));
        self.compact
            .update(cx, |panel, _| panel.set_screen_bounds(bounds));
        cx.notify();
    }

    /// Hovered card rect for the connector. Windows paints the line in this
    /// window's canvas, so the flyout view owns the source end of the line.
    pub fn set_source_card(&mut self, card: ScreenRect, cx: &mut Context<Self>) {
        if self.source_card == Some(card) {
            return;
        }
        self.source_card = Some(card);
        cx.notify();
    }

    pub fn clear_source_card(&mut self, cx: &mut Context<Self>) {
        if self.source_card.take().is_some() {
            cx.notify();
        }
    }

    /// Swap the compact sheet for the full preview. The caller resizes the
    /// same native window to the returned size afterwards.
    pub fn expand(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        if self.closing {
            self.closing = false;
            self.revealed = false;
            self.expanded = None;
        }
        if let Some(view) = &self.expanded {
            let view = view.clone();
            view.update(cx, |view, cx| {
                if view.item_id() != Some(item.id) {
                    view.set_item(item, cx);
                }
            });
        } else {
            let state = self.state.clone();
            let view = cx.new(|cx| PreviewWindowView::new(state, item, None, cx));
            self.expanded = Some(view);
        }
        self.revealed = true;
        self.closing = false;
        self.expand_from = self.card.map(|rect| (rect.2, rect.3));
        cx.notify();
    }

    /// Start shrinking the expanded preview back into the compact sheet. The
    /// expanded view stays mounted until the spring settles so the shrinking
    /// card keeps showing the same document instead of flashing the compact
    /// one across a still-large card.
    pub fn begin_collapse(&mut self, cx: &mut Context<Self>) {
        if self.expanded.is_some() && self.revealed {
            self.closing = true;
            self.revealed = false;
            self.expand_from = None;
            cx.notify();
        } else {
            self.collapse(cx);
        }
    }

    /// Return to the compact sheet. Called before the native window hides, so
    /// the next hover starts small again.
    pub fn collapse(&mut self, cx: &mut Context<Self>) {
        let anim_changed = self.anim_size.take().is_some();
        self.closing = false;
        self.revealed = false;
        self.expand_from = None;
        if anim_changed {
            let compact = self.compact.clone();
            compact.update(cx, |panel, cx| panel.set_draw_frame(true, cx));
        }
        let dropped = self.expanded.take().is_some();
        if anim_changed || dropped {
            cx.notify();
        }
    }
}

/// Eased compact→expanded crossfade progress derived from the animated card
/// size. Returns 1.0 when no expansion geometry is available.
fn expand_progress(card: Option<LogicalRect>, from: Option<(f32, f32)>, to: (f32, f32)) -> f32 {
    let (Some(card), Some((from_w, from_h))) = (card, from) else {
        return 1.;
    };
    let mut progress: Option<f32> = None;
    let mut consider = |cur: f32, from: f32, to: f32| {
        if (to - from).abs() >= 1. {
            let p = ((cur - from) / (to - from)).clamp(0., 1.);
            progress = Some(progress.map_or(p, |old| old.max(p)));
        }
    };
    consider(card.2, from_w, to.0);
    consider(card.3, from_h, to.1);
    progress.unwrap_or(1.)
}

impl Render for PreviewFlyoutView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (x, y, width, height) = match self.card {
            Some(rect) => (
                rect.0 - self.origin.0,
                rect.1 - self.origin.1,
                rect.2,
                rect.3,
            ),
            None => (0., 0., EXPANDED_WIDTH, EXPANDED_HEIGHT),
        };
        let expanded = self.expanded.clone();
        let anim_size = self.anim_size;
        let revealed = self.revealed;
        let closing = self.closing;
        let expand_from = self.expand_from;
        let p = Palette::current(cx);
        let connector = self.source_card.zip(self.card).map(|(source, target)| {
            resolve_connector(panel_aligned_source(source, target), target)
        });
        let origin = self.origin;

        let animating = anim_size.is_some();
        let expand_anim = animating && revealed && expanded.is_some();
        let shrink_anim = animating && closing && expanded.is_some();
        let expand_eased = if expand_anim {
            motion::ease_out(expand_progress(
                self.card,
                expand_from,
                anim_size.unwrap_or((EXPANDED_WIDTH, EXPANDED_HEIGHT)),
            ))
        } else {
            1.
        };
        let mut card = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            // Clip-reveal motion: the card paints the rounded surface and
            // clips the content, which keeps the active view's layout size so
            // the document is laid out once instead of remeasured every frame.
            // gpui's overflow clip is rectangular, so the rounded edge must
            // come from the card's own background/border, not from a child.
            .when(animating, |card| {
                card.bg(p.flyout)
                    .rounded(Radius::Lg.scaled())
                    .overflow_hidden()
                    .border(px(1.))
                    .border_color(p.stroke)
                    .when(cfg!(target_os = "windows"), |card| {
                        card.shadow(widgets::flyout_shadow(p.dark))
                    })
            });
        let compact = self.compact.clone();
        // During a grow/shrink swap the expanded document owns the card; the
        // compact sheet stays visible only while it is the active content.
        let compact_visible = !(expand_anim || shrink_anim || closing && expanded.is_some());
        if compact_visible {
            card = match anim_size {
                // Same clip-reveal contract as the expanded document: the
                // sheet is laid out once at its final size while the card
                // rect springs, so a height change between two items never
                // re-flows the text on every animation frame.
                Some((w, h)) => card.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .w(px(w))
                        .h(px(h))
                        .child(compact.clone()),
                ),
                None => card.child(compact.clone()),
            };
        }
        if expand_anim {
            // Crossfade the compact excerpt into the full document while the
            // card grows, so promotion never snaps between two different
            // layouts on its first frame.
            let (from_w, from_h) = expand_from.unwrap_or((EXPANDED_WIDTH, EXPANDED_HEIGHT));
            let compact_opacity = 1. - expand_eased;
            if compact_opacity > 0.001 {
                card = card.child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(px(0.))
                        .w(px(from_w))
                        .h(px(from_h))
                        .opacity(compact_opacity)
                        .child(compact),
                );
            }
        }
        if let Some(view) = expanded {
            let wrapper = div().absolute();
            let wrapper = if shrink_anim {
                wrapper
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(EXPANDED_WIDTH))
                    .h(px(EXPANDED_HEIGHT))
                    .occlude()
            } else if expand_anim {
                wrapper
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(EXPANDED_WIDTH))
                    .h(px(EXPANDED_HEIGHT))
                    .opacity(expand_eased)
            } else if (revealed || closing) && anim_size.is_none() {
                wrapper.inset_0().occlude()
            } else {
                // Prewarm: measure the document at its final size while the
                // pointer rests, but paint nothing and swallow no hover. The
                // clip-reveal then promotes an already-laid-out TextView, so
                // the grow animation never reparses or remeasures the body.
                wrapper
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(EXPANDED_WIDTH))
                    .h(px(EXPANDED_HEIGHT))
                    .opacity(0.)
            };
            card = card.child(wrapper.child(view));
        }
        let mut root = div().size_full().relative().child(card);
        if let Some(geometry) = connector {
            // The connector is painted after the card, in the same window and
            // frame, so the endpoint dot sits on the panel edge and the line
            // can never lag a frame behind the growing/shrinking card.
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(connector_canvas(geometry, origin, p.accent, p.flyout)),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::expand_progress;

    #[test]
    fn expand_crossfade_runs_from_compact_size_to_expanded_size() {
        let from = Some((340., 300.));
        let to = (760., 560.);
        assert_eq!(expand_progress(Some((0., 0., 340., 300.)), from, to), 0.);
        assert_eq!(expand_progress(Some((0., 0., 760., 560.)), from, to), 1.);
        let middle = expand_progress(Some((0., 0., 550., 430.)), from, to);
        assert!((middle - 0.5).abs() < 1e-3, "middle progress {middle}");
        // No start geometry available: do not hide the expanded view.
        assert_eq!(expand_progress(None, from, to), 1.);
        assert_eq!(expand_progress(Some((0., 0., 340., 300.)), None, to), 1.);
    }
}
