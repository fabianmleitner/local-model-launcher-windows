use crate::core::engine::EngineStatus;
use crate::core::model::format_bytes;
use crate::core::opencode::MODEL_REFERENCE;
use crate::state::SharedAppState;
use crate::tray::{
    hide_tray_popup_window, resize_and_anchor_popup, show_tray_popup_window,
    toggle_tray_popup_window, TrayCommand, TrayController,
};
use crate::ui::settings::{render_inline_settings, SettingsDropdown};
use crate::ui::icons::{
    ICON_CHECK, ICON_CHEVRONS_UP_DOWN, ICON_CHEVRON_DOWN, ICON_CHEVRON_UP, ICON_CODE, ICON_COPY,
    ICON_GEAR, ICON_PLAY, ICON_POWER, ICON_STOP, ICON_X,
};
use crate::ui::{
    accent_blue, accent_blue_hover, bg_panel_card, bg_root, separator, status_error,
    status_loading, status_running, status_stopped, stroke, surface, surface_button,
    surface_button_hover, surface_hover, text_muted, text_primary, text_secondary, HEADER_HEIGHT,
    PANEL_HEIGHT, POPOVER_COLLAPSED_HEIGHT, POPOVER_EXPANDED_HEIGHT, POPOVER_WIDTH, STATUS_HEIGHT,
};
use gpui::{
    div, prelude::*, px, rgb, svg, App, ClipboardItem, Context, FocusHandle, Hsla, KeyDownEvent,
    MouseButton, Window,
};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomPanel {
    None,
    OpenCode,
    Log,
    Models,
    Settings,
}

pub struct PopoverView {
    pub state: Arc<SharedAppState>,
    pub focus_handle: FocusHandle,
    pub settings_dropdown: SettingsDropdown,
    _tray: Arc<TrayController>,
    bottom_panel: BottomPanel,
    copied_key: Option<String>,
    toast_seq: u64,
}

#[derive(Clone, Copy)]
enum PendingWindowOp {
    Toggle(i32),
    Show(i32),
}

impl PopoverView {
    pub fn new(
        state: Arc<SharedAppState>,
        tray: TrayController,
        tray_rx: mpsc::Receiver<TrayCommand>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tray = Arc::new(tray);
        let focus_handle = cx.focus_handle();

        let tray_for_loop = tray.clone();
        cx.spawn(async move |this, cx| {
            let mut last_status: Option<EngineStatus> = None;
            let mut last_log_len: usize = 0;
            let mut last_rev: u64 = 0;

            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;

                let mut cmds = Vec::new();
                while let Ok(cmd) = tray_rx.try_recv() {
                    cmds.push(cmd);
                }

                let mut pending_op: Option<PendingWindowOp> = None;
                let keep_going = this.update(cx, |view, cx| {
                    view.state.reconcile_opencode_with_engine();
                    let status = view.state.engine.status();
                    let log_len = view.state.engine.log_len();
                    let rev = view.state.revision();

                    let running = matches!(
                        status,
                        EngineStatus::Running { .. } | EngineStatus::Loading { .. }
                    );
                    tray_for_loop.set_model_running(running);

                    let had_cmds = !cmds.is_empty();
                    for cmd in cmds.drain(..) {
                        match cmd {
                            TrayCommand::Toggle => {
                                pending_op =
                                    Some(PendingWindowOp::Toggle(view.desired_height() as i32));
                            }
                            TrayCommand::ToggleModel => {
                                view.state.toggle_engine();
                            }
                            TrayCommand::OpenSettings => {
                                view.bottom_panel = BottomPanel::Settings;
                                view.settings_dropdown = SettingsDropdown::None;
                                pending_op =
                                    Some(PendingWindowOp::Show(view.desired_height() as i32));
                            }
                            TrayCommand::Quit => {
                                view.state.stop_engine();
                                cx.quit();
                                return;
                            }
                        }
                    }

                    let changed = last_status.as_ref() != Some(&status)
                        || last_log_len != log_len
                        || last_rev != rev
                        || had_cmds;
                    if changed {
                        last_status = Some(status);
                        last_log_len = log_len;
                        last_rev = rev;
                        cx.notify();
                    }
                });

                if keep_going.is_err() {
                    break;
                }

                if let Some(op) = pending_op {
                    match op {
                        PendingWindowOp::Toggle(h) => {
                            toggle_tray_popup_window(POPOVER_WIDTH as i32, h);
                        }
                        PendingWindowOp::Show(h) => {
                            show_tray_popup_window(POPOVER_WIDTH as i32, h);
                        }
                    }
                }
            }
        })
        .detach();

        Self {
            state,
            focus_handle,
            settings_dropdown: SettingsDropdown::None,
            _tray: tray,
            bottom_panel: BottomPanel::None,
            copied_key: None,
            toast_seq: 0,
        }
    }

    fn desired_height(&self) -> f32 {
        if self.bottom_panel == BottomPanel::None {
            POPOVER_COLLAPSED_HEIGHT
        } else {
            POPOVER_EXPANDED_HEIGHT
        }
    }

    fn sync_window_size(&self, cx: &mut Context<Self>) {
        let h = self.desired_height() as i32;
        cx.foreground_executor()
            .spawn(async move {
                resize_and_anchor_popup(POPOVER_WIDTH as i32, h);
            })
            .detach();
    }

    fn toggle_panel(&mut self, panel: BottomPanel, cx: &mut Context<Self>) {
        self.settings_dropdown = SettingsDropdown::None;
        self.bottom_panel = if self.bottom_panel == panel {
            BottomPanel::None
        } else {
            panel
        };
        self.sync_window_size(cx);
        cx.notify();
    }

    fn copy_text(&mut self, text: String, key: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.copied_key = Some(key.to_string());
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.copied_key = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn pick_model_folder(&mut self, cx: &mut Context<Self>) {
        let state = self.state.clone();
        self.bottom_panel = BottomPanel::None;
        self.sync_window_size(cx);
        cx.notify();

        std::thread::spawn(move || {
            if let Some(folder) = rfd::FileDialog::new()
                .set_title("Add Model Folder")
                .pick_folder()
            {
                state.add_library_folder(folder);
            }
        });
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            hide_tray_popup_window();
        }
    }
}

fn icon(path: &'static str, size_px: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size_px))
        .text_color(color)
        .flex_shrink_0()
}

impl Render for PopoverView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.state.engine.status();
        let selected_model = self.state.selected_model();
        let models = self.state.models.lock().unwrap().clone();
        let base_url = self.state.active_base_url();
        let is_running = matches!(status, EngineStatus::Running { .. });
        let is_loading = matches!(status, EngineStatus::Loading { .. });
        let has_model = selected_model.is_some();

        let (dot_color, status_text, status_color) = match &status {
            EngineStatus::Running { .. } => {
                (status_running(), format!("Running · {base_url}"), text_primary())
            }
            EngineStatus::Loading { .. } => {
                (status_loading(), "Loading model…".to_string(), text_primary())
            }
            EngineStatus::Error(msg) => (status_error(), msg.clone(), status_error()),
            EngineStatus::Stopped => (
                status_stopped(),
                if has_model {
                    "Stopped".to_string()
                } else {
                    "Add a model folder to start".to_string()
                },
                text_secondary(),
            ),
        };

        let model_label = selected_model
            .as_ref()
            .map(|m| m.display_name())
            .unwrap_or_else(|| "Add Model Folder…".to_string());

        let mut root = div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(bg_root())
            .text_color(text_primary())
            .rounded(px(12.0))
            .border_1()
            .border_color(stroke())
            .overflow_hidden();

        // 1. Header Row (62px, 0.8x macOS docs/screenshot.png proportions)
        let header = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .h(px(HEADER_HEIGHT))
            .px(px(14.0))
            .gap(px(10.0))
            .child(
                // Model Selector Pill (38px tall, rounded_full)
                div()
                    .id("model-selector")
                    .flex_1()
                    .min_w_0()
                    .h(px(38.0))
                    .px(px(11.0))
                    .rounded_full()
                    .bg(surface())
                    .hover(|s| s.bg(surface_hover()))
                    .border_1()
                    .border_color(stroke())
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_panel(BottomPanel::Models, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(8.0))
                            .overflow_hidden()
                            .when(has_model, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(7.0))
                                        .py(px(1.5))
                                        .rounded_full()
                                        .bg(surface_hover())
                                        .text_size(px(9.5))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(text_secondary())
                                        .child("GGUF"),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .pr(px(6.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if has_model {
                                        text_primary()
                                    } else {
                                        text_secondary()
                                    })
                                    .child(model_label.clone()),
                            ),
                    )
                    .child(icon(ICON_CHEVRONS_UP_DOWN, 12.0, text_secondary())),
            )
            .child(
                // Round Play / Cancel / Stop Button (38x38)
                div()
                    .id("play-stop-btn")
                    .flex_shrink_0()
                    .w(px(38.0))
                    .h(px(38.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if is_loading {
                        status_loading()
                    } else if is_running || has_model {
                        rgb(0xffffff).into()
                    } else {
                        surface()
                    })
                    .hover(|s| {
                        if is_loading {
                            s.bg(status_loading())
                        } else if is_running || has_model {
                            s.bg(rgb(0xe8e8ed))
                        } else {
                            s.bg(surface_hover())
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.state.selected_model().is_none() {
                                this.pick_model_folder(cx);
                            } else {
                                this.state.toggle_engine();
                                cx.notify();
                            }
                        }),
                    )
                    .child(if is_running {
                        icon(ICON_STOP, 14.5, rgb(0x000000).into())
                    } else if is_loading {
                        icon(ICON_X, 14.5, rgb(0x000000).into())
                    } else {
                        icon(
                            ICON_PLAY,
                            14.5,
                            if has_model {
                                rgb(0x000000).into()
                            } else {
                                text_muted()
                            },
                        )
                    }),
            );

        root = root.child(header);
        root = root.child(div().flex_shrink_0().h(px(1.0)).w_full().bg(separator()));

        // 2. Status Row (40px, exact match to docs/screenshot.png)
        let status_copied = self.copied_key.as_deref() == Some("status_url");
        let base_url_status = base_url.clone();
        let oc_open = self.bottom_panel == BottomPanel::OpenCode;
        let log_open = self.bottom_panel == BottomPanel::Log;

        let status_row = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .h(px(STATUS_HEIGHT))
            .px(px(14.0))
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(dot_color),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(11.0))
                            .text_color(status_color)
                            .child(status_text),
                    )
                    .when(is_running, |el| {
                        el.child(
                            div()
                                .id("copy-status-url")
                                .flex_shrink_0()
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(surface_hover()))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.copy_text(base_url_status.clone(), "status_url", cx);
                                    }),
                                )
                                .child(if status_copied {
                                    icon(ICON_CHECK, 11.0, status_running())
                                } else {
                                    icon(ICON_COPY, 11.0, text_secondary())
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.0))
                    // </> OpenCode
                    .child(
                        div()
                            .id("btn-opencode")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(surface()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(BottomPanel::OpenCode, cx);
                                }),
                            )
                            .child(icon(
                                ICON_CODE,
                                11.5,
                                if oc_open {
                                    text_primary()
                                } else {
                                    text_secondary()
                                },
                            ))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(if oc_open {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if oc_open {
                                        text_primary()
                                    } else {
                                        text_secondary()
                                    })
                                    .child("OpenCode"),
                            ),
                    )
                    // Log ⌄
                    .child(
                        div()
                            .id("btn-log")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.5))
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(surface()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(BottomPanel::Log, cx);
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(if log_open {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if log_open {
                                        text_primary()
                                    } else {
                                        text_secondary()
                                    })
                                    .child("Log"),
                            )
                            .child(icon(
                                if log_open {
                                    ICON_CHEVRON_UP
                                } else {
                                    ICON_CHEVRON_DOWN
                                },
                                10.5,
                                if log_open {
                                    text_primary()
                                } else {
                                    text_secondary()
                                },
                            )),
                    )
                    // Settings Gear (inline compact dropdown Settings panel)
                    .child(
                        div()
                            .id("btn-settings")
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if self.bottom_panel == BottomPanel::Settings {
                                surface_hover()
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(surface()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_panel(BottomPanel::Settings, cx);
                                }),
                            )
                            .child(icon(
                                ICON_GEAR,
                                12.0,
                                if self.bottom_panel == BottomPanel::Settings {
                                    text_primary()
                                } else {
                                    text_secondary()
                                },
                            )),
                    )
                    // Power / Quit
                    .child(
                        div()
                            .id("btn-quit")
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(surface()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.state.stop_engine();
                                    cx.quit();
                                }),
                            )
                            .child(icon(ICON_POWER, 12.0, text_secondary())),
                    ),
            );

        root = root.child(status_row);

        // 3. Bottom Panel (188px, exact match to macOS docs/screenshot.png)
        if self.bottom_panel != BottomPanel::None {
            root = root.child(div().flex_shrink_0().h(px(1.0)).w_full().bg(separator()));

            let panel_container = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .h(px(PANEL_HEIGHT))
                .px(px(14.0))
                .pt(px(10.0))
                .pb(px(14.0));

            let card = div()
                .flex()
                .flex_col()
                .size_full()
                .rounded(px(12.0))
                .bg(bg_panel_card())
                .border_1()
                .border_color(stroke())
                .overflow_hidden();

            match self.bottom_panel {
                BottomPanel::OpenCode => {
                    let base_url_copy = base_url.clone();
                    let feedback = self.state.opencode_feedback.lock().unwrap().clone();
                    let ep_copied = self.copied_key.as_deref() == Some("oc_url");
                    let id_copied = self.copied_key.as_deref() == Some("oc_id");
                    let cfg_copied = self.copied_key.as_deref() == Some("oc_json");

                    let (hint_color, hint_text) = match feedback {
                        Some((true, msg)) => (status_running(), msg),
                        Some((false, msg)) => (status_error(), msg),
                        None => (
                            text_secondary(),
                            "“Write” adds this model while it runs; stopping it removes the entry again."
                                .to_string(),
                        ),
                    };

                    let content = card
                        .px(px(12.0))
                        .py(px(9.0))
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                // Base URL
                                .child(opencode_row(
                                    "Base URL",
                                    base_url.clone(),
                                    false,
                                    Some(("oc-copy-url", ep_copied)),
                                    Some(cx.listener(move |this, _, _, cx| {
                                        this.copy_text(base_url_copy.clone(), "oc_url", cx);
                                    })),
                                ))
                                // Model ID
                                .child(opencode_row(
                                    "Model ID",
                                    MODEL_REFERENCE.to_string(),
                                    true,
                                    Some(("oc-copy-id", id_copied)),
                                    Some(cx.listener(|this, _, _, cx| {
                                        this.copy_text(MODEL_REFERENCE.to_string(), "oc_id", cx);
                                    })),
                                ))
                                // Model Name
                                .child(opencode_row(
                                    "Model Name",
                                    model_label,
                                    true,
                                    None,
                                    None::<Box<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut App)>>,
                                )),
                        )
                        // Buttons Row
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("oc-copy-json")
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(surface_button())
                                        .hover(|s| s.bg(surface_button_hover()))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(text_primary())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                let snippet = this.state.opencode_json_snippet();
                                                this.copy_text(snippet, "oc_json", cx);
                                            }),
                                        )
                                        .child(if cfg_copied {
                                            "Copied OpenCode Configuration"
                                        } else {
                                            "Copy OpenCode Configuration"
                                        }),
                                )
                                .child(
                                    div()
                                        .id("oc-write-cfg")
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(if is_running {
                                            accent_blue()
                                        } else {
                                            surface()
                                        })
                                        .hover(|s| {
                                            if is_running {
                                                s.bg(accent_blue_hover())
                                            } else {
                                                s.bg(surface())
                                            }
                                        })
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if is_running {
                                            rgb(0xffffff).into()
                                        } else {
                                            text_muted()
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.state.write_to_opencode_config();
                                                cx.notify();
                                            }),
                                        )
                                        .child("Write to OpenCode Config"),
                                ),
                        )
                        // Hint
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(hint_color)
                                .child(hint_text),
                        );

                    root = root.child(panel_container.child(content));
                }

                BottomPanel::Log => {
                    let log_text = self.state.engine.log_text();
                    let display_log = if log_text.is_empty() {
                        "No engine output yet.".to_string()
                    } else {
                        let lines: Vec<&str> = log_text.lines().collect();
                        let start = lines.len().saturating_sub(8);
                        lines[start..].join("\n")
                    };
                    let log_copied = self.copied_key.as_deref() == Some("log");

                    let content = card
                        .p(px(12.0))
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_size(px(11.0))
                                .text_color(text_secondary())
                                .child(display_log),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .child(
                                    div()
                                        .id("log-copy")
                                        .px(px(10.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(surface())
                                        .hover(|s| s.bg(surface_hover()))
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(text_secondary())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                let full = this.state.engine.log_text();
                                                this.copy_text(full, "log", cx);
                                            }),
                                        )
                                        .child(if log_copied { "Copied" } else { "Copy Log" }),
                                ),
                        );

                    root = root.child(panel_container.child(content));
                }

                BottomPanel::Models => {
                    let selected_id = selected_model.as_ref().map(|m| m.id.clone());
                    let mut items = div().flex().flex_col().gap(px(2.0)).flex_1().overflow_hidden();

                    if models.is_empty() {
                        items = items.child(
                            div()
                                .px(px(10.0))
                                .py(px(12.0))
                                .text_size(px(12.0))
                                .text_color(text_secondary())
                                .child("No GGUF models found. Choose “Add Model Folder…” below."),
                        );
                    } else {
                        for (idx, model) in models.iter().take(4).enumerate() {
                            let is_sel = selected_id.as_deref() == Some(model.id.as_str());
                            let model_id = model.id.clone();
                            items = items.child(
                                div()
                                    .id(("m-item", idx))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .cursor_pointer()
                                    .bg(if is_sel {
                                        surface_hover()
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(surface_hover()))
                                    .gap(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.state.select_model(model_id.clone());
                                            this.bottom_panel = BottomPanel::None;
                                            this.sync_window_size(cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(12.5))
                                            .font_weight(if is_sel {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .text_color(text_primary())
                                            .child(model.display_name()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.0))
                                            .text_color(text_muted())
                                            .child(format_bytes(model.size_bytes)),
                                    ),
                            );
                        }
                    }

                    let footer = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .pt(px(6.0))
                        .child(
                            div()
                                .id("m-add-folder")
                                .px(px(12.0))
                                .py(px(4.5))
                                .rounded(px(6.0))
                                .bg(surface_button())
                                .hover(|s| s.bg(surface_button_hover()))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(text_primary())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.pick_model_folder(cx);
                                    }),
                                )
                                .child("Add Model Folder…"),
                        )
                        .child(
                            div()
                                .id("m-rescan")
                                .px(px(12.0))
                                .py(px(4.5))
                                .rounded(px(6.0))
                                .bg(surface())
                                .hover(|s| s.bg(surface_hover()))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(text_secondary())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.state.rescan_models();
                                        cx.notify();
                                    }),
                                )
                                .child("Rescan"),
                        );

                    let content = card.p(px(10.0)).justify_between().child(items).child(footer);
                    root = root.child(panel_container.child(content));
                }

                BottomPanel::Settings => {
                    let content = render_inline_settings(&self.state, self.settings_dropdown, cx);
                    root = root.child(panel_container.child(content));
                }

                BottomPanel::None => {}
            }
        }

        root
    }
}

fn opencode_row(
    label: &'static str,
    value: String,
    bold: bool,
    copy: Option<(&'static str, bool)>,
    on_copy: Option<impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static>,
) -> impl IntoElement {
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(19.0))
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(74.0))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(text_secondary())
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(11.5))
                        .font_weight(if bold {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(text_primary())
                        .child(value),
                ),
        );

    if let (Some((id, copied)), Some(handler)) = (copy, on_copy) {
        row = row.child(
            div()
                .id(id)
                .flex_shrink_0()
                .w(px(22.0))
                .h(px(22.0))
                .rounded(px(5.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(surface_hover()))
                .on_mouse_down(MouseButton::Left, handler)
                .child(if copied {
                    icon(ICON_CHECK, 12.0, status_running())
                } else {
                    icon(ICON_COPY, 12.0, text_secondary())
                }),
        );
    }

    row
}
