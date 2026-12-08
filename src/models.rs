use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use reqwest::{Client, StatusCode, Url, header};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::story::{Backend, Model, ModelFormat};
use crate::{
    hardware::MemoryEstimate,
    i18n::{Key as T, Text},
};

mod gguf;
mod presets;
pub use presets::PRESETS;

const HF: &str = "https://huggingface.co";
static SHARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.*)-(\d{5})-of-(\d{5})\.gguf$").unwrap());

#[derive(Clone, Deserialize, PartialEq)]
pub struct Repo {
    pub id: String,
    #[serde(default)]
    pub downloads: u64,
    gguf: Option<GgufMetadata>,
}

impl Repo {
    pub fn q4_size(&self) -> Option<u64> {
        // Around five effective bits per parameter, including quantization blocks.
        self.parameters()
            .map(|parameters| parameters.saturating_mul(5) / 8)
    }

    pub fn parameters(&self) -> Option<u64> {
        self.gguf.as_ref().and_then(GgufMetadata::parameters)
    }
}

#[derive(Clone, Deserialize, PartialEq)]
struct GgufMetadata {
    total: Option<u64>,
}

impl GgufMetadata {
    fn parameters(&self) -> Option<u64> {
        self.total.filter(|total| *total > 0)
    }
}

#[derive(Clone, Deserialize)]
struct Lfs {
    sha256: Option<String>,
    size: Option<u64>,
}

#[derive(Clone, Deserialize)]
struct RemoteFile {
    rfilename: String,
    size: Option<u64>,
    lfs: Option<Lfs>,
}

impl RemoteFile {
    fn byte_size(&self) -> Option<u64> {
        self.size
            .filter(|size| *size > 0)
            .or_else(|| self.lfs.as_ref()?.size.filter(|size| *size > 0))
    }
}

#[derive(Clone)]
pub struct Quant {
    pub name: String,
    pub size: Option<u64>,
    pub parameters: Option<u64>,
    pub format: ModelFormat,
    repo: String,
    revision: String,
    files: Vec<RemoteFile>,
}

impl Quant {
    pub fn installed(&self, model: &Model) -> bool {
        model.format == self.format
            && model.repo.as_deref() == Some(&self.repo)
            && model.name == self.name
            && model.path.exists()
    }

    fn folder(&self, root: &Path) -> Result<PathBuf> {
        let (owner, repo) = repo_parts(&self.repo)?;
        Ok(root
            .join("models")
            .join(owner)
            .join(repo)
            .join(&self.revision))
    }
}

#[derive(Clone, Default)]
pub struct Progress {
    pub title: String,
    pub transferred: u64,
    pub total: u64,
}

pub fn web_client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("EasyNovel/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(40))
        .build()?)
}

fn hf_url(parts: &[&str]) -> Result<Url> {
    let mut url = Url::parse(HF)?;
    url.path_segments_mut().expect("HTTPS URL").extend(parts);
    Ok(url)
}

fn repo_parts(repo: &str) -> Result<(&str, &str)> {
    let (owner, model) = repo.split_once('/').context(Text::from(T::RepoFormat))?;
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    ensure!(valid(owner) && valid(model), Text::from(T::InvalidRepo));
    Ok((owner, model))
}

pub fn exact_repo(query: &str) -> Option<String> {
    if let Ok(url) = Url::parse(query) {
        if url.scheme() != "https" || url.host_str() != Some("huggingface.co") {
            return None;
        }
        let mut parts = url.path_segments()?;
        let repo = format!("{}/{}", parts.next()?, parts.next()?);
        return repo_parts(&repo).is_ok().then_some(repo);
    }
    repo_parts(query).is_ok().then(|| query.to_owned())
}

pub async fn search(client: &Client, query: &str, format: ModelFormat) -> Result<Vec<Repo>> {
    let filter = match format {
        ModelFormat::Gguf => "gguf",
        ModelFormat::Mlx => "mlx",
    };
    let response = client
        .get(hf_url(&["api", "models"])?)
        .query(&[
            ("search", query),
            ("filter", filter),
            ("sort", "downloads"),
            ("direction", "-1"),
            ("limit", "24"),
            ("expand", "downloads"),
            ("expand", "gguf"),
        ])
        .send()
        .await
        .context(Text::from(T::HfUnavailable))?;
    Ok(checked(response).await?.json().await?)
}

pub async fn variants(client: &Client, repo: &str, format: ModelFormat) -> Result<Vec<Quant>> {
    #[derive(Deserialize)]
    struct Details {
        sha: String,
        siblings: Vec<RemoteFile>,
        gguf: Option<GgufMetadata>,
        #[serde(default)]
        tags: Vec<String>,
    }
    let (owner, model) = repo_parts(repo)?;
    let response = client
        .get(hf_url(&["api", "models", owner, model])?)
        .query(&[("blobs", "true")])
        .send()
        .await
        .context(Text::from(T::HfOpenFailed))?;
    let info: Details = checked(response).await?.json().await?;
    ensure!(
        info.sha.len() == 40 && info.sha.bytes().all(|b| b.is_ascii_hexdigit()),
        Text::from(T::UnknownRevision)
    );
    if format == ModelFormat::Mlx {
        let files: Vec<_> = info
            .siblings
            .into_iter()
            .filter(|file| mlx_file(&file.rfilename))
            .collect();
        if !info.tags.iter().any(|tag| tag == "mlx")
            || !mlx_files_present(files.iter().map(|file| file.rfilename.as_str()))
        {
            return Ok(Vec::new());
        }
        return Ok(vec![Quant {
            name: model.to_owned(),
            size: combined_size(&files),
            parameters: None,
            format,
            repo: repo.to_owned(),
            revision: info.sha,
            files,
        }]);
    }
    let mut variants = Vec::new();
    for file in info
        .siblings
        .iter()
        .filter(|f| is_weights(&f.rfilename) && safe_file(&f.rfilename))
    {
        let (name, files) = if let Some(captures) = SHARD.captures(&file.rfilename) {
            if &captures[2] != "00001" {
                continue;
            }
            let prefix = &captures[1];
            let total: u32 = captures[3].parse()?;
            if total == 0 || total > 512 {
                continue;
            }
            let shards: Option<Vec<_>> = (1..=total)
                .map(|index| {
                    let name = format!("{prefix}-{index:05}-of-{total:05}.gguf");
                    info.siblings
                        .iter()
                        .find(|f| {
                            f.rfilename.eq_ignore_ascii_case(&name) && safe_file(&f.rfilename)
                        })
                        .cloned()
                })
                .collect();
            let Some(shards) = shards else {
                continue;
            };
            (format!("{prefix}.gguf"), shards)
        } else {
            (file.rfilename.clone(), vec![file.clone()])
        };
        variants.push(Quant {
            name,
            size: combined_size(&files),
            parameters: info.gguf.as_ref().and_then(GgufMetadata::parameters),
            format,
            revision: info.sha.clone(),
            repo: repo.to_owned(),
            files,
        });
    }
    variants.sort_by_key(|quant| {
        (
            !quant.name.to_ascii_uppercase().contains("Q4_K_M"),
            quant.name.to_ascii_lowercase(),
        )
    });
    Ok(variants)
}

fn combined_size(files: &[RemoteFile]) -> Option<u64> {
    files
        .iter()
        .try_fold(0_u64, |total, file| total.checked_add(file.byte_size()?))
}

fn safe_file(name: &str) -> bool {
    !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && name.split('/').all(|part| {
            !part.is_empty() && !part.ends_with(['.', ' ']) && !part.chars().any(char::is_control)
        })
}

fn is_weights(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    name.ends_with(".gguf") && !name.contains("mmproj") && !name.starts_with("imatrix")
}

fn mlx_file(name: &str) -> bool {
    safe_file(name)
        && !name.contains('/')
        && ((name.ends_with(".safetensors") && !name.starts_with("adapter"))
            || matches!(
                name,
                "config.json"
                    | "generation_config.json"
                    | "model.safetensors.index.json"
                    | "tokenizer.json"
                    | "tokenizer.model"
                    | "tokenizer_config.json"
                    | "added_tokens.json"
                    | "special_tokens_map.json"
                    | "chat_template.jinja"
                    | "vocab.json"
                    | "merges.txt"
                    | "tekken.json"
                    | "preprocessor_config.json"
                    | "processor_config.json"
            ))
}

fn mlx_files_present<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut config = false;
    let mut weights = false;
    let mut tokenizer = false;
    for name in names {
        config |= name == "config.json";
        weights |= name.ends_with(".safetensors") && mlx_file(name);
        tokenizer |= matches!(
            name,
            "tokenizer.json" | "tokenizer.model" | "vocab.json" | "tekken.json"
        );
    }
    config && weights && tokenizer
}

#[derive(Clone, Copy)]
pub struct LocalModelMemory {
    weights: u64,
    gemma_parameters: Option<u64>,
}

impl LocalModelMemory {
    pub fn estimate(self, context: u32) -> MemoryEstimate {
        if let Some(parameters) = self.gemma_parameters {
            MemoryEstimate::gemma4_edge(self.weights, parameters, context)
        } else {
            MemoryEstimate::new(Some(self.weights), None, context).expect("nonempty weights")
        }
    }
}

pub fn local_memory(model: &Model) -> Option<LocalModelMemory> {
    let weight = |path: &Path| {
        let metadata = fs::metadata(path).ok()?;
        (metadata.is_file() && metadata.len() > 0).then_some(metadata.len())
    };
    let weights = match model.format {
        ModelFormat::Mlx => fs::read_dir(&model.path)
            .ok()?
            .try_fold(0_u64, |total, entry| {
                let entry = entry.ok()?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    return Some(total);
                };
                if name.ends_with(".safetensors") && mlx_file(name) {
                    total.checked_add(weight(&entry.path())?)
                } else {
                    Some(total)
                }
            })?,
        ModelFormat::Gguf => {
            let filename = model.path.file_name()?.to_str()?;
            if let Some(shard) = SHARD.captures(filename) {
                let count = shard[3].parse::<u32>().ok()?;
                if !(1..=512).contains(&count) {
                    return None;
                }
                let stem = &shard[1];
                (1..=count).try_fold(0_u64, |total, index| {
                    let path = model
                        .path
                        .with_file_name(format!("{stem}-{index:05}-of-{count:05}.gguf"));
                    total.checked_add(weight(&path)?)
                })?
            } else {
                weight(&model.path)?
            }
        }
    };
    (weights > 0).then(|| LocalModelMemory {
        weights,
        gemma_parameters: PRESETS
            .iter()
            .find(|preset| preset.matches_local(model))
            .map(|preset| preset.parameters),
    })
}

pub fn mlx_context_limit(config: &serde_json::Value) -> Option<u32> {
    config["text_config"]["max_position_embeddings"]
        .as_u64()
        .or_else(|| config["max_position_embeddings"].as_u64())
        .and_then(|limit| u32::try_from(limit).ok())
        .filter(|limit| *limit > 0)
}

pub fn local_context_limit(model: &Model) -> Option<u32> {
    match model.format {
        ModelFormat::Gguf => gguf::context_limit(&model.path),
        ModelFormat::Mlx => {
            let config =
                serde_json::from_reader(fs::File::open(model.path.join("config.json")).ok()?)
                    .ok()?;
            mlx_context_limit(&config)
        }
    }
}

pub fn import_mlx(path: PathBuf) -> Result<Model> {
    let path = dunce_path(path.canonicalize()?);
    let names = fs::read_dir(&path)?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect::<Vec<_>>();
    ensure!(
        mlx_files_present(names.iter().map(String::as_str)),
        Text::from(T::MlxFilesRequired)
    );
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context(Text::from(T::UnreadableFilename))?;
    Ok(Model {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        path,
        repo: None,
        format: ModelFormat::Mlx,
    })
}

fn gguf_header(path: &Path) -> Result<()> {
    let mut file =
        fs::File::open(path).with_context(|| T::FileOpenFailed.with([path.display()]))?;
    let mut bytes = [0; 8];
    file.read_exact(&mut bytes)
        .context(Text::from(T::IncompleteGguf))?;
    ensure!(
        &bytes[..4] == b"GGUF" && matches!(u32::from_le_bytes(bytes[4..].try_into()?), 2 | 3),
        Text::from(T::WrongGgufVersion)
    );
    Ok(())
}

pub fn import(path: PathBuf) -> Result<Model> {
    let path = dunce_path(path.canonicalize()?);
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .context(Text::from(T::UnreadableFilename))?;
    ensure!(is_weights(file), Text::from(T::ChooseWeights));
    let mut first = path.clone();
    let mut name = file.to_owned();
    if let Some(captures) = SHARD.captures(file) {
        let stem = &captures[1];
        let count: u32 = captures[3].parse()?;
        let selected: u32 = captures[2].parse()?;
        ensure!(
            count > 0 && count <= 512 && selected > 0 && selected <= count,
            Text::from(T::InvalidShardName)
        );
        for index in 1..=count {
            let shard = path.with_file_name(format!("{stem}-{index:05}-of-{count:05}.gguf"));
            gguf_header(&shard)?;
            if index == 1 {
                first = shard;
            }
        }
        name = format!("{stem}.gguf");
    } else {
        gguf_header(&path)?;
    }
    Ok(Model {
        id: Uuid::new_v4(),
        name,
        path: first,
        repo: None,
        format: ModelFormat::Gguf,
    })
}

pub(crate) fn dunce_path(path: PathBuf) -> PathBuf {
    // KoboldCpp's bundled Python and older backend builds expect conventional Windows paths.
    if cfg!(windows) {
        let text = path.to_string_lossy();
        if let Some(normal) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{normal}"));
        }
        if let Some(normal) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(normal);
        }
    }
    path
}

pub async fn download_model(
    client: &Client,
    root: &Path,
    quant: &Quant,
    mut progress: impl FnMut(Progress),
) -> Result<Model> {
    let (owner, repo) = repo_parts(&quant.repo)?;
    let folder = quant.folder(root)?;
    let mut complete = 0;
    for file in &quant.files {
        let path = folder.join(&file.rfilename);
        let mut parts = vec![owner, repo, "resolve", &quant.revision];
        parts.extend(file.rfilename.split('/'));
        let hash = file.lfs.as_ref().and_then(|lfs| lfs.sha256.as_deref());
        let written = download(
            client,
            hf_url(&parts)?,
            &path,
            file.byte_size().unwrap_or(0),
            hash,
            |count, total| {
                progress(Progress {
                    title: quant.name.clone(),
                    transferred: complete + count,
                    total: quant
                        .size
                        .unwrap_or(if quant.files.len() == 1 { total } else { 0 }),
                });
            },
        )
        .await?;
        complete += written;
        if quant.format == ModelFormat::Gguf {
            gguf_header(&path)?;
        }
    }
    Ok(Model {
        id: Uuid::new_v4(),
        name: quant.name.clone(),
        repo: Some(quant.repo.clone()),
        format: quant.format,
        path: match quant.format {
            ModelFormat::Gguf => folder.join(&quant.files[0].rfilename),
            ModelFormat::Mlx => folder,
        },
    })
}

const ENGINE_VERSION: &str = "v1.126.2";
const PREVIOUS_ENGINE_VERSION: &str = "v1.126.1";

fn engine_asset(backend: Backend) -> Option<(&'static str, &'static str)> {
    match (env::consts::OS, env::consts::ARCH, backend) {
        ("windows", "x86_64", Backend::Cuda) => Some((
            "koboldcpp.exe",
            "2307290b5dd7d8a2c37975344627a10af892393c8dcf9a565ebe49b3e4406847",
        )),
        ("windows", "x86_64", _) => Some((
            "koboldcpp-nocuda.exe",
            "6943814a54ffdbf7b28d9097882cce866bbca237c35598ba91881932bf2234ac",
        )),
        ("macos", "aarch64", _) => Some((
            "koboldcpp-mac-arm64",
            "46fdb957b6fd4313c8c4286229814f6339d1d6e3cf76ab2c369bafea88560472",
        )),
        _ => None,
    }
}

pub fn cached_engine(root: &Path, backend: Backend) -> Option<PathBuf> {
    let (name, _) = engine_asset(backend)?;
    let runtime = root.join("runtime");
    [ENGINE_VERSION, PREVIOUS_ENGINE_VERSION]
        .into_iter()
        .map(|version| runtime.join(version).join(name))
        .find(|path| path.is_file())
}

pub async fn install_engine(
    client: &Client,
    root: &Path,
    backend: Backend,
    mut progress: impl FnMut(Progress),
) -> Result<PathBuf> {
    let (name, digest) = engine_asset(backend).context(Text::from(T::ManualEngineRequired))?;
    let path = root.join("runtime").join(ENGINE_VERSION).join(name);
    let url = Url::parse(&format!(
        "https://github.com/LostRuins/koboldcpp/releases/download/{ENGINE_VERSION}/{name}"
    ))?;
    download(client, url, &path, 0, Some(digest), |transferred, total| {
        progress(Progress {
            title: name.into(),
            transferred,
            total,
        });
    })
    .await
    .with_context(|| T::EngineDownloadFailed.with([name, ENGINE_VERSION]))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(path)
}

async fn checked(response: reqwest::Response) -> Result<reqwest::Response> {
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => bail!(Text::from(T::ServiceRestricted)),
        StatusCode::NOT_FOUND => bail!(Text::from(T::ServiceNotFound)),
        StatusCode::TOO_MANY_REQUESTS => {
            bail!(Text::from(T::ServiceRateLimited))
        }
        _ => Ok(response.error_for_status()?),
    }
}

pub(crate) async fn download(
    client: &Client,
    url: Url,
    path: &Path,
    expected: u64,
    hash: Option<&str>,
    mut update: impl FnMut(u64, u64),
) -> Result<u64> {
    let folder = path
        .parent()
        .context(Text::from(T::MissingDownloadFolder))?;
    tokio::fs::create_dir_all(folder).await?;
    if let Ok(existing) = tokio::fs::metadata(path).await {
        ensure!(existing.is_file(), Text::from(T::DownloadPathInUse));
        let size_ok = expected == 0 || expected == existing.len();
        let hash_ok = match hash {
            Some(hash) if size_ok => file_hash(path).await?.eq_ignore_ascii_case(hash),
            _ => size_ok,
        };
        if hash_ok {
            update(existing.len(), existing.len());
            return Ok(existing.len());
        }
    }
    let part = path.with_file_name(format!(
        ".{}.part",
        path.file_name().unwrap().to_string_lossy()
    ));
    let mut offset = tokio::fs::metadata(&part)
        .await
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if offset > 0 && offset == expected && hash.is_some_and(|hash| !hash.is_empty()) {
        if file_hash(&part).await?.eq_ignore_ascii_case(hash.unwrap()) {
            tokio::fs::rename(&part, path).await?;
            update(offset, offset);
            return Ok(offset);
        }
        offset = 0;
    }
    let mut request = client.get(url.clone());
    if offset > 0 {
        request = request.header(header::RANGE, format!("bytes={offset}-"));
    }
    let mut response = request
        .send()
        .await
        .context(Text::from(T::DownloadStartFailed))?;
    if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        response = client.get(url).send().await?;
        offset = 0;
    }
    let mut response = checked(response).await?;
    if response.status() == StatusCode::PARTIAL_CONTENT {
        let range = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        ensure!(
            range.starts_with(&format!("bytes {offset}-")),
            Text::from(T::WrongDownloadRange)
        );
    } else {
        offset = 0;
    }
    let total = if expected > 0 {
        expected
    } else {
        response
            .content_length()
            .map(|len| len + offset)
            .unwrap_or(0)
    };
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(offset == 0)
        .append(offset > 0)
        .open(&part)
        .await?;
    let mut count = offset;
    let mut last_update = std::time::Instant::now();
    update(count, total);
    while let Some(chunk) = response.chunk().await? {
        file.write_all(&chunk).await?;
        count += chunk.len() as u64;
        if last_update.elapsed() >= Duration::from_millis(150) {
            update(count, total);
            last_update = std::time::Instant::now();
        }
    }
    file.sync_all().await?;
    drop(file);
    ensure!(
        count > 0 && (total == 0 || count == total),
        Text::from(T::DownloadInterrupted)
    );
    if let Some(hash) = hash
        && !file_hash(&part).await?.eq_ignore_ascii_case(hash)
    {
        tokio::fs::remove_file(&part).await?;
        bail!(Text::from(T::ChecksumMismatch));
    }
    tokio::fs::rename(&part, path).await?;
    update(count, total);
    Ok(count)
}

async fn file_hash(path: &Path) -> Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let size = file.read(&mut buffer).await?;
        if size == 0 {
            break;
        }
        digest.update(&buffer[..size]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn split_weight_size_requires_every_shard_and_accepts_lfs_size() {
        let mut files: Vec<RemoteFile> = serde_json::from_value(serde_json::json!([
            {"rfilename": "part-00001-of-00002.gguf", "size": 300},
            {"rfilename": "part-00002-of-00002.gguf", "lfs": {"size": 500}}
        ]))
        .unwrap();
        assert_eq!(combined_size(&files), Some(800));
        files[1].lfs = None;
        assert_eq!(combined_size(&files), None);
    }

    #[test]
    fn launch_memory_estimate_includes_all_local_weight_shards() {
        let folder = tempfile::tempdir().unwrap();
        let first = folder.path().join("model-00001-of-00002.gguf");
        let second = folder.path().join("model-00002-of-00002.gguf");
        fs::File::create(&first).unwrap().set_len(300).unwrap();
        let model = Model {
            id: Uuid::nil(),
            name: "model.gguf".into(),
            repo: None,
            format: ModelFormat::Gguf,
            path: first,
        };
        assert!(local_memory(&model).is_none());
        fs::File::create(second).unwrap().set_len(500).unwrap();
        assert_eq!(
            local_memory(&model).map(|memory| memory.estimate(4096)),
            MemoryEstimate::new(Some(800), None, 4096),
        );
    }
}
