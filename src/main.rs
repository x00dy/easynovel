#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cards;
mod draft;
mod engine;
mod hardware;
mod i18n;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod mlx;
mod models;
#[cfg(all(windows, feature = "portable"))]
mod portable;
mod story;
mod translate;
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

fn existing_data_directory(current: PathBuf, legacy: PathBuf) -> Result<PathBuf> {
    if !current.try_exists()? && legacy.try_exists()? {
        return Ok(legacy);
    }
    Ok(current)
}

fn data_directory() -> Result<PathBuf> {
    #[cfg(all(windows, feature = "portable"))]
    if cfg!(feature = "portable") {
        return portable::data_directory();
    }
    if let Some(path) =
        std::env::var_os("EASYNOVEL_DATA_DIR").or_else(|| std::env::var_os("EASYNOVELL_DATA_DIR"))
    {
        return Ok(PathBuf::from(path));
    }
    let local_data = |name| {
        directories::ProjectDirs::from("", "", name)
            .map(|dirs| dirs.data_local_dir().to_owned())
            .context(Text::from(T::DataFolderMissing))
    };
    existing_data_directory(local_data("EasyNovel")?, local_data("EasyNovell")?)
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
        .with_title("EasyNovel")
        .with_inner_size(LogicalSize::new(1270.0, 820.0))
        .with_min_inner_size(LogicalSize::new(740.0, 580.0));
    #[cfg(windows)]
    let window = {
        use dioxus::desktop::tao::{
            dpi::PhysicalSize,
            platform::windows::{IconExtWindows, WindowBuilderExtWindows},
            window::Icon,
        };
        let icon = |size| {
            Icon::from_resource(1, Some(PhysicalSize::new(size, size)))
                .expect("embedded EasyNovel icon")
        };
        window
            .with_window_icon(Some(icon(32)))
            .with_taskbar_icon(Some(icon(128)))
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_existing_legacy_data_until_the_new_directory_exists() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("EasyNovel");
        let legacy = temp.path().join("EasyNovell");
        let find = || existing_data_directory(current.clone(), legacy.clone()).unwrap();
        assert_eq!(find(), current);
        fs::create_dir(&legacy).unwrap();
        assert_eq!(find(), legacy);
        fs::create_dir(&current).unwrap();
        assert_eq!(find(), current);
    }
}
