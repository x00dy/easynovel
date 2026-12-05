#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cards;
mod engine;
mod hardware;
mod i18n;
mod models;
#[cfg(all(windows, feature = "portable"))]
mod portable;
mod story;
mod ui;

use std::{fs, path::PathBuf, sync::OnceLock};

use anyhow::{Context, Result};
use dioxus::{
    desktop::{Config, LogicalSize, WindowBuilder},
    prelude::*,
};
use i18n::{Key as T, Text};

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static STARTUP_ERROR: OnceLock<String> = OnceLock::new();

fn data_directory() -> Result<PathBuf> {
    #[cfg(all(windows, feature = "portable"))]
    if cfg!(feature = "portable") {
        return portable::data_directory();
    }
    let root = match std::env::var_os("EASYNOVELL_DATA_DIR") {
        Some(path) => PathBuf::from(path),
        None => directories::ProjectDirs::from("", "", "EasyNovell")
            .context(Text::from(T::DataFolderMissing))?
            .data_local_dir()
            .to_owned(),
    };
    Ok(root)
}

fn prepare() -> Result<fs::File> {
    let root = data_directory()?;
    fs::create_dir_all(&root).with_context(|| T::DataFolderCreate.with([root.display()]))?;
    let root = std::path::absolute(root)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("app.lock"))?;
    lock.try_lock().context(Text::from(T::DataLocked))?;
    ROOT.set(root).expect("single initialization");
    Ok(lock)
}

fn main() {
    let _lock = prepare()
        .map_err(|error| {
            let _ = STARTUP_ERROR.set(format!("{error:#}"));
        })
        .ok();
    #[cfg(all(windows, feature = "portable"))]
    {
        let Some(root) = ROOT.get() else {
            portable::show_startup_error(
                STARTUP_ERROR.get().map(String::as_str).unwrap_or_default(),
            );
            return;
        };
        if !portable::prepare_webview(root) {
            return;
        }
    }
    let head = format!(
        "<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><script>document.documentElement.lang = 'en';</script><style>{}</style>",
        include_str!("../static/app.css")
    );
    let window = WindowBuilder::new()
        .with_title("EasyNovell")
        .with_inner_size(LogicalSize::new(1270.0, 820.0))
        .with_min_inner_size(LogicalSize::new(740.0, 580.0));
    let config = Config::new()
        .with_window(window)
        .with_menu(None)
        .with_background_color((17, 24, 21, 255))
        .with_custom_head(head);
    let config = if let Some(root) = ROOT.get() {
        config.with_data_directory(root.join("webview"))
    } else {
        config
    };
    LaunchBuilder::desktop().with_cfg(config).launch(ui::App);
}
