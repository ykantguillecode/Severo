#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod attach;
mod blots;
mod calculators;
mod culture;
mod dashboard;
mod growth;
mod images;
mod inventory;
mod notebook;
mod notify;
mod plates;
mod protocols;
mod salas;
mod session;
mod settings;
mod stocks;
#[cfg(test)]
mod test_window;
mod timers;
mod ui_state;
#[cfg(test)]
mod window_tests;
mod wizard;

use std::path::PathBuf;

use severo_core::{demo, format, lab, storage};
use severo_ui::{chart, motion, snapshot, theme, widgets, window};

use lab::ThemeChoice;

fn main() -> eframe::Result {
    let mut launch = app::Launch::default();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => launch.demo = true,
            "--snapshot" => launch.snapshot = args.next().map(PathBuf::from),
            "--wizard" => launch.wizard = args.next().and_then(|v| v.parse().ok()),
            "--view" => launch.view = args.next(),
            // Internal: what the app leaves behind to ring its timers.
            "--wait-timers" => {
                if let Some(path) = args.next() {
                    notify::wait_timers(&PathBuf::from(path));
                }
                return Ok(());
            }
            "--size" => {
                launch.size = args.next().and_then(|value| {
                    let (w, h) = value.split_once('x')?;
                    Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
                });
            }
            "--theme" => {
                launch.theme = match args.next().as_deref() {
                    Some("dark") => Some(ThemeChoice::Dark),
                    Some("light") => Some(ThemeChoice::Light),
                    _ => Some(ThemeChoice::System),
                }
            }
            "--help" | "-h" => {
                println!(
                    "Severo — local lab notebook and bench tools\n\n\
                     Usage: severo [--demo] [--theme dark|light] [--view NAME]\n\n\
                     Development flags:\n  \
                     --demo              open the example lab without touching your data\n  \
                     --snapshot PATH     render one frame to PATH and exit\n  \
                     --wizard N          show setup assistant step N (1-4); use with --demo\n  \
                     --view NAME         today, notebook, protocols, plates, blots, culture, inventory, stocks, images, growth, timers, calculators, settings\n  \
                     --theme NAME        light, dark or system\n  \
                     --size WxH          window size, e.g. 1000x700\n"
                );
                return Ok(());
            }
            _ => {}
        }
    }

    let snapshot = launch.snapshot.is_some();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Severo")
            // Matches StartupWMClass in packaging/severo.desktop, so the shell
            // groups the window with the launcher.
            .with_app_id("severo")
            .with_decorations(false)
            .with_inner_size(launch.size.unwrap_or(if snapshot {
                [1400.0, 900.0]
            } else {
                [1280.0, 840.0]
            }))
            .with_min_inner_size([window::MIN_WIDTH, window::MIN_HEIGHT]),
        event_loop_builder: x11_for_drops(),
        ..Default::default()
    };

    eframe::run_native(
        "Severo",
        options,
        Box::new(move |cc| Ok(Box::new(app::Severo::new(cc, launch)))),
    )
}

/// winit implements file drops for X11 but not for Wayland, so go through
/// XWayland when both are there. `SEVERO_WAYLAND=1` keeps native Wayland.
/// Remove once eframe uses a winit with Wayland drops.
#[cfg(target_os = "linux")]
fn x11_for_drops() -> Option<eframe::EventLoopBuilderHook> {
    use winit::platform::x11::EventLoopBuilderExtX11;
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    (set("WAYLAND_DISPLAY") && set("DISPLAY") && !set("SEVERO_WAYLAND")).then(|| {
        Box::new(
            |b: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>| {
                b.with_x11();
            },
        ) as eframe::EventLoopBuilderHook
    })
}

#[cfg(not(target_os = "linux"))]
fn x11_for_drops() -> Option<eframe::EventLoopBuilderHook> {
    None
}
