//! Free-LLM native desktop application entry point.
//!
//! Boots a GPUI window hosting the [`app::App`] root view. Text-input actions
//! are bound to keys here so the reusable [`text_input::TextInput`] component
//! works without each instance re-registering bindings.

mod app;
mod render;
mod theme;
mod text_input;

use gpui::{AppContext, Bounds, KeyBinding, Size, WindowBounds, WindowOptions, px};
use gpui_platform::application;

use app::{App, NewChat, Submit};
use text_input::{Backspace, Copy, Cut, Delete, End, Home, Left, Paste, Right, SelectAll, SelectLeft, SelectRight};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,free_llm=info")).init();

    spawn_ipc_server();

    application().run(|cx: &mut gpui::App| {
        // Global keybindings for the text-input component and app actions.
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, None),
            KeyBinding::new("delete", Delete, None),
            KeyBinding::new("left", Left, None),
            KeyBinding::new("right", Right, None),
            KeyBinding::new("shift-left", SelectLeft, None),
            KeyBinding::new("shift-right", SelectRight, None),
            KeyBinding::new("home", Home, None),
            KeyBinding::new("end", End, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("cmd-a", SelectAll, None),
            KeyBinding::new("ctrl-v", Paste, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("ctrl-x", Cut, None),
            KeyBinding::new("cmd-x", Cut, None),
            KeyBinding::new("enter", Submit, None),
            KeyBinding::new("ctrl-n", NewChat, None),
            KeyBinding::new("cmd-n", NewChat, None),
        ]);

        let bounds = Bounds::centered(None, Size::new(px(1120.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("free-llm".to_string()),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Free-LLM");
                cx.new(|cx| App::new(cx))
            },
        )
        .detach();

        cx.activate(true);
    });
}

/// Run the local IPC server on a background thread so the CLI (and other
/// integrations) can reach a running instance. Business logic lives in
/// `free_llm_core::Core`; settings and keys are shared through disk and the
/// OS credential store. Failure here is non-fatal: the GUI keeps working.
fn spawn_ipc_server() {
    std::thread::spawn(|| {
        let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                log::warn!("IPC server disabled (no runtime): {e}");
                return;
            }
        };
        let core = match free_llm_core::Core::new() {
            Ok(core) => std::sync::Arc::new(core),
            Err(e) => {
                log::warn!("IPC server disabled (core init failed): {e:#}");
                return;
            }
        };
        rt.block_on(async {
            if let Err(e) = free_llm_ipc::server::serve(core).await {
                log::warn!("IPC server stopped: {e:#}");
            }
        });
    });
}
