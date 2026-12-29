#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod console;
mod form;
#[cfg(test)]
mod tests;
mod tray;
mod updates;
mod views;

use app::Workspace;
use gpui_kit::{
    component::{Theme, ThemeMode},
    *,
};
use orchestrator_app::Client;

fn main() {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            show: false,
            titlebar: Some(TitlebarOptions {
                title: Some("Dev Orchestrator".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Maximized(Bounds::centered(
                None,
                size(px(1260.), px(820.)),
                cx,
            ))),
            window_min_size: Some(size(px(1020.), px(680.))),
            ..Default::default()
        };
        open_window(options, cx, |window, cx| {
            let directory = std::path::PathBuf::from(
                std::env::var_os("LOCALAPPDATA").expect("Windows local profile required"),
            )
            .join("DevOrchestrator");
            let client = Client::connect(directory);
            window.activate_window();
            cx.new(|cx| Workspace::new(client, window, cx))
        })
        .detach_and_log_err(cx);
    });
}
