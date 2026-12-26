#![cfg_attr(not(test), windows_subsystem = "windows")]

mod core;
mod state;
mod tray;
mod ui;

use crate::state::SharedAppState;
use crate::tray::{bottom_right_window_bounds, configure_tray_popup_window, TrayController};
use crate::ui::icons::EmbeddedIcons;
use crate::ui::popover::PopoverView;
use crate::ui::{POPOVER_COLLAPSED_HEIGHT, POPOVER_WIDTH};
use gpui::{px, size, App, AppContext, Application, WindowKind, WindowOptions};

fn main() {
    let state = SharedAppState::init();
    let state_for_app = state.clone();

    Application::new()
        .with_assets(EmbeddedIcons)
        .run(move |cx: &mut App| {
            let state_for_quit = state_for_app.clone();
            cx.on_app_quit(move |_| {
                state_for_quit.stop_engine();
                async {}
            })
            .detach();

            let bounds = bottom_right_window_bounds(POPOVER_WIDTH, POPOVER_COLLAPSED_HEIGHT);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                titlebar: None,
                focus: true,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_min_size: Some(size(px(POPOVER_WIDTH), px(POPOVER_COLLAPSED_HEIGHT))),
                ..Default::default()
            };

            let (tray_controller, tray_rx) = TrayController::start();
            let state_for_view = state_for_app.clone();

            let _handle = cx
                .open_window(options, move |window, cx| {
                    cx.new(|cx| {
                        let view = PopoverView::new(state_for_view, tray_controller, tray_rx, cx);
                        view.focus_handle.focus(window);
                        view
                    })
                })
                .expect("failed to open Local Model Launcher window");

            cx.foreground_executor()
                .spawn(async move {
                    configure_tray_popup_window(
                        POPOVER_WIDTH as i32,
                        POPOVER_COLLAPSED_HEIGHT as i32,
                        true,
                    );
                })
                .detach();
        });

    state.stop_engine();
}
