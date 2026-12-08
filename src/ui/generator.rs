use dioxus::{core::spawn_forever, prelude::*};

use super::{Generation, GenerationKind, Icon, Page, Ui};
use crate::{
    draft::{Kind, Preview},
    i18n::Key as T,
};

#[derive(Clone, Default)]
pub struct Guide {
    open: bool,
    idea: String,
    preview: Option<Preview>,
}

impl Kind {
    fn title(self) -> T {
        match self {
            Self::Character => T::GenerateCharacter,
            Self::Scene => T::GenerateScene,
        }
    }

    pub(super) fn progress(self) -> T {
        match self {
            Self::Character => T::CharacterGenerating,
            Self::Scene => T::SceneGenerating,
        }
    }

    fn panel_id(self) -> &'static str {
        match self {
            Self::Character => "character-guide",
            Self::Scene => "scene-guide",
        }
    }

    fn guide(self, ui: Ui) -> Signal<Guide> {
        match self {
            Self::Character => ui.character_guide,
            Self::Scene => ui.scene_guide,
        }
    }
}

fn generate(mut ui: Ui, kind: Kind) {
    if ui.generating.peek().is_some() {
        return;
    }
    let mut guide = kind.guide(ui);
    let idea = guide.peek().idea.trim().to_owned();
    let scene = ui.editor_draft.peek();
    if (kind == Kind::Scene && idea.is_empty())
        || (kind == Kind::Character && !scene.can_add_generated_character())
    {
        return;
    }
    let Some(endpoint) = ui.selected_endpoint() else {
        ui.navigate(Page::Models);
        return;
    };
    let id = scene.id;
    let messages = kind.prompt(&scene, &idea, ui.library.peek().language);
    drop(scene);
    ui.clear_feedback();
    let task = spawn_forever(async move {
        let result = endpoint.draft(kind, messages).await;
        ui.generating.set(None);
        if ui.editor_draft.peek().id != id {
            return;
        }
        match result {
            Ok(draft) => guide.write().preview = Some(draft),
            Err(error) => ui.failure(error),
        }
    });
    ui.generating.set(Some(Generation {
        task,
        kind: GenerationKind::Draft(kind),
    }));
}

#[component]
pub(super) fn Toggle(kind: Kind) -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let mut guide = kind.guide(ui);
    rsx! {
        button { r#type: "button", class: "button quiet",
            aria_expanded: guide.read().open, aria_controls: kind.panel_id(),
            onclick: move |_| { let mut guide = guide.write(); guide.open = !guide.open; },
            Icon { name: "spark" } "{language.text(kind.title())}"
        }
    }
}

#[component]
pub(super) fn Panel(kind: Kind) -> Element {
    let ui = use_context::<Ui>();
    let mut state = kind.guide(ui);
    let guide = state.read().clone();
    if !guide.open {
        return rsx! {};
    }
    let language = ui.language();
    let generation = *ui.generating.read();
    let busy = generation.is_some();
    let drafting =
        generation.is_some_and(|generation| generation.kind == GenerationKind::Draft(kind));
    let ready = ui.ready(ui.library.read().selected_model);
    let has_room = kind == Kind::Scene || ui.editor_draft.read().can_add_generated_character();
    let can_generate =
        has_room && !busy && (kind == Kind::Character || !guide.idea.trim().is_empty());
    let (hint, idea_label, example, preview_title, accept) = match kind {
        Kind::Character => (
            T::CharacterGuideHint,
            T::CharacterIdea,
            T::CharacterIdeaExample,
            T::CharacterPreview,
            T::CharacterAccept,
        ),
        Kind::Scene => (
            T::SceneGuideHint,
            T::SceneIdea,
            T::SceneIdeaExample,
            T::ScenePreview,
            T::SceneAccept,
        ),
    };
    rsx! {
        section { id: kind.panel_id(), class: "draft-generator", aria_label: language.text(kind.title()),
            p { class: "field-hint", "{language.text(hint)}" }
            label { "{language.text(idea_label)}"
                textarea { rows: "2", maxlength: "600", value: "{guide.idea}",
                    placeholder: language.text(example), disabled: drafting,
                    oninput: move |event| state.write().idea = event.value()
                }
            }
            if !has_room {
                p { class: "field-hint", "{language.text(T::CharacterLimit)}" }
            }
            if drafting {
                div { class: "generator-actions",
                    p { role: "status", "{language.text(kind.progress())}" }
                    button { r#type: "button", class: "button quiet compact",
                        disabled: *ui.stopping.read(), onclick: move |_| ui.stop(), "{language.text(T::Stop)}"
                    }
                }
            } else if !ready {
                button { r#type: "button", class: "button quiet generator-button",
                    onclick: move |_| ui.navigate(Page::Models), "{language.text(T::ConnectModel)}"
                }
            } else {
                button { r#type: "button", class: "button quiet generator-button", disabled: !can_generate,
                    onclick: move |_| generate(ui, kind), Icon { name: "spark" }
                    if guide.preview.is_some() { "{language.text(T::CharacterRetry)}" }
                    else { "{language.text(kind.title())}" }
                }
            }
            if let Some(preview) = guide.preview {
                article { class: "draft-preview", aria_label: language.text(preview_title),
                    h3 { "{language.text(preview_title)}" }
                    match &preview {
                        Preview::Character(character) => rsx! {
                            strong { "{character.name}" }
                            p { "{character.description}" }
                            if !character.personality.is_empty() { p { "{character.personality}" } }
                            if !character.greeting.is_empty() { blockquote { "{character.greeting}" } }
                        },
                        Preview::Scene(scene) => rsx! {
                            strong { "{scene.title}" }
                            p { "{scene.setting}" }
                            blockquote { "{scene.opening}" }
                        },
                    }
                    button { r#type: "button", class: "button primary", disabled: busy || !has_room,
                        onclick: move |_| {
                            let mut draft = ui.editor_draft;
                            match preview.clone() {
                                Preview::Character(character) => {
                                    if !draft.write().add_generated_character(character) { return; }
                                }
                                Preview::Scene(scene) => scene.apply(&mut draft.write()),
                            }
                            state.set(Guide::default());
                        }, Icon { name: "check" } "{language.text(accept)}"
                    }
                }
            }
        }
    }
}
