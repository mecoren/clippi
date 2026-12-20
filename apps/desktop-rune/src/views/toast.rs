//! 底部提示条：浮在内容之上、水平居中、贴近底栏；信息走强调色文字、警告走 `ember`。

use rune::{El, col, el, row};

use crate::state::State;
use crate::theme::{Palette, Typography, radius, space};
use crate::ui;

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    let Some(toast) = &s.toast else {
        return el();
    };
    let fg = if toast.warning { p.ember } else { p.accent };
    el().key("toast-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            col()
                .w_full()
                .h_full()
                .justify_end()
                .items_center()
                .pb(44.0)
                .child(
                    row()
                        .key("toast")
                        .role("alert")
                        .label(toast.message.clone())
                        .h(32.0)
                        .px(space::XL)
                        .radius(radius::PILL)
                        .fill(p.tip)
                        .border(1.0, p.hairline)
                        .center_y()
                        .child(ui::label(toast.message.clone(), t.body, fg)),
                ),
        )
}
