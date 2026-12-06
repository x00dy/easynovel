use std::{
    ffi::{OsStr, OsString},
    fs,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use tokio::{process::Command, sync::oneshot};
use windows_sys::Win32::{
    Foundation::HWND,
    System::SystemInformation::GetSystemDirectoryW,
    UI::WindowsAndMessaging::{
        CW_USEDEFAULT, CreateWindowExW, DestroyWindow, DispatchMessageW, IsWindow, MB_ICONERROR,
        MB_OK, MSG, MessageBoxW, PM_REMOVE, PeekMessageW, SetWindowTextW, TranslateMessage,
        WS_CAPTION, WS_CHILD, WS_SYSMENU, WS_VISIBLE,
    },
};
use windows_sys::w;

use crate::{
    i18n::{Key as T, Language, Text},
    models,
    story::Library,
};

const DATA_FOLDER: &str = "EasyNovel-data";
const LEGACY_DATA_FOLDER: &str = "EasyNovell-data";
const WEBVIEW_FOLDER: &str = "WebView2-158.0.4370.61-x64";
// Official Microsoft Fixed Version x64 cabinet. The digest identifies this exact release.
const WEBVIEW_URL: &str = "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/fb04cb1e-4719-4b6d-adbd-c0733f160944/Microsoft.WebView2.FixedVersionRuntime.158.0.4370.61.x64.cab";
const WEBVIEW_SHA256: &str = "46f5d06fa2d0709513f0e92df5ece1d95acd22b2748bb17385bd35e8b0514567";
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn data_directory() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let directory = executable
        .parent()
        .context("Executable has no parent folder")?;
    let directory = models::dunce_path(directory.canonicalize()?);
    crate::existing_data_directory(
        directory.join(DATA_FOLDER),
        directory.join(LEGACY_DATA_FOLDER),
    )
}

pub fn asset_base(root: &Path) -> &Path {
    if matches!(
        root.file_name().and_then(OsStr::to_str),
        Some(DATA_FOLDER | LEGACY_DATA_FOLDER)
    ) {
        root.parent().unwrap_or(root)
    } else {
        root
    }
}

pub fn show_startup_error(message: &str) {
    message_box(Language::English.text(T::StartupFailed), message);
}

pub fn prepare_webview(root: &Path) -> bool {
    let force_local = std::env::args_os().any(|arg| arg == "--local-webview");
    if !force_local && dioxus::desktop::wry::webview_version().is_ok() {
        return true;
    }
    let language = Library::load(root)
        .map(|library| library.language)
        .unwrap_or_default();
    let runtime = root.join("runtime").join(WEBVIEW_FOLDER);
    let result = run_with_window(root, language, is_extracted(&runtime));
    match result {
        Ok(Some(runtime)) => {
            // Bootstrap has joined its worker and Dioxus has not started any threads yet.
            // WebView2 reads this process-only override during environment creation.
            unsafe { std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", runtime) };
            true
        }
        Ok(None) => false,
        Err(error) => {
            let error = Text::from_error(&error).render(language);
            let message = T::PortableSetupError.with([error]).render(language);
            message_box(language.text(T::StartupFailed), &message);
            false
        }
    }
}

enum Status {
    Download { complete: u64, total: u64 },
    Extracting,
    Finished(Result<Option<PathBuf>>),
}

fn run_with_window(root: &Path, language: Language, existing: bool) -> Result<Option<PathBuf>> {
    let window = SetupWindow::new(language, existing)?;
    let root = root.to_owned();
    let (events, statuses) = mpsc::channel();
    let (cancel, cancelled) = oneshot::channel();
    let worker = thread::Builder::new()
        .name("webview setup".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|runtime| {
                    runtime.block_on(async {
                        tokio::select! {
                            _ = cancelled => Ok(None),
                            result = install_webview(&root, &events) => result.map(Some),
                        }
                    })
                });
            let _ = events.send(Status::Finished(result));
        })?;
    let result = show_progress(&window, statuses, language);
    let _ = cancel.send(());
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("WebView2 setup worker stopped unexpectedly"))?;
    result
}

fn show_progress(
    window: &SetupWindow,
    statuses: Receiver<Status>,
    language: Language,
) -> Result<Option<PathBuf>> {
    while window.is_open() {
        window.pump_messages();
        if !window.is_open() {
            return Ok(None);
        }
        loop {
            match statuses.try_recv() {
                Ok(Status::Download { complete, total }) => {
                    let message =
                        if let Some(percent) = complete.saturating_mul(100).checked_div(total) {
                            T::PortableDownloadPercent
                                .with([percent.min(100)])
                                .render(language)
                        } else {
                            language.text(T::PortableDownloading).to_owned()
                        };
                    window.set_status(&message);
                }
                Ok(Status::Extracting) => window.set_status(language.text(T::PortableExtracting)),
                Ok(Status::Finished(result)) => return result,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => bail!("WebView2 setup stopped unexpectedly"),
            }
        }
        thread::sleep(Duration::from_millis(60));
    }
    Ok(None)
}

async fn install_webview(root: &Path, events: &Sender<Status>) -> Result<PathBuf> {
    ensure!(
        cfg!(target_arch = "x86_64"),
        "The portable Windows build requires x64."
    );
    let folder = root.join("runtime");
    let installed = folder.join(WEBVIEW_FOLDER);
    let system = system_directory()?;
    if is_extracted(&installed) {
        // A folder copied to another volume may have inherited new permissions.
        grant_runtime_access(&system, &installed).await?;
        return Ok(installed);
    }
    let archive = folder.join(format!("{WEBVIEW_FOLDER}.cab"));
    let client = models::web_client()?;
    let url = Url::parse(WEBVIEW_URL)?;
    models::download(
        &client,
        url,
        &archive,
        0,
        Some(WEBVIEW_SHA256),
        |complete, total| {
            let _ = events.send(Status::Download { complete, total });
        },
    )
    .await?;

    let _ = events.send(Status::Extracting);
    let stage = tempfile::Builder::new()
        .prefix(".webview-stage-")
        .tempdir_in(&folder)?;
    run_system_tool(
        Command::new(system.join("expand.exe"))
            .arg(&archive)
            .arg("-F:*")
            .arg(stage.path()),
        "Could not expand the WebView2 cabinet",
    )
    .await?;
    let extracted = expanded_runtime(stage.path())?;
    grant_runtime_access(&system, &extracted).await?;
    if installed.exists() {
        let old = folder.join(format!("{WEBVIEW_FOLDER}-old-{}", uuid::Uuid::new_v4()));
        fs::rename(&installed, old)?;
    }
    fs::rename(extracted, &installed)?;
    let _ = fs::remove_file(archive);
    Ok(installed)
}

fn is_extracted(path: &Path) -> bool {
    path.join("msedgewebview2.exe").is_file() && path.join("msedge.dll").is_file()
}

fn expanded_runtime(stage: &Path) -> Result<PathBuf> {
    if is_extracted(stage) {
        return Ok(stage.to_owned());
    }
    fs::read_dir(stage)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| is_extracted(path))
        .context("The cabinet did not contain a complete WebView2 runtime")
}

async fn grant_runtime_access(system: &Path, path: &Path) -> Result<()> {
    // AppContainer read/execute rights documented by Microsoft for Fixed Version.
    run_system_tool(
        Command::new(system.join("icacls.exe")).arg(path).args([
            "/grant",
            "*S-1-15-2-2:(OI)(CI)(RX)",
            "*S-1-15-2-1:(OI)(CI)(RX)",
            "/Q",
        ]),
        "Could not set the WebView2 runtime permissions. Use a writable local NTFS folder",
    )
    .await
}

async fn run_system_tool(command: &mut Command, description: &str) -> Result<()> {
    let result = command
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        result.status.success(),
        "{description} ({}). {}",
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

fn system_directory() -> Result<PathBuf> {
    let mut directory = [0u16; 260];
    // Windows fills the provided buffer with the System32 path.
    let length =
        unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    ensure!(
        length > 0 && length < directory.len(),
        "Could not locate the Windows system folder"
    );
    Ok(PathBuf::from(OsString::from_wide(&directory[..length])))
}

fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain([0]).collect()
}

fn message_box(title: &str, message: &str) {
    // Both strings are zero-terminated and remain valid until MessageBoxW returns.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide(title).as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

struct SetupWindow {
    hwnd: HWND,
    label: HWND,
}

impl SetupWindow {
    fn new(language: Language, existing: bool) -> Result<Self> {
        let title = wide(language.text(T::PortableSetupTitle));
        let status = wide(language.text(if existing {
            T::Starting
        } else {
            T::PortableDownloading
        }));
        // The built-in STATIC class can host a simple window and process its close button.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                title.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                490,
                130,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error()).context("Could not show WebView2 setup");
        }
        let mut window = Self {
            hwnd,
            label: null_mut(),
        };
        window.label = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                status.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                18,
                20,
                430,
                55,
                hwnd,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if window.label.is_null() {
            return Err(std::io::Error::last_os_error())
                .context("Could not show WebView2 setup status");
        }
        Ok(window)
    }

    fn is_open(&self) -> bool {
        // The handle is owned by this GUI thread.
        unsafe { IsWindow(self.hwnd) != 0 }
    }

    fn set_status(&self, value: &str) {
        unsafe { SetWindowTextW(self.label, wide(value).as_ptr()) };
    }

    fn pump_messages(&self) {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for SetupWindow {
    fn drop(&mut self) {
        if self.is_open() {
            unsafe { DestroyWindow(self.hwnd) };
        }
    }
}
