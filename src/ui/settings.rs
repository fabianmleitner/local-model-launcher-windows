use crate::core::settings::{GpuOffloadMode, CONTEXT_OPTIONS, DEFAULT_PORT};
use crate::state::SharedAppState;
use crate::ui::icons::ICON_CHEVRONS_UP_DOWN;
use crate::ui::popover::PopoverView;
use crate::ui::{
    bg_panel_card, status_loading, status_running, stroke, surface, surface_hover, text_muted,
    text_primary, text_secondary,
};
use gpui::{div, prelude::*, px, svg, Context, MouseButton};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsDropdown {
    None,
    Context,
    Compute,
    Folders,
}

fn offload_label(mode: GpuOffloadMode) -> &'static str {
    match mode {
        GpuOffloadMode::Auto => "Auto (GPU + RAM)",
        GpuOffloadMode::AllGpu => "Full GPU (VRAM)",
        GpuOffloadMode::CpuOnly => "CPU / RAM Only",
    }
}

/// Compact inline Settings panel that fits inside the exact 160px popover slot
/// using clean dropdown selectors instead of wide button rows.
pub fn render_inline_settings(
    state: &Arc<SharedAppState>,
    open_dropdown: SettingsDropdown,
    cx: &mut Context<PopoverView>,
) -> impl IntoElement {
    let settings = state.settings.lock().unwrap().clone();
    let detected_llama = state.detected_llama_server();
    let port = settings.port;

    let card = div()
        .flex()
        .flex_col()
        .size_full()
        .rounded(px(12.0))
        .bg(bg_panel_card())
        .border_1()
        .border_color(stroke())
        .px(px(12.0))
        .py(px(8.0))
        .overflow_hidden();

    // When a dropdown is expanded, render its crisp option list cleanly inside the card
    match open_dropdown {
        SettingsDropdown::Context => {
            let mut items = div()
                .flex()
                .flex_col()
                .size_full()
                .justify_between()
                .gap(px(2.0));
            for &ctx_val in &CONTEXT_OPTIONS {
                let active = settings.context_size == ctx_val;
                items = items.child(
                    div()
                        .id(("dd-ctx", ctx_val))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .h(px(23.0))
                        .px(px(8.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .bg(if active {
                            surface_hover()
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(surface_hover()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.state.set_context_size(ctx_val);
                                this.settings_dropdown = SettingsDropdown::None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(text_primary())
                                .child(format!("{}K tokens ({ctx_val})", ctx_val / 1024)),
                        )
                        .when(active, |el| {
                            el.child(
                                div()
                                    .w(px(5.0))
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(status_running()),
                            )
                        }),
                );
            }
            return card.child(items);
        }

        SettingsDropdown::Compute => {
            let mut list = div().flex().flex_col().size_full().justify_between();
            let mut items = div().flex().flex_col().gap(px(3.0));
            for (idx, &mode) in GpuOffloadMode::ALL.iter().enumerate() {
                let active = settings.gpu_offload == mode;
                items = items.child(
                    div()
                        .id(("dd-gpu", idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .h(px(26.0))
                        .px(px(8.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .bg(if active {
                            surface_hover()
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(surface_hover()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.state.set_gpu_offload(mode);
                                this.settings_dropdown = SettingsDropdown::None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(text_primary())
                                .child(offload_label(mode)),
                        )
                        .when(active, |el| {
                            el.child(
                                div()
                                    .w(px(5.0))
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(status_running()),
                            )
                        }),
                );
            }
            let footer = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .child(back_row(cx));
            list = list.child(items).child(footer);
            return card.child(list);
        }

        SettingsDropdown::Folders => {
            let mut items = div().flex().flex_col().gap(px(3.0)).flex_1().overflow_hidden();
            if settings.library_folders.is_empty() {
                items = items.child(
                    div()
                        .px(px(6.0))
                        .py(px(6.0))
                        .text_size(px(11.0))
                        .text_color(text_muted())
                        .child("No model folders configured."),
                );
            } else {
                for (idx, folder) in settings.library_folders.iter().take(3).enumerate() {
                    let locked = state.is_folder_locked_by_running_model(folder);
                    let folder_clone = folder.clone();
                    items = items.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .h(px(24.0))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .bg(surface())
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.0))
                                    .text_color(text_primary())
                                    .child(folder.clone()),
                            )
                            .child(
                                div()
                                    .id(("dd-rm-folder", idx))
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(10.0))
                                    .text_color(if locked {
                                        text_muted()
                                    } else {
                                        text_secondary()
                                    })
                                    .hover(|s| if locked { s } else { s.bg(surface_hover()) })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if !locked {
                                                this.state.remove_library_folder(&folder_clone);
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(if locked { "Active" } else { "Remove" }),
                            ),
                    );
                }
            }

            let footer = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .pt(px(4.0))
                .child(
                    div()
                        .id("dd-add-folder")
                        .px(px(9.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(surface_hover())
                        .hover(|s| s.bg(surface()))
                        .cursor_pointer()
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(text_primary())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let state = this.state.clone();
                                std::thread::spawn(move || {
                                    if let Some(folder) = rfd::FileDialog::new()
                                        .set_title("Add Model Folder")
                                        .pick_folder()
                                    {
                                        state.add_library_folder(folder);
                                    }
                                });
                                cx.notify();
                            }),
                        )
                        .child("+ Add Folder…"),
                )
                .child(back_row(cx));

            return card.justify_between().child(items).child(footer);
        }

        SettingsDropdown::None => {}
    }

    // Default compact 4-row Settings view (fits 160px with clean breathing room)
    let folders_summary = match settings.library_folders.len() {
        0 => "Add Folder…".to_string(),
        1 => settings.library_folders[0].clone(),
        n => format!("{} (+{})", settings.library_folders[0], n - 1),
    };

    card.justify_between()
        // Row 1: Port & Context side-by-side? Even cleaner: 4 crisp full-width rows!
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(26.0))
                .child(row_label("Port"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .when(port != DEFAULT_PORT, |el| {
                            el.child(
                                div()
                                    .id("s-port-reset")
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .hover(|s| s.bg(surface_hover()))
                                    .cursor_pointer()
                                    .text_size(px(10.0))
                                    .text_color(text_muted())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.set_port(DEFAULT_PORT);
                                            cx.notify();
                                        }),
                                    )
                                    .child("Reset"),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .rounded(px(6.0))
                                .bg(surface())
                                .border_1()
                                .border_color(stroke())
                                .child(
                                    div()
                                        .id("s-port-dec")
                                        .px(px(8.0))
                                        .py(px(2.5))
                                        .hover(|s| s.bg(surface_hover()))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(text_secondary())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if port > 1024 {
                                                    this.state.set_port(port - 1);
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                        .child("−"),
                                )
                                .child(
                                    div()
                                        .px(px(8.0))
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(text_primary())
                                        .child(port.to_string()),
                                )
                                .child(
                                    div()
                                        .id("s-port-inc")
                                        .px(px(8.0))
                                        .py(px(2.5))
                                        .hover(|s| s.bg(surface_hover()))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(text_secondary())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if port < 65535 {
                                                    this.state.set_port(port + 1);
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                        .child("+"),
                                ),
                        ),
                ),
        )
        // Row 2: Context dropdown
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(26.0))
                .child(row_label("Context"))
                .child(dropdown_trigger(
                    "s-dd-ctx",
                    format!("{}K tokens", settings.context_size / 1024),
                    170.0,
                    cx.listener(|this, _, _, cx| {
                        this.settings_dropdown = SettingsDropdown::Context;
                        cx.notify();
                    }),
                )),
        )
        // Row 3: Compute dropdown
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(26.0))
                .child(row_label("Compute"))
                .child(dropdown_trigger(
                    "s-dd-gpu",
                    offload_label(settings.gpu_offload).to_string(),
                    170.0,
                    cx.listener(|this, _, _, cx| {
                        this.settings_dropdown = SettingsDropdown::Compute;
                        cx.notify();
                    }),
                )),
        )
        // Row 4: Folders dropdown + Engine status pill
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(26.0))
                .gap(px(8.0))
                .child(row_label("Folders"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(dropdown_trigger(
                            "s-dd-folders",
                            folders_summary,
                            170.0,
                            cx.listener(|this, _, _, cx| {
                                this.settings_dropdown = SettingsDropdown::Folders;
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .id("s-browse-llama")
                                .flex_shrink_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .px(px(7.0))
                                .h(px(24.0))
                                .rounded(px(6.0))
                                .bg(surface())
                                .hover(|s| s.bg(surface_hover()))
                                .border_1()
                                .border_color(stroke())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        let state = this.state.clone();
                                        std::thread::spawn(move || {
                                            if let Some(exe) = rfd::FileDialog::new()
                                                .set_title("Select llama-server.exe")
                                                .add_filter("Executable", &["exe"])
                                                .pick_file()
                                            {
                                                state.set_custom_llama_path(Some(
                                                    exe.to_string_lossy().into_owned(),
                                                ));
                                            }
                                        });
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .rounded_full()
                                        .bg(if detected_llama.is_some() {
                                            status_running()
                                        } else {
                                            status_loading()
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(text_secondary())
                                        .child("Engine"),
                                ),
                        ),
                ),
        )
}

fn row_label(text: &'static str) -> impl IntoElement {
    div()
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text_secondary())
        .child(text)
}

fn dropdown_trigger(
    id: &'static str,
    value: String,
    width: f32,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(width))
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .bg(surface())
        .hover(|s| s.bg(surface_hover()))
        .border_1()
        .border_color(stroke())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .overflow_hidden()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_click)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(11.0))
                .text_color(text_primary())
                .child(value),
        )
        .child(
            svg()
                .path(ICON_CHEVRONS_UP_DOWN)
                .size(px(10.5))
                .text_color(text_secondary())
                .flex_shrink_0(),
        )
}

fn back_row(cx: &mut Context<PopoverView>) -> impl IntoElement {
    div()
        .id("dd-back")
        .flex()
        .items_center()
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(5.0))
        .hover(|s| s.bg(surface_hover()))
        .cursor_pointer()
        .text_size(px(10.5))
        .text_color(text_secondary())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.settings_dropdown = SettingsDropdown::None;
                cx.notify();
            }),
        )
        .child("Done")
}
