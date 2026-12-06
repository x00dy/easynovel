use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use reqwest::Url;
use tokio::process::Command;

use crate::{
    i18n::{Key as T, Text},
    models::{self, Progress},
};

const UV: &str = "0.13.13";
const UV_ARCHIVE: &str = "uv-aarch64-apple-darwin.tar.gz";
const UV_DIGEST: &str = "9e859ab62a9ad9a37ad8f33bb6982fd1529f1d6cd166355b77eb30fec703a5e5";
const MLX_LM: &str = "0.32.2";

pub fn python(root: &Path) -> PathBuf {
    root.join("runtime/mlx-lm")
        .join(MLX_LM)
        .join("venv/bin/python")
}

pub async fn prepare(root: &Path, mut progress: impl FnMut(Progress)) -> Result<PathBuf> {
    let runtime = root.join("runtime/mlx-lm");
    let version = runtime.join(MLX_LM);
    let python = python(root);
    let ready = version.join("ready");
    if ready.is_file() && python.is_file() {
        return Ok(python);
    }
    fs::create_dir_all(&version)?;
    let log = root.join("mlx-install.log");
    let mut log_file = fs::File::create(&log)?;
    let uv = install_uv(&runtime, &log, &mut log_file, &mut progress).await?;
    progress(Progress {
        title: "MLX-LM".into(),
        ..Default::default()
    });
    let venv = version.join("venv");
    let command = || {
        let mut command = Command::new(&uv);
        command
            .current_dir(&runtime)
            .env("UV_NO_CONFIG", "1")
            .env("UV_CACHE_DIR", runtime.join("cache"))
            .env("UV_PYTHON_INSTALL_DIR", runtime.join("python"));
        command
    };
    run(
        command()
            .args(["venv", "--python", "3.12", "--managed-python", "--clear"])
            .arg(&venv),
        &log,
        &mut log_file,
    )
    .await?;
    run(
        command()
            .args(["pip", "install", "--python"])
            .arg(&python)
            .arg(format!("mlx-lm=={MLX_LM}")),
        &log,
        &mut log_file,
    )
    .await?;
    run(
        Command::new(&python).args(["-c", "import mlx_lm.server"]),
        &log,
        &mut log_file,
    )
    .await?;
    fs::write(ready, MLX_LM)?;
    Ok(python)
}

async fn install_uv(
    root: &Path,
    log: &Path,
    log_file: &mut fs::File,
    progress: &mut impl FnMut(Progress),
) -> Result<PathBuf> {
    let folder = root.join("uv").join(UV);
    let binary = folder.join("uv-aarch64-apple-darwin/uv");
    if binary.is_file() {
        return Ok(binary);
    }
    let archive = folder.join(UV_ARCHIVE);
    let url = Url::parse(&format!(
        "https://github.com/astral-sh/uv/releases/download/{UV}/{UV_ARCHIVE}"
    ))?;
    models::download(
        &models::web_client()?,
        url,
        &archive,
        14_775_736,
        Some(UV_DIGEST),
        |transferred, total| {
            progress(Progress {
                title: "MLX-LM · uv".into(),
                transferred,
                total,
            });
        },
    )
    .await?;
    let stage = tempfile::tempdir_in(&folder)?;
    run(
        Command::new("/usr/bin/tar")
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(stage.path())
            .arg("uv-aarch64-apple-darwin/uv"),
        log,
        log_file,
    )
    .await?;
    fs::rename(
        stage.path().join("uv-aarch64-apple-darwin"),
        folder.join("uv-aarch64-apple-darwin"),
    )?;
    fs::remove_file(&archive)?;
    Ok(binary)
}

async fn run(command: &mut Command, path: &Path, log: &mut fs::File) -> Result<()> {
    let status = tokio::time::timeout(
        Duration::from_secs(600),
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log.try_clone()?))
            .kill_on_drop(true)
            .status(),
    )
    .await
    .with_context(|| T::MlxInstallFailed.with([path.display()]))?
    .with_context(|| T::MlxInstallFailed.with([path.display()]))?;
    ensure!(status.success(), T::MlxInstallFailed.with([path.display()]));
    Ok(())
}

pub fn configure(command: &mut Command, model: &Path, port: u16, token: &str) {
    command
        .args([
            "-c",
            include_str!("mlx_server.py"),
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--model",
        ])
        .arg(model)
        .args(["--prompt-cache-size", "1"])
        .env("EASYNOVEL_MLX_TOKEN", token)
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1");
}
