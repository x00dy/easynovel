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
use crate::story::{Backend, Message, Model, Settings};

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
}

impl Engine {
    pub async fn start(
        binary: &Path,
        model: &Model,
        settings: Settings,
        root: &Path,
    ) -> Result<Self> {
        crate::models::import(model.path.clone())?;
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
        };
        let mut command = Command::new(binary);
        command
            .arg("--model")
            .arg(&model.path)
            .args([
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
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log))
            .kill_on_drop(true);
        match settings.backend {
            Backend::Cpu => {
                command.args(["--usecpu", "--gpulayers", "0"]);
            }
            Backend::Vulkan => {
                command.args(["--usevulkan", "--gpulayers", &settings.layers.to_string()]);
            }
            Backend::Metal => {
                command.args(["--gpulayers", &settings.layers.to_string()]);
            }
        }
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
                .request(reqwest::Method::GET, "/v1/models")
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

    async fn generate_with_limit(
        &self,
        mut messages: Vec<Message>,
        answer_tokens: u32,
        response_format: Option<Value>,
        mut on_text: impl FnMut(&str),
    ) -> Result<()> {
        let max_prompt = u64::from(self.settings.context.saturating_sub(answer_tokens + 32));
        // Keep the scene instructions, the latest turn, and as much preceding history as fits.
        while let Ok(tokens) = self.tokens(&messages).await {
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
            "model": "local", "messages": messages, "stream": true,
            "max_tokens": answer_tokens,
            "temperature": self.settings.temperature,
            "reasoning_effort": "none",
            "chat_template_kwargs": { "enable_thinking": false }
        });
        if let Some(format) = response_format {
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
