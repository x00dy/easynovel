use std::rc::Rc;

use dioxus::{core::spawn_forever, prelude::*};

use super::{Generation, GenerationKind, Icon, Page, Ui};
use crate::{
    i18n::{Key as T, Language},
    story::{Message, Scene},
    translate,
};

#[derive(Clone, Default)]
pub(super) struct Guide {
    open: bool,
    include_dialogue: bool,
    progress: Option<(usize, usize)>,
    preview: Option<Rc<Preview>>,
}

#[derive(PartialEq)]
struct Preview {
    source: Scene,
    translated: Scene,
    target: Language,
    include_dialogue: bool,
}

pub(super) struct HistoryEdit {
    original: Vec<Message>,
    translated: Vec<Message>,
}

impl HistoryEdit {
    fn merge(&self, saved: &[Message]) -> Option<Vec<Message>> {
        let new = saved.strip_prefix(self.original.as_slice())?;
        Some(self.translated.iter().chain(new).cloned().collect())
    }
}

pub(super) fn editor_history(ui: Ui, saved: &[Message]) -> Vec<Message> {
    ui.translated_history
        .read()
        .as_ref()
        .and_then(|history| history.merge(saved))
        .unwrap_or_else(|| saved.to_vec())
}

fn snapshot(ui: Ui, include_dialogue: bool) -> Scene {
    let mut scene = ui.editor_draft.read().clone();
    scene.messages = if include_dialogue {
        editor_history(ui, &ui.library.read().scene().messages)
    } else {
        Vec::new()
    };
    scene
}

fn start(mut ui: Ui, target: Language) {
    if ui.generating.peek().is_some() {
        return;
    }
    let Some(endpoint) = ui.selected_endpoint() else {
        ui.navigate(Page::Models);
        return;
    };
    let include_dialogue = ui.translation_guide.peek().include_dialogue;
    let source = snapshot(ui, include_dialogue);
    {
        let mut guide = ui.translation_guide.write();
        guide.preview = None;
        guide.progress = None;
    }
    ui.clear_feedback();
    let task = spawn_forever(async move {
        let result = translate::scene(
            &endpoint,
            source.clone(),
            target,
            include_dialogue,
            |done, total| {
                ui.translation_guide.write().progress = Some((done, total));
            },
        )
        .await;
        ui.generating.set(None);
        if ui.editor_draft.peek().id != source.id {
            return;
        }
        match result {
            Ok(translated) => {
                ui.translation_guide.write().preview = Some(Rc::new(Preview {
                    source,
                    translated,
                    target,
                    include_dialogue,
                }))
            }
            Err(error) => ui.failure(error),
        }
    });
    ui.generating.set(Some(Generation {
        task,
        kind: GenerationKind::Translation,
    }));
}

fn apply(mut ui: Ui, preview: &Preview) {
    if ui.generating.peek().is_some() {
        return;
    }
    if snapshot(ui, preview.include_dialogue) != preview.source {
        ui.error(T::TranslationStale);
        return;
    }
    let mut translated = preview.translated.clone();
    if preview.include_dialogue {
        let original = ui.library.peek().scene().messages.clone();
        ui.translated_history.set(Some(HistoryEdit {
            original,
            translated: std::mem::take(&mut translated.messages),
        }));
    }
    ui.editor_draft.set(translated);
    ui.translation_guide.set(Guide::default());
    ui.notice(T::TranslationApplied);
}

#[component]
pub(super) fn Toggle() -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let open = ui.translation_guide.read().open;
    rsx! {
        button { r#type: "button", class: "button quiet", aria_expanded: open, aria_controls: "translation-guide",
            onclick: move |_| ui.translation_guide.write().open = !open,
            Icon { name: "translate" } "{language.text(T::Translate)}"
        }
    }
}

#[component]
pub(super) fn Panel() -> Element {
    let mut ui = use_context::<Ui>();
    let guide = ui.translation_guide.read().clone();
    if !guide.open {
        return rsx! {};
    }
    let language = ui.language();
    let generation = *ui.generating.read();
    let translating =
        generation.is_some_and(|generation| generation.kind == GenerationKind::Translation);
    let ready = ui.ready(ui.library.read().selected_model);
    let has_dialogue = !ui.library.read().scene().messages.is_empty();
    rsx! {
        section { id: "translation-guide", class: "draft-generator", aria_label: language.text(T::Translate),
            p { class: "field-hint", "{language.text(T::TranslationHint)}" }
            if translating {
                div { class: "generator-actions",
                    p { role: "status",
                        if let Some((done, total)) = guide.progress {
                            "{T::TranslationProgress.with([done, total]).render(language)}"
                        } else { "{language.text(T::TranslatingScenario)}" }
                    }
                    button { r#type: "button", class: "button quiet compact",
                        disabled: *ui.stopping.read(), onclick: move |_| ui.stop(), "{language.text(T::Stop)}" }
                }
            } else if !ready {
                button { r#type: "button", class: "button quiet generator-button",
                    onclick: move |_| ui.navigate(Page::Models), "{language.text(T::ConnectModel)}" }
            } else {
                if has_dialogue {
                    label { class: "inline-field",
                        input { r#type: "checkbox", checked: guide.include_dialogue, disabled: generation.is_some(),
                            onchange: move |event| ui.translation_guide.write().include_dialogue = event.checked() }
                        "{language.text(T::TranslateDialogue)}"
                    }
                }
                div { class: "translation-languages", role: "group", aria_label: language.text(T::TranslationLanguage),
                    for target in Language::ALL {
                        button { key: "{target.tag()}", r#type: "button", class: "button quiet compact", lang: target.tag(),
                            disabled: generation.is_some(), onclick: move |_| start(ui, target), "{target.name()}" }
                    }
                }
            }
            if let Some(preview) = guide.preview {
                PreviewPanel { preview, busy: generation.is_some() }
            }
        }
    }
}

#[component]
fn PreviewPanel(preview: Rc<Preview>, busy: bool) -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let stale = snapshot(ui, preview.include_dialogue) != preview.source;
    let text = &preview.translated;
    rsx! {
        article { class: "draft-preview", aria_label: language.text(T::TranslationPreview),
            h3 { "{language.text(T::TranslationPreview)} · {preview.target.name()}" }
            div { class: "translation-preview-text", lang: preview.target.tag(),
                strong { "{text.title}" }
                if !text.setting.trim().is_empty() { p { "{text.setting}" } }
                if !text.opening.trim().is_empty() { blockquote { "{text.opening}" } }
                if !text.player_description.trim().is_empty() {
                    div { strong { "{text.player}" } p { "{text.player_description}" } }
                }
                for (index, character) in text.active_cast().iter().enumerate() {
                    if !character.description.trim().is_empty() {
                        div { key: "{index}", strong { "{character.name}" } p { "{character.description}" } }
                    }
                }
            }
            if preview.include_dialogue {
                details {
                    summary { "{language.text(T::TranslateDialogue)}" }
                    div { class: "translation-preview-text", lang: preview.target.tag(),
                        for (index, message) in text.messages.iter().enumerate() {
                            if message.role != crate::story::Role::System {
                                p { key: "{index}", "{message.content}" }
                            }
                        }
                    }
                }
            }
            if stale { p { class: "field-hint", "{language.text(T::TranslationStale)}" } }
            button { r#type: "button", class: "button primary", disabled: busy || stale,
                onclick: move |_| apply(ui, &preview), Icon { name: "check" } "{language.text(T::ApplyTranslation)}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::Role;

    #[test]
    fn preserves_new_turns_when_applying_an_older_translation() {
        let source = Message::new(Role::User, "Hallo!");
        let translated = Message::new(Role::User, "Hello!");
        let reply = Message::new(Role::Assistant, "Wie geht's?");
        let edit = HistoryEdit {
            original: vec![source.clone()],
            translated: vec![translated.clone()],
        };
        assert!(
            edit.merge(&[source, reply.clone()])
                .is_some_and(|messages| messages == [translated, reply])
        );
        assert!(
            edit.merge(&[Message::new(Role::User, "Different turn")])
                .is_none()
        );
    }
}
