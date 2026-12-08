use std::{cell::RefCell, net::TcpListener, path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::{
    process::{Child, Command},
    time::{Instant, sleep},
};
use uuid::Uuid;

use crate::draft::{Kind, Preview};
use crate::i18n::{Key as T, Text};
use crate::story::{Backend, Message, Model, ModelFormat, Settings};

pub struct Engine {
    child: RefCell<Child>,
    #[cfg(windows)]
    _job: Job,
    pub model_id: Uuid,
    pub endpoint: Endpoint,
}

#[derive(Clone)]
pub struct Endpoint {
    client: Client,
    url: String,
    token: String,
    settings: Settings,
    format: ModelFormat,
}

impl Engine {
    pub async fn start(
        binary: &Path,
        model: &Model,
        mut settings: Settings,
        root: &Path,
    ) -> Result<Self> {
        match model.format {
            ModelFormat::Gguf => {
                crate::models::import(model.path.clone())?;
            }
            ModelFormat::Mlx => {
                ensure!(ModelFormat::mlx_available(), Text::from(T::MlxUnavailable));
                crate::models::import_mlx(model.path.clone())?;
                let config: Value =
                    serde_json::from_slice(&std::fs::read(model.path.join("config.json"))?)?;
                if let Some(maximum) = crate::models::mlx_context_limit(&config) {
                    settings.context = settings.context.min(maximum);
                }
            }
        }
        let reserved = TcpListener::bind(("127.0.0.1", 0))?;
        let port = reserved.local_addr()?.port();
        let token = Uuid::new_v4().simple().to_string();
        let log_path = root.join("engine.log");
        std::fs::create_dir_all(root)?;
        let log = std::fs::File::create(&log_path)?;
        let endpoint = Endpoint {
            client: Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(2))
                .read_timeout(Duration::from_secs(240))
                .build()?,
            url: format!("http://127.0.0.1:{port}"),
            token,
            settings,
            format: model.format,
        };
        let mut command = Command::new(binary);
        if model.format == ModelFormat::Gguf {
            command.arg("--model").arg(&model.path).args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--contextsize",
                &settings.context.to_string(),
                "--password",
                &endpoint.token,
                "--skiplauncher",
                "--jinja",
                "--quiet",
            ]);
            match settings.backend {
                Backend::Auto | Backend::Cpu => {
                    command.args(["--usecpu", "--gpulayers", "0"]);
                }
                Backend::Cuda => {
                    command.args(["--usecuda", "--gpulayers", &settings.layers.to_string()]);
                }
                Backend::Vulkan => {
                    command.args(["--usevulkan", "--gpulayers", &settings.layers.to_string()]);
                }
                Backend::Metal => {
                    command.args(["--gpulayers", &settings.layers.to_string()]);
                }
            }
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if model.format == ModelFormat::Mlx {
            crate::mlx::configure(&mut command, &model.path, port, &endpoint.token);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log))
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        #[cfg(all(windows, feature = "portable"))]
        {
            let temp = root.join("tmp");
            std::fs::create_dir_all(&temp)?;
            command
                .current_dir(root)
                .env("TEMP", &temp)
                .env("TMP", &temp);
        }
        drop(reserved);
        let child = command
            .spawn()
            .with_context(|| T::EngineLaunchFailed.with([binary.display()]))?;
        #[cfg(windows)]
        let job = Job::attach(&child)?;
        let engine = Self {
            child: RefCell::new(child),
            #[cfg(windows)]
            _job: job,
            model_id: model.id,
            endpoint,
        };
        let limit = Instant::now() + Duration::from_secs(240);
        loop {
            if let Some(status) = engine.child.borrow_mut().try_wait()? {
                bail!(
                    T::EngineExitStatus.with([status.to_string(), log_path.display().to_string()])
                );
            }
            let ready = engine
                .endpoint
                .request(
                    reqwest::Method::GET,
                    if model.format == ModelFormat::Mlx {
                        "/health"
                    } else {
                        "/v1/models"
                    },
                )
                .timeout(Duration::from_secs(2))
                .send()
                .await;
            if ready.is_ok_and(|response| response.status().is_success()) {
                return Ok(engine);
            }
            ensure!(
                Instant::now() < limit,
                T::EngineTimeout.with([log_path.display()])
            );
            sleep(Duration::from_millis(400)).await;
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(None))
    }
}

impl Endpoint {
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.url))
            .bearer_auth(&self.token)
    }

    pub async fn abort(&self) -> Result<()> {
        // MLX-LM stops the generator when the streaming client disconnects.
        if self.format == ModelFormat::Mlx {
            return Ok(());
        }
        self.request(reqwest::Method::POST, "/api/extra/abort")
            .json(&json!({}))
            .timeout(Duration::from_secs(5))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    async fn tokens(&self, messages: &[Message]) -> Result<u64> {
        let counts: Value = self
            .request(reqwest::Method::POST, "/api/extra/tokencount")
            .json(&json!({ "messages": messages }))
            .timeout(Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        counts["value"]
            .as_u64()
            .context(Text::from(T::MissingTokenCount))
    }

    pub async fn generate(&self, messages: Vec<Message>, on_text: impl FnMut(&str)) -> Result<()> {
        self.generate_with_limit(messages, self.settings.answer_tokens, None, on_text)
            .await
    }

    pub async fn draft(&self, kind: Kind, messages: Vec<Message>) -> Result<Preview> {
        let mut output = String::new();
        let (answer_tokens, error) = match kind {
            Kind::Character => (600, T::CharacterInvalid),
            Kind::Scene => (700, T::SceneInvalid),
        };
        self.generate_with_limit(
            messages,
            answer_tokens,
            Some(kind.response_format()),
            |chunk| {
                output.push_str(chunk);
            },
        )
        .await?;
        kind.parse(&output).context(Text::from(error))
    }

    pub async fn translation_request(
        &self,
        messages: Vec<Message>,
        format: Value,
    ) -> Result<String> {
        let mut output = String::new();
        let limit = (self.settings.context / 2).min(1024);
        let mut endpoint = self.clone();
        endpoint.settings.temperature = 0.2;
        endpoint
            .generate_with_limit(messages, limit, Some(format), |chunk| {
                output.push_str(chunk)
            })
            .await?;
        Ok(output)
    }

    async fn generate_with_limit(
        &self,
        mut messages: Vec<Message>,
        answer_tokens: u32,
        response_format: Option<Value>,
        mut on_text: impl FnMut(&str),
    ) -> Result<()> {
        let max_prompt = u64::from(self.settings.context.saturating_sub(answer_tokens + 32));
        // Keep the scene instructions, the latest turn, and as much preceding history as fits.
        loop {
            let tokens = match self.tokens(&messages).await {
                Ok(tokens) => tokens,
                Err(error) if self.format == ModelFormat::Mlx => return Err(error),
                Err(_) => break,
            };
            if tokens <= max_prompt {
                break;
            }
            ensure!(messages.len() > 2, Text::from(T::ContextTooSmall));
            messages.remove(1);
            if messages.len() > 2 && messages[1].role == crate::story::Role::Assistant {
                messages.remove(1);
            }
        }
        let mut request = json!({
            "model": if self.format == ModelFormat::Mlx { "default_model" } else { "local" },
            "messages": messages, "stream": true,
            "max_tokens": answer_tokens,
            "temperature": self.settings.temperature,
            "reasoning_effort": "none",
            "chat_template_kwargs": { "enable_thinking": false, "enable_thoughts": false }
        });
        if self.format == ModelFormat::Gguf
            && let Some(format) = response_format
        {
            request["response_format"] = format;
        }
        let response = self
            .request(reqwest::Method::POST, "/v1/chat/completions")
            .json(&request)
            .send()
            .await
            .context(Text::from(T::EngineConnectionLost))?;
        if !response.status().is_success() {
            let code = response.status();
            let detail: String = response
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect();
            bail!(T::EngineRejected.with([code.to_string(), detail]));
        }
        read_stream(response, &mut on_text).await
    }
}

#[cfg(all(test, any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
mod live_tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires an RTX GPU, a local Gemma GGUF, and the managed CUDA download"]
    async fn rtx_generates_with_a_128k_context() -> Result<()> {
        let path =
            std::env::var_os("EASYNOVEL_CUDA_SMOKE_GGUF").context("set the test model path")?;
        let model = crate::models::import(path.into())?;
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let backend = crate::hardware::Hardware::detect().automatic_backend();
        ensure!(backend == Backend::Cuda, "automatic mode must select CUDA");
        let binary =
            crate::models::install_engine(&crate::models::web_client()?, root, backend, |_| {})
                .await?;
        let settings = Settings {
            backend,
            context: 131_072,
            answer_tokens: 32,
            ..Settings::default()
        };
        let engine = Engine::start(&binary, &model, settings, root)
            .await
            .with_context(|| {
                std::fs::read_to_string(root.join("engine.log")).unwrap_or_default()
            })?;
        let mut response = String::new();
        engine
            .endpoint
            .generate(
                vec![Message::new(
                    crate::story::Role::User,
                    "Say hello in one short English sentence.",
                )],
                |chunk| response.push_str(chunk),
            )
            .await?;
        ensure!(!response.trim().is_empty(), "empty CUDA response");
        let log = std::fs::read_to_string(root.join("engine.log"))?;
        ensure!(
            log.contains("CUDA0") && log.contains("131072"),
            "unexpected engine log: {log}"
        );
        Ok(())
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[tokio::test]
    #[ignore = "downloads a test model and requires a Metal GPU"]
    async fn mlx_catalog_download_and_inference() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let client = crate::models::web_client()?;
        let repo = "mlx-community/SmolLM2-135M-Instruct-8bit";
        let files = crate::models::variants(&client, repo, ModelFormat::Mlx).await?;
        let weights = files
            .first()
            .context("MLX catalog must return the model bundle")?;
        let model = crate::models::download_model(&client, root, weights, |_| {}).await?;
        let python = crate::mlx::prepare(root, |_| {}).await.with_context(|| {
            std::fs::read_to_string(root.join("mlx-install.log")).unwrap_or_default()
        })?;
        let settings = Settings {
            answer_tokens: 32,
            ..Settings::default()
        };
        let engine = Engine::start(&python, &model, settings, root)
            .await
            .with_context(|| {
                std::fs::read_to_string(root.join("engine.log")).unwrap_or_default()
            })?;
        let mut response = String::new();
        engine
            .endpoint
            .generate(
                vec![Message::new(
                    crate::story::Role::User,
                    "Say hello in one short English sentence.",
                )],
                |chunk| response.push_str(chunk),
            )
            .await
            .with_context(|| {
                std::fs::read_to_string(root.join("engine.log")).unwrap_or_default()
            })?;
        ensure!(!response.trim().is_empty(), "empty MLX response");
        Ok(())
    }
}

async fn read_stream(
    mut response: reqwest::Response,
    on_text: &mut impl FnMut(&str),
) -> Result<()> {
    let mut pending = Vec::new();
    while let Some(bytes) = response.chunk().await? {
        pending.extend_from_slice(&bytes);
        let mut handled = 0;
        while let Some(end) = pending[handled..].iter().position(|&byte| byte == b'\n') {
            let end = handled + end;
            let line = std::str::from_utf8(&pending[handled..end])?.trim();
            handled = end + 1;
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                continue;
            };
            if data == "[DONE]" {
                return Ok(());
            }
            let value: Value =
                serde_json::from_str(data).context(Text::from(T::InvalidEngineReply))?;
            if let Some(error) = value.get("error") {
                bail!(T::EngineError.with([error]));
            }
            if let Some(text) = value["choices"][0]["delta"]["content"].as_str() {
                on_text(text);
            }
        }
        pending.drain(..handled);
        ensure!(
            pending.len() < 1024 * 1024,
            Text::from(T::EngineChunkTooLarge)
        );
    }
    bail!(Text::from(T::StreamInterrupted))
}

#[cfg(windows)]
struct Job(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Job {
    fn attach(child: &Child) -> Result<Self> {
        use windows_sys::Win32::System::JobObjects::*;
        let process = child
            .raw_handle()
            .context(Text::from(T::EngineProcessEnded))?;
        // PyInstaller's executable starts a worker. Closing the job stops both processes.
        let job = Self(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        ensure!(
            !job.0.is_null(),
            T::EngineProcessGroup.with([std::io::Error::last_os_error()])
        );
        let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limit as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limit) as u32,
            )
        };
        let assigned = configured != 0 && unsafe { AssignProcessToJobObject(job.0, process) } != 0;
        ensure!(
            assigned,
            T::EngineProcessAttach.with([std::io::Error::last_os_error()])
        );
        Ok(job)
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}
