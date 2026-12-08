mod appearance;
mod compatibility;
mod editor;
mod generator;
mod launch;
mod library;
mod setup;
mod translation;

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::LazyLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use dioxus::{
    core::{Task, spawn_forever},
    prelude::*,
};
use uuid::Uuid;

use crate::{
    ROOT, STARTUP_ERROR, cards,
    draft::Kind as DraftKind,
    engine::{Endpoint, Engine},
    i18n::{Key as T, Language, Text},
    models::Progress,
    story::{Library, Message, Role, Scene},
};

static FOREST: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!("../static/forest.png"))
    )
});

static LOGO: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!("../static/logo.png"))
    )
});

fn file_dialog(title: &str) -> rfd::AsyncFileDialog {
    let window = dioxus::desktop::window();
    rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_parent(window.window.as_ref())
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Story,
    Scene,
    Models,
}

impl Page {
    fn label(self) -> T {
        match self {
            Self::Story => T::Story,
            Self::Scene => T::Scenario,
            Self::Models => T::Models,
        }
    }
}

#[derive(Clone)]
struct Reply {
    scene: Uuid,
    text: String,
}

#[derive(Clone, Copy)]
struct Generation {
    task: Task,
    kind: GenerationKind,
}

#[derive(Clone, Copy, PartialEq)]
enum GenerationKind {
    Reply,
    Draft(DraftKind),
    Translation,
}

impl GenerationKind {
    fn editor_status(self) -> Option<T> {
        match self {
            Self::Reply => None,
            Self::Draft(kind) => Some(kind.progress()),
            Self::Translation => Some(T::TranslatingScenario),
        }
    }
}

#[derive(Clone, Copy)]
struct Ui {
    library: Signal<Library>,
    page: Signal<Page>,
    animate_page: Signal<bool>,
    setup: Signal<Option<setup::Step>>,
    editor_draft: Signal<Scene>,
    character_guide: Signal<generator::Guide>,
    scene_guide: Signal<generator::Guide>,
    translation_guide: Signal<translation::Guide>,
    translated_history: Signal<Option<translation::HistoryEdit>>,
    issue: Signal<Option<Text>>,
    info: Signal<Option<Text>>,
    compose: Signal<String>,
    engine: Signal<Option<Engine>>,
    starting: Signal<bool>,
    reply: Signal<Option<Reply>>,
    generating: Signal<Option<Generation>>,
    stopping: Signal<bool>,
    transfer: Signal<Option<Progress>>,
    download_task: Signal<Option<Task>>,
}

impl Ui {
    fn root(self) -> &'static PathBuf {
        ROOT.get().expect("app data directory")
    }

    fn language(self) -> Language {
        self.library.read().language
    }

    fn change(mut self, change: impl FnOnce(&mut Library)) -> bool {
        let mut updated = self.library.peek().clone();
        change(&mut updated);
        match updated.save(self.root()) {
            Ok(()) => {
                self.library.set(updated);
                true
            }
            Err(error) => {
                self.error(T::SaveFailed.with([format!("{error:#}")]));
                false
            }
        }
    }

    fn navigate(mut self, page: Page) {
        self.clear_feedback();
        if page == Page::Models && self.setup.peek().is_some() {
            self.setup.set(Some(setup::Step::Model));
            return;
        }
        if *self.page.peek() != page {
            self.animate_page.set(true);
        }
        self.page.set(page);
    }

    fn clear_feedback(mut self) {
        self.issue.set(None);
        self.info.set(None);
    }

    fn error(mut self, message: impl Into<Text>) {
        self.info.set(None);
        self.issue.set(Some(message.into()));
    }

    fn failure(self, error: anyhow::Error) {
        self.error(Text::from_error(&error));
    }

    fn notice(mut self, message: T) {
        self.issue.set(None);
        self.info.set(Some(message.into()));
    }

    fn choose_scene(mut self, id: Uuid) {
        if self.library.peek().current_scene == id {
            self.navigate(Page::Story);
            return;
        }
        if self.change(|library| library.current_scene = id) {
            self.load_editor();
            self.compose.set(String::new());
            self.navigate(Page::Story);
        }
    }

    fn new_scene(mut self) {
        let scene = Scene::new(self.library.peek().language);
        if self.change(|library| {
            library.current_scene = scene.id;
            library.scenes.insert(0, scene);
        }) {
            self.load_editor();
            self.compose.set(String::new());
            self.navigate(Page::Scene);
        }
    }

    fn load_editor(mut self) {
        if self
            .generating
            .peek()
            .is_some_and(|generation| generation.kind != GenerationKind::Reply)
        {
            self.stop();
        }
        self.editor_draft.set(self.library.peek().scene().clone());
        self.character_guide.set(generator::Guide::default());
        self.scene_guide.set(generator::Guide::default());
        self.translation_guide.set(translation::Guide::default());
        self.translated_history.set(None);
    }

    fn ready(self, model: Option<Uuid>) -> bool {
        self.engine
            .read()
            .as_ref()
            .is_some_and(|engine| Some(engine.model_id) == model)
    }

    fn selected_endpoint(self) -> Option<Endpoint> {
        let selected = self.library.peek().selected_model;
        self.engine
            .peek()
            .as_ref()
            .filter(|engine| Some(engine.model_id) == selected)
            .map(|engine| engine.endpoint.clone())
    }

    fn send(mut self) {
        if self.generating.peek().is_some() {
            return;
        }
        let content = self.compose.peek().trim().to_owned();
        let retry = content.is_empty();
        if retry
            && !self
                .library
                .peek()
                .scene()
                .messages
                .last()
                .is_some_and(|m| m.role == Role::User)
        {
            return;
        }
        let Some(endpoint) = self.selected_endpoint() else {
            self.navigate(Page::Models);
            return;
        };
        self.clear_feedback();
        let scene = self.library.peek().current_scene;
        if !retry
            && !self.change(|library| {
                library
                    .scene_mut()
                    .messages
                    .push(Message::new(Role::User, content))
            })
        {
            return;
        }
        self.compose.set(String::new());
        self.reply.set(Some(Reply {
            scene,
            text: String::new(),
        }));
        let prompt = self.library.peek().scene().prompt();
        let task = spawn_forever(async move {
            let result = endpoint
                .generate(prompt, |chunk| {
                    if let Some(reply) = self.reply.write().as_mut() {
                        reply.text.push_str(chunk);
                    }
                })
                .await;
            let empty = self
                .reply
                .peek()
                .as_ref()
                .is_some_and(|reply| reply.text.trim().is_empty());
            self.finish_reply();
            match result {
                Err(error) => self.failure(error),
                Ok(()) if empty => self.error(T::EmptyReply),
                Ok(()) => {}
            }
        });
        self.generating.set(Some(Generation {
            task,
            kind: GenerationKind::Reply,
        }));
    }

    fn finish_reply(mut self) {
        let reply = self.reply.peek().clone();
        if let Some(reply) = reply.filter(|reply| !reply.text.trim().is_empty()) {
            self.change(|library| {
                if let Some(scene) = library
                    .scenes
                    .iter_mut()
                    .find(|scene| scene.id == reply.scene)
                {
                    scene
                        .messages
                        .push(Message::new(Role::Assistant, reply.text));
                }
            });
        }
        self.reply.set(None);
        self.generating.set(None);
    }

    fn stop(mut self) {
        if *self.stopping.peek() || self.generating.peek().is_none() {
            return;
        }
        self.stopping.set(true);
        let generation = *self.generating.peek();
        if let Some(generation) = generation {
            generation.task.cancel();
        }
        let endpoint = self
            .engine
            .peek()
            .as_ref()
            .map(|engine| engine.endpoint.clone());
        spawn_forever(async move {
            if let Some(endpoint) = endpoint
                && endpoint.abort().await.is_err()
            {
                self.engine.set(None);
                self.error(T::EngineConnectionLost);
            }
            self.finish_reply();
            self.stopping.set(false);
        });
    }
}

#[component]
pub fn App() -> Element {
    let loaded = use_hook(|| {
        if let Some(error) = STARTUP_ERROR.get() {
            return Err(error.clone());
        }
        Library::load(ROOT.get().expect("prepared APP data")).map_err(|error| format!("{error:#}"))
    });
    match loaded {
        Ok(initial) => rsx! { Workspace { initial } },
        Err(reason) => rsx! {
            main { class: "startup-error",
                h1 { "{Language::English.text(T::StartupFailed)}" }
                p { "{reason}" }
            }
        },
    }
}

#[component]
fn Workspace(initial: Library) -> Element {
    let show_setup = !initial.setup_complete;
    let editor_draft = initial.scene().clone();
    let mut ui = Ui {
        library: use_signal(|| initial),
        page: use_signal(|| Page::Story),
        animate_page: use_signal(|| false),
        setup: use_signal(|| show_setup.then_some(setup::Step::Model)),
        editor_draft: use_signal(|| editor_draft),
        character_guide: use_signal(generator::Guide::default),
        scene_guide: use_signal(generator::Guide::default),
        translation_guide: use_signal(translation::Guide::default),
        translated_history: use_signal(|| None),
        issue: use_signal(|| None),
        info: use_signal(|| None),
        compose: use_signal(String::new),
        engine: use_signal(|| None),
        starting: use_signal(|| false),
        reply: use_signal(|| None),
        generating: use_signal(|| None),
        stopping: use_signal(|| false),
        transfer: use_signal(|| None),
        download_task: use_signal(|| None),
    };
    use_context_provider(|| ui);
    let preferences = use_memo(move || {
        let library = ui.library.read();
        (library.language, library.appearance)
    });
    use_effect(move || {
        let (language, appearance) = preferences();
        let tag = language.tag();
        let theme = appearance.theme.id();
        let contrast = appearance.high_contrast;
        let motion = appearance.motion.id();
        document::eval(&format!(
            "const root = document.documentElement; root.lang = '{tag}'; root.dataset.theme = '{theme}'; root.dataset.contrast = '{contrast}'; root.dataset.motion = '{motion}';"
        ));
    });
    use_future(move || async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if ui.engine.peek().is_none() {
                continue;
            }
            let running = ui.engine.peek().as_ref().is_some_and(Engine::is_running);
            if !running {
                ui.engine.set(None);
                ui.error(T::EngineExited);
            }
        }
    });
    let (language, _) = preferences();
    let step = *ui.setup.read();
    if let Some(step) = step {
        return rsx! { setup::Guide { step } };
    }
    let page = *ui.page.read();
    let page_class = if *ui.animate_page.read() {
        "workspace-page enter-from-right"
    } else {
        "workspace-page"
    };
    let scene = ui.library.read().current_scene;
    let content = match page {
        Page::Story => rsx! { Story { key: "{scene}" } },
        Page::Scene => rsx! { editor::Editor { key: "{scene}" } },
        Page::Models => rsx! { library::Models {} },
    };
    let (title, ready) = {
        let library = ui.library.read();
        (
            library.model().map(|model| model.name.clone()),
            ui.ready(library.selected_model),
        )
    };
    let model_title = if *ui.starting.read() {
        language.text(T::ModelLoading).into()
    } else if ready {
        title.unwrap_or_else(|| language.text(T::ModelReady).into())
    } else {
        language.text(T::NoRunningModel).into()
    };
    rsx! {
        div { class: "shell",
            Sidebar {}
            main { class: "main",
                header { class: "topbar",
                    div { class: "crumb", Icon { name: "chevron" } span { "{language.text(page.label())}" } }
                    div { class: "topbar-controls",
                        button { class: "model-pill", "data-ready": ready, onclick: move |_| ui.navigate(Page::Models),
                            span { class: "status-dot" } span { class: "model-pill-label", "{model_title}" }
                            Icon { name: "chevron" }
                        }
                        LanguageMenu {}
                        appearance::Menu {}
                    }
                }
                Feedback {}
                match page {
                    Page::Story => rsx! {
                        div { class: page_class, "data-page": "story", {content} }
                    },
                    Page::Scene => rsx! {
                        div { class: page_class, "data-page": "scenario", {content} }
                    },
                    Page::Models => rsx! {
                        div { class: page_class, "data-page": "models", {content} }
                    },
                }
            }
        }
    }
}

#[component]
fn LanguageMenu() -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    rsx! {
        select { class: "language-select", aria_label: language.text(T::Language), title: language.text(T::Language),
            value: language.tag(), onchange: move |event| {
                if let Some(chosen) = Language::from_tag(&event.value()) {
                    ui.change(|library| library.language = chosen);
                }
            },
            for option in Language::ALL {
                option { key: "{option.tag()}", lang: option.tag(), value: option.tag(),
                    selected: option == language, "{option.name()}" }
            }
        }
    }
}

#[component]
fn Feedback() -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    rsx! {
        if let Some(issue) = ui.issue.read().as_ref() {
            div { class: "notice error", role: "alert",
                span { "{issue.render(language)}" }
                button { class: "icon-button", aria_label: language.text(T::CloseMessage), onclick: move |_| ui.issue.set(None), Icon { name: "close" } }
            }
        } else if let Some(info) = ui.info.read().as_ref() {
            div { class: "notice", role: "status",
                span { "{info.render(language)}" }
                button { class: "icon-button", aria_label: language.text(T::CloseMessage), onclick: move |_| ui.info.set(None), Icon { name: "close" } }
            }
        }
    }
}

#[component]
fn Sidebar() -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let state = ui.library.read();
    let current_page = *ui.page.read();
    rsx! {
        aside { class: "sidebar",
            div { class: "brand",
                img { class: "brand-logo", src: LOGO.as_str(), alt: "" }
                span { "EasyNovel" }
            }
            nav { aria_label: "{language.text(T::Navigation)}", class: "navigation",
                for (page, icon) in [(Page::Story, "book"), (Page::Scene, "pen"), (Page::Models, "layers")] {
                    button { class: if current_page == page { "nav-button current" } else { "nav-button" },
                        aria_current: if current_page == page { "page" } else { "false" },
                        onclick: move |_| ui.navigate(page),
                        Icon { name: icon } span { "{language.text(page.label())}" }
                    }
                }
            }
            div { class: "story-list",
                div { class: "list-heading",
                    span { "{language.text(T::YourStories)}" }
                    button { class: "icon-button", aria_label: "{language.text(T::NewStory)}", title: "{language.text(T::NewStory)}", onclick: move |_| ui.new_scene(), Icon { name: "plus" } }
                }
                for scene in &state.scenes {
                    {
                        let id = scene.id;
                        let active = id == state.current_scene;
                        rsx! {
                            button { key: "{id}", class: if active { "story-link active" } else { "story-link" },
                                aria_current: if active { "true" } else { "false" },
                                title: "{scene.title}", onclick: move |_| ui.choose_scene(id),
                                span { class: "story-mark" } span { class: "truncate", "{scene.title}" }
                            }
                        }
                    }
                }
            }
            div { class: "sidebar-bottom",
                button { class: "nav-button setup-link",
                    onclick: move |_| {
                        ui.clear_feedback();
                        ui.setup.set(Some(setup::Step::Model));
                    },
                    Icon { name: "guide" } span { "{language.text(T::SetupGuide)}" }
                }
                div { class: "sidebar-foot", Icon { name: "lock" } span { "{language.text(T::StoredLocally)}" } }
            }
        }
    }
}

#[component]
fn Story() -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let scene = ui.library.read().scene().clone();
    let opening = scene.opening_text();
    let current_reply = ui
        .reply
        .read()
        .clone()
        .filter(|reply| reply.scene == scene.id);
    let has_messages = !scene.messages.is_empty();
    let unanswered = scene
        .messages
        .last()
        .is_some_and(|message| message.role == Role::User);
    let is_busy = ui.reply.read().is_some();
    let editor_status = ui
        .generating
        .read()
        .and_then(|generation| generation.kind.editor_status());
    let ready = ui.ready(ui.library.read().selected_model);
    let scroll = use_hook(|| Rc::new(Cell::new(None::<document::Eval>)));
    use_drop({
        let scroll = scroll.clone();
        move || {
            if let Some(controller) = scroll.take() {
                let _ = controller.send(());
            }
        }
    });
    rsx! {
        section { class: "story-screen",
            div { id: "story-scroll", class: "story-scroll",
                "data-story": "{scene.id}",
                "data-replying": if current_reply.is_some() { "true" } else { "false" },
                onmounted: move |_| scroll.set(Some(document::eval(include_str!("../static/story-scroll.js")))),
                div { class: "story-content",
                    if !has_messages {
                        div { class: "hero", style: "background-image:linear-gradient(90deg,#101b1680 0%,#101b161a 70%),url('{FOREST.as_str()}')",
                            h1 { "{scene.title}" }
                            if !scene.setting.trim().is_empty() { p { "{scene.setting}" } }
                            button { class: "button hero-button", onclick: move |_| ui.navigate(Page::Scene),
                                Icon { name: "pen" } "{language.text(T::EditScenario)}"
                            }
                        }
                    } else {
                        div { class: "chapter-head",
                            h1 { "{scene.title}" }
                            button { class: "button quiet", onclick: move |_| ui.navigate(Page::Scene), Icon { name: "pen" } "{language.text(T::Scenario)}" }
                        }
                    }
                    if !has_messages && opening.is_empty() {
                        div { class: "empty-story", "{language.text(T::FirstTurn)}" }
                    }
                    if !opening.is_empty() {
                        article { class: "opening",
                            h2 { "{language.text(T::Opening)}" }
                            p { "{opening}" }
                        }
                    }
                    if !has_messages && !scene.active_cast().is_empty() {
                        div { class: "cast-strip", aria_label: "{language.text(T::SceneCharacters)}",
                            for (index, character) in scene.active_cast().iter().enumerate() {
                                div { class: "cast-pill", key: "{index}",
                                    Avatar { portrait: character.portrait, name: character.name.clone() }
                                    span { if character.name.trim().is_empty() { "{T::CharacterNumber.with([index + 1]).render(language)}" } else { "{character.name}" } }
                                }
                            }
                        }
                    }
                    for (index, message) in scene.messages.iter().enumerate() {
                        article { key: "{index}", class: if message.role == Role::User { "turn user-turn" } else { "turn" },
                            h2 { if message.role == Role::User { "{scene.player}" } else { "{language.text(T::Narrator)}" } }
                            p { "{message.content}" }
                        }
                    }
                    if let Some(reply) = &current_reply {
                        article { class: "turn streaming", aria_busy: "true",
                            h2 { "{language.text(T::Narrator)}" }
                            if reply.text.is_empty() { p { class: "thinking", "{language.text(T::WritingReply)}" } }
                            else { p { "{reply.text}" } }
                        }
                    }
                }
            }
            div { class: "composer-area",
                form { class: "composer", onsubmit: move |evt| { evt.prevent_default(); ui.send(); },
                    textarea {
                        aria_label: "{language.text(T::YourTurn)}", placeholder: "{language.text(T::TurnPrompt)}", rows: "2", maxlength: "24000",
                        value: "{ui.compose.read()}",
                        oninput: move |evt| ui.compose.set(evt.value()),
                        onkeydown: move |evt| {
                            use dioxus::html::{Key, ModifiersInteraction};
                            if evt.key() == Key::Enter && evt.modifiers().ctrl() {
                                evt.prevent_default();
                                ui.send();
                            }
                        },
                    }
                    if is_busy {
                        button { class: "button quiet", r#type: "button", disabled: *ui.stopping.read(),
                            onclick: move |_| ui.stop(), Icon { name: "stop" } "{language.text(T::Stop)}"
                        }
                    } else if let Some(status) = editor_status {
                        button { class: "button quiet", r#type: "button", disabled: true,
                            "{language.text(status)}"
                        }
                    } else if !ready {
                        button { class: "button primary", r#type: "button",
                            onclick: move |_| ui.navigate(Page::Models), "{language.text(T::ConnectModel)}" Icon { name: "arrow" }
                        }
                    } else {
                        button { class: "button primary", r#type: "submit", disabled: ui.compose.read().trim().is_empty() && !unanswered,
                            if unanswered && ui.compose.read().trim().is_empty() { "{language.text(T::RetryReply)}" } else { "{language.text(T::ContinueStory)}" }
                            Icon { name: "arrow" }
                        }
                    }
                }
                div { class: "composer-meta",
                    span { "{T::PlayingAs.with([&scene.player]).render(language)}" }
                    if ready { span { "Ctrl + Enter" } }
                    else { span { "{language.text(T::NeedsLocalModel)}" } }
                }
            }
        }
    }
}

#[component]
fn Avatar(portrait: Option<Uuid>, name: String) -> Element {
    let ui = use_context::<Ui>();
    let image = use_memo(use_reactive!(
        |(portrait,)| portrait.and_then(|id| cards::portrait(ui.root(), id))
    ));
    let letter = name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .collect::<String>();
    rsx! {
        if let Some(src) = image.read().as_ref() {
            img { class: "avatar", alt: "", src: "{src}" }
        } else {
            span { class: "avatar avatar-letter", aria_hidden: "true", "{letter}" }
        }
    }
}

#[component]
fn Icon(name: &'static str) -> Element {
    let d = match name {
        "book" => {
            "M12 6.2C9.5 4.5 6.5 4 3 5v14c3.5-1 6.5-.5 9 1.2 2.5-1.7 5.5-2.2 9-1.2V5c-3.5-1-6.5-.5-9 1.2zm0 0v14"
        }
        "pen" => "m15 5 4 4M4 20l4.9-1.1L20 7.8a2.1 2.1 0 0 0-3-3L5.1 16z",
        "layers" => "m12 3 9 5-9 5-9-5 9-5zm9 9-9 5-9-5m18 4-9 5-9-5",
        "plus" => "M12 5v14M5 12h14",
        "lock" => "M7 10V7a5 5 0 0 1 10 0v3M5 10h14v10H5zM12 14v2",
        "chevron" => "m9 6 6 6-6 6",
        "arrow" => "M4 12h15m-6-6 6 6-6 6",
        "close" => "m6 6 12 12M18 6 6 18",
        "trash" => "M3 6h18M9 6V3h6v3m3 0-1 15H7L6 6m4 4v7m4-7v7",
        "file" => "M13 3H5v18h14V9zm0 0v6h6",
        "search" => "M16 10a6 6 0 1 1-12 0 6 6 0 0 1 12 0zm-2 4 6 6",
        "download" => "M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4",
        "stop" => "M6 6h12v12H6z",
        "play" => "m8 5 12 7-12 7z",
        "check" => "m5 12 4 4L19 6",
        "guide" => {
            "M22 12a10 10 0 1 0-20 0 10 10 0 0 0 20 0zM9 9a3 3 0 1 1 4 2.8c-.8.3-1 1-1 2.2m0 3h.01"
        }
        "theme" => "M12 22a10 10 0 1 1 0-20 10 10 0 0 1 0 20zm0-20v20",
        "translate" => "M3 5h12M9 3v2m4 0c-1 6-4 9-9 12m2-9c1 3 3 5 6 7m1 5 4.5-10L22 20m-7-3h5",
        "spark" => "M12 3c0 5-4 9-9 9 5 0 9 4 9 9 0-5 4-9 9-9-5 0-9-4-9-9z",
        _ => "",
    };
    rsx! {
        svg { class: "icon", view_box: "0 0 24 24", fill: "none", stroke: "currentColor",
            stroke_width: "1.65", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
            path { d }
        }
    }
}
