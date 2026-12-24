mod backups;
mod device;
mod draft;
mod keys;
mod model;
mod picture;
mod portrait;
mod theme;
mod view;

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use clap::Parser;
use gpui_kit::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use inzone_backup::Store;
use inzone_core::ids::Link;

use crate::device::{DeviceHandle, Source};
use crate::view::SettingsView;

/// Settings window for a Sony INZONE Mouse-A.
///
/// Like the CLI, it only shows the bytes a change would send unless started
/// with --allow-write.
#[derive(Parser)]
#[command(name = "inzone-gui", version)]
struct Args {
    /// Talk to a simulated mouse instead of real hardware.
    #[arg(long, value_name = "LINK")]
    fake: Option<FakeLink>,
    /// HID interface to open when more than one matches (see `inzone list`).
    #[arg(long)]
    path: Option<String>,
    /// Let Apply send set and save commands to the mouse.
    #[arg(long)]
    allow_write: bool,
    /// Folder for backups instead of the usual one, which the window shows
    /// under Backups.
    #[arg(long, value_name = "DIR")]
    backup_dir: Option<PathBuf>,
    /// Colours of the window.
    #[arg(long, value_enum, default_value_t = theme::Choice::System)]
    theme: theme::Choice,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum FakeLink {
    Wired,
    Dongle,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let store = match args.backup_dir {
        Some(dir) => Store::new(dir),
        None => Store::usual(args.fake.is_some())
            .context("no home folder to keep backups in; give one with --backup-dir")?,
    };
    let (source, label) = match args.fake {
        Some(FakeLink::Wired) => (Source::Fake(Link::Wired), "Fake mouse"),
        Some(FakeLink::Dongle) => (Source::Fake(Link::Dongle), "Fake mouse"),
        None => (Source::Hid { path: args.path }, "Mouse"),
    };
    let device = DeviceHandle::spawn(source, args.allow_write);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(1200.), px(820.)), cx);
            let opened = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(720.), px(520.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("INZONE Mouse-A".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    theme::init(args.theme, window, cx);
                    cx.new(|cx| SettingsView::new(device, store, label.into(), window, cx))
                },
            );
            // GPUI only logs a failed window through `log`, which nothing here
            // prints; without this a missing GPU driver looks like a hang.
            cx.spawn(async move |cx| {
                if let Err(err) = opened.await {
                    eprintln!("inzone-gui: cannot open a window: {err:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.activate(true);
        });
    Ok(())
}
