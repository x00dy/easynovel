use dioxus::{
    core::{Task, spawn_forever},
    prelude::*,
};

use super::compatibility::{bytes, hardware_panel, model_fit};
use super::{Icon, Page, Ui, file_dialog};
use crate::{
    engine::Engine,
    hardware::{Hardware, MemoryEstimate},
    i18n::{Key as T, Text},
    models::{self, Progress, Quant, Repo},
    story::{Backend, Settings},
};

#[derive(Clone, Default)]
enum Catalog {
    #[default]
    Empty,
    Loading,
    Repos(Vec<Repo>),
    Files(String, Vec<Quant>),
    Failed(Text),
}

fn search(mut state: Signal<Catalog>, mut job: Signal<Option<Task>>, input: String) {
    if let Some(task) = *job.peek() {
        task.cancel();
    }
    let input = input.trim().to_owned();
    if input.is_empty() {
        state.set(Catalog::Empty);
        return;
    }
    state.set(Catalog::Loading);
    job.set(Some(spawn(async move {
        let result: anyhow::Result<Catalog> = async {
            let client = models::web_client()?;
            if let Some(repo) = models::exact_repo(&input) {
                let variants = models::variants(&client, &repo).await?;
                Ok(Catalog::Files(repo, variants))
            } else {
                Ok(Catalog::Repos(models::search(&client, &input).await?))
            }
        }
        .await;
        state.set(match result {
            Ok(result) => result,
            Err(error) => Catalog::Failed(Text::from_error(&error)),
        });
        job.set(None);
    })));
}

fn download(mut ui: Ui, quant: Quant) {
    if ui.transfer.peek().is_some() || *ui.starting.peek() {
        return;
    }
    ui.clear_feedback();
    ui.transfer.set(Some(Progress {
        title: quant.name.clone(),
        total: quant.size.unwrap_or(0),
        transferred: 0,
    }));
    let task = spawn_forever(async move {
        let result = async {
            let client = models::web_client()?;
            models::download_model(&client, ui.root(), &quant, |progress| {
                ui.transfer.set(Some(progress))
            })
            .await
        }
        .await;
        ui.transfer.set(None);
        ui.download_task.set(None);
        match result {
            Ok(model) => {
                if ui.change(|library| {
                    let previous = library.selected_model;
                    library.add_model(model);
                    if ui.engine.peek().is_some() || ui.reply.peek().is_some() {
                        library.selected_model = previous;
                    }
                }) {
                    ui.notice(T::ModelAdded);
                }
            }
            Err(error) => ui.failure(error),
        }
    });
    ui.download_task.set(Some(task));
}

fn start(mut ui: Ui) {
    if *ui.starting.peek() || ui.transfer.peek().is_some() || ui.generating.peek().is_some() {
        return;
    }
    let library = ui.library.peek();
    let Some(model) = library.model().cloned() else {
        return;
    };
    let settings = library.settings;
    let binary = library
        .engine_path
        .clone()
        .or_else(|| models::managed_engine(ui.root()));
    drop(library);
    ui.clear_feedback();
    ui.starting.set(true);
    ui.engine.set(None);
    spawn_forever(async move {
        let result = async {
            let binary = match binary {
                Some(existing) if existing.is_file() => existing,
                _ => {
                    let client = models::web_client()?;
                    models::install_engine(&client, ui.root(), |progress| {
                        ui.transfer.set(Some(progress))
                    })
                    .await?
                }
            };
            ui.transfer.set(None);
            Engine::start(&binary, &model, settings, ui.root()).await
        }
        .await;
        ui.transfer.set(None);
        ui.starting.set(false);
        match result {
            Ok(engine) => {
                ui.engine.set(Some(engine));
                ui.notice(T::ModelStarted);
            }
            Err(error) => ui.failure(error),
        }
    });
}

#[component]
pub fn Models() -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let mut query = use_signal(String::new);
    let catalog = use_signal(Catalog::default);
    let task = use_signal(|| None::<Task>);
    let mut browsing = use_signal(|| false);
    let mut hardware =
        use_resource(|| async { tokio::task::spawn_blocking(Hardware::detect).await.ok() });
    let snapshot = hardware.read();
    let checking_hardware = snapshot.is_none();
    let machine = snapshot.as_ref().and_then(Option::as_ref);
    let state = ui.library.read();
    let selected = state.selected_model;
    let active = ui.engine.read().as_ref().map(|engine| engine.model_id);
    let settings = state.settings;
    let context = settings.context;
    let engine_path = state
        .engine_path
        .clone()
        .or_else(|| models::managed_engine(ui.root()).filter(|path| path.is_file()));
    let starting = *ui.starting.read();
    let generating = ui.generating.read().is_some();
    let transfer = ui.transfer.read().clone();
    let blocked = starting || generating;
    let catalog_view = catalog.read().clone();

    let mut pick = move |engine: bool| {
        if *browsing.peek() {
            return;
        }
        browsing.set(true);
        spawn(async move {
            let dialog = file_dialog(if engine {
                language.text(T::ChooseEngine)
            } else {
                language.text(T::ImportLocalModel)
            });
            let dialog = if !engine {
                dialog.add_filter(language.text(T::GgufFilter), &["gguf"])
            } else if cfg!(windows) {
                dialog.add_filter(language.text(T::WindowsFilter), &["exe"])
            } else {
                dialog
            };
            if let Some(file) = dialog.pick_file().await {
                if engine {
                    if ui.change(|state| state.engine_path = Some(file.path().to_owned())) {
                        ui.notice(T::EnginePathSaved);
                    }
                } else {
                    match models::import(file.path().to_owned()) {
                        Ok(model) => {
                            if ui.change(|state| state.add_model(model)) {
                                ui.notice(T::ModelAdded);
                            }
                        }
                        Err(error) => ui.failure(error),
                    }
                }
            }
            browsing.set(false);
        });
    };
    let set = move |change: fn(&mut Settings, String), value: String| {
        ui.change(|state| change(&mut state.settings, value));
    };

    rsx! {
        div { class: "page-scroll",
            div { class: "page",
                div { class: "page-heading",
                    div { h1 { "{language.text(T::Models)}" } p { "{language.text(T::ModelsIntro)}" } }
                    button { class: "button quiet", disabled: blocked || *browsing.read(),
                        onclick: move |_| pick(false), Icon { name: "file" } "{language.text(T::ImportGguf)}"
                    }
                }
                section { class: "panel",
                    div { class: "section-head",
                        div { h2 { "{language.text(T::LocalLibrary)}" } }
                        if active.is_some() {
                            button { class: "button quiet compact", disabled: blocked,
                                onclick: move |_| { ui.engine.set(None); ui.notice(T::ModelStopped); },
                                Icon { name: "stop" } "{language.text(T::StopModel)}"
                            }
                        }
                    }
                    if state.models.is_empty() {
                        p { class: "empty-line", "{language.text(T::LibraryEmpty)}" }
                    }
                    for model in &state.models {
                        {
                            let id = model.id;
                            let on = active == Some(id);
                            rsx! {
                                div { class: if selected == Some(id) { "model-row chosen" } else { "model-row" }, key: "{id}",
                                    button { class: "model-select", disabled: blocked, aria_pressed: selected == Some(id),
                                        onclick: move |_| { ui.change(|state| state.selected_model = Some(id)); },
                                        Icon { name: "layers" }
                                        span { class: "row-text",
                                            strong { "{model.name}" }
                                            if let Some(repo) = &model.repo { small { "{repo}" } }
                                            else { small { "{language.text(T::LocalFile)}" } }
                                        }
                                    }
                                    if on { span { class: "ready-mark", span { class: "status-dot" } "{language.text(T::Ready)}" } }
                                }
                            }
                        }
                    }
                    if selected.is_some() {
                        div { class: "form-actions left",
                            button { class: "button primary", disabled: blocked || transfer.is_some(),
                                onclick: move |_| start(ui), Icon { name: "play" }
                                if starting { "{language.text(T::Starting)}" }
                                else if selected == active { "{language.text(T::RestartModel)}" }
                                else { "{language.text(T::StartModel)}" }
                            }
                            if active.is_some() && selected == active {
                                button { class: "button quiet", onclick: move |_| ui.navigate(Page::Story), "{language.text(T::BackToStory)}" Icon { name: "arrow" } }
                            }
                        }
                        if engine_path.is_none() {
                            p { class: "field-hint", "{language.text(T::FirstRunEngineHint)}" }
                        }
                    }
                }
                if let Some(progress) = transfer.as_ref() {
                    div { class: "panel progress-box", role: "status",
                        div { class: "section-head",
                            div { h2 { "{language.text(T::Downloading)}" } p { "{progress.title}" } }
                            if ui.download_task.read().is_some() {
                                button { class: "button quiet compact", onclick: move |_| {
                                    let running = *ui.download_task.peek();
                                    if let Some(running) = running { running.cancel(); }
                                    ui.download_task.set(None);
                                    ui.transfer.set(None);
                                    ui.notice(T::DownloadPaused);
                                }, "{language.text(T::Pause)}" }
                            }
                        }
                        if progress.total > 0 {
                            progress { aria_label: "{language.text(T::Downloading)}", max: "{progress.total}", value: "{progress.transferred}" }
                            p { class: "field-hint", "{bytes(progress.transferred, language)} / {bytes(progress.total, language)}" }
                        } else {
                            progress { aria_label: "{language.text(T::Downloading)}" }
                        }
                    }
                }
                section { class: "panel",
                    div { class: "section-head",
                        div { h2 { "Hugging Face" } p { "{language.text(T::HuggingFaceIntro)}" } }
                    }
                    form { class: "search-form", onsubmit: move |evt| {
                        evt.prevent_default();
                        let input = query.peek().clone();
                        search(catalog, task, input);
                    },
                        input { aria_label: "{language.text(T::SearchHuggingFace)}", placeholder: "{language.text(T::SearchPlaceholder)}",
                            value: "{query.read()}", oninput: move |evt| query.set(evt.value()) }
                        button { class: "button primary", r#type: "submit", Icon { name: "search" } "{language.text(T::Search)}" }
                    }
                    div { class: "quick-search",
                        for family in ["Qwen", "Gemma", "Llama", "Mistral"] {
                            button { class: "chip", onclick: move |_| {
                                query.set(family.to_owned());
                                search(catalog, task, family.to_owned());
                            }, "{family}" }
                        }
                    }
                    {hardware_panel(language, machine, checking_hardware, move |_| {
                        hardware.clear();
                        hardware.restart();
                    })}
                    match catalog_view {
                        Catalog::Empty => rsx! {},
                        Catalog::Loading => rsx! { p { class: "empty-line", role: "status", "{language.text(T::LoadingCatalog)}" } },
                        Catalog::Failed(message) => rsx! { p { class: "empty-line", role: "alert", "{message.render(language)}" } },
                        Catalog::Repos(repos) => rsx! {
                            div { class: "catalog-results",
                                if repos.is_empty() { p { class: "empty-line", "{language.text(T::NoResults)}" } }
                                for repo in repos {
                                    button { class: "catalog-repo", key: "{repo.id}", onclick: {
                                        let id = repo.id.clone();
                                        move |_| search(catalog, task, id.clone())
                                    },
                                        Icon { name: "layers" }
                                        span { class: "row-text", strong { "{repo.id}" }
                                            small { "{T::Downloads.with([repo.downloads]).render(language)}" }
                                            {model_fit(language, machine, MemoryEstimate::new(repo.q4_size(), repo.parameters(), context), context, true)}
                                        }
                                        Icon { name: "chevron" }
                                    }
                                }
                            }
                        },
                        Catalog::Files(repo, variants) => rsx! {
                            div { class: "catalog-results",
                                div { class: "section-head catalog-title",
                                    h3 { "{repo}" }
                                    button { class: "button quiet compact", onclick: move |_| search(catalog, task, query.peek().clone()), "{language.text(T::RefreshSearch)}" }
                                }
                                if variants.is_empty() { p { class: "empty-line", "{language.text(T::NoGgufFiles)}" } }
                                for quant in variants {
                                    div { class: "file-row", key: "{quant.name}",
                                        Icon { name: "file" }
                                        span { class: "row-text",
                                            strong { "{quant.name}" }
                                            if let Some(size) = quant.size { small { "{bytes(size, language)}" } }
                                            {model_fit(language, machine, MemoryEstimate::new(quant.size, quant.parameters, context), context, false)}
                                        }
                                        button { class: "button quiet compact", disabled: starting || transfer.is_some(),
                                            onclick: { let file = quant.clone(); move |_| download(ui, file.clone()) },
                                            Icon { name: "download" } "{language.text(T::Download)}"
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
                details { class: "panel extra engine-settings",
                    summary { "{language.text(T::EngineSettings)}" }
                    div { class: "settings-grid",
                        label { "{language.text(T::Device)}"
                            select { disabled: blocked,
                                onchange: move |evt| set(|s, value| s.backend = match value.as_str() {
                                    "vulkan" => Backend::Vulkan, "metal" => Backend::Metal, _ => Backend::Cpu
                                }, evt.value()),
                                option { value: "cpu", selected: settings.backend == Backend::Cpu, "{language.text(T::Cpu)}" }
                                if cfg!(windows) { option { value: "vulkan", selected: settings.backend == Backend::Vulkan, "{language.text(T::Vulkan)}" } }
                                if cfg!(target_os = "macos") { option { value: "metal", selected: settings.backend == Backend::Metal, "{language.text(T::Metal)}" } }
                            }
                        }
                        label { "{language.text(T::ContextTokens)}"
                            select { disabled: blocked, onchange: move |evt| set(|s, v| { if let Ok(n) = v.parse() { s.context = n; } }, evt.value()),
                                for value in [2048, 4096, 8192, 12288, 16384, 32768] {
                                    option { value: "{value}", selected: value == settings.context, "{value}" }
                                }
                            }
                        }
                        label { "{language.text(T::ReplyLimit)}"
                            select { disabled: blocked, onchange: move |evt| set(|s, v| { if let Ok(n) = v.parse() { s.answer_tokens = n; } }, evt.value()),
                                for value in [200, 400, 600, 800, 1024, 1536] {
                                    option { value: "{value}", selected: value == settings.answer_tokens, "{value}" }
                                }
                            }
                        }
                        label { "{language.text(T::Temperature)}"
                            select { disabled: blocked, onchange: move |evt| set(|s, v| { if let Ok(n) = v.parse() { s.temperature = n; } }, evt.value()),
                                for value in [0.3_f32, 0.5, 0.7, 0.85, 1.0, 1.2] {
                                    option { value: "{value}", selected: value == settings.temperature, "{value}" }
                                }
                            }
                        }
                        if settings.backend != Backend::Cpu {
                            label { "{language.text(T::GpuLayers)}"
                                select { disabled: blocked, onchange: move |evt| set(|s, v| { if let Ok(n) = v.parse() { s.layers = n; } }, evt.value()),
                                    for value in [8, 16, 24, 32, 48, 64, 99] {
                                        option { value: "{value}", selected: value == settings.layers,
                                            if value == 99 { "{language.text(T::AllLayers)}" } else { "{value}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    p { class: "field-hint", "{language.text(T::RestartHint)}" }
                    div { class: "section-head engine-path",
                        div { strong { "KoboldCpp" }
                            if let Some(path) = &engine_path { p { title: "{path.display()}", "{path.display()}" } }
                            else { p { "{language.text(T::EngineInstallHint)}" } }
                        }
                        button { class: "button quiet compact", disabled: blocked || *browsing.read(),
                            onclick: move |_| pick(true), "{language.text(T::ChooseFile)}"
                        }
                    }
                }
            }
        }
    }
}
