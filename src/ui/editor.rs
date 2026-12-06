use dioxus::prelude::*;

use super::{Avatar, Icon, Page, Ui, file_dialog, generator};
use crate::{cards, draft::Kind, i18n::Key as T, story::Character};

#[component]
pub fn Editor() -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let mut draft = ui.editor_draft;
    let mut scene = draft.read().clone();
    let changed = {
        let library = ui.library.read();
        let saved = library.scene();
        scene.messages.clone_from(&saved.messages);
        scene != *saved
    };
    let busy = ui
        .reply
        .read()
        .as_ref()
        .is_some_and(|reply| reply.scene == scene.id);
    let mut importing = use_signal(|| false);

    let mut import = move |slot: Option<usize>| {
        if *importing.peek() {
            return;
        }
        importing.set(true);
        let scene_id = draft.peek().id;
        spawn(async move {
            let chosen = file_dialog(language.text(T::ImportCard))
                .add_filter(language.text(T::CardFilter), &["png", "json"])
                .pick_file()
                .await;
            if let Some(file) = chosen
                && draft.peek().id == scene_id
            {
                match cards::import(file.path(), ui.root()) {
                    Ok(card) => {
                        let mut scene = draft.write();
                        match slot.filter(|index| *index < scene.cast_size) {
                            Some(index) => scene.cast[index] = card,
                            None if scene.cast_size < 12 => {
                                let index = scene.cast_size;
                                scene.cast_size += 1;
                                if index == scene.cast.len() {
                                    scene.cast.push(card);
                                } else {
                                    scene.cast[index] = card;
                                }
                            }
                            None => ui.error(T::CardSlotFull),
                        }
                    }
                    Err(error) => ui.failure(error),
                }
            }
            importing.set(false);
        });
    };

    rsx! {
        div { class: "page-scroll",
            form { class: "page editor", onsubmit: move |evt| {
                evt.prevent_default();
                if busy { return; }
                let mut scene = draft.peek().clone();
                scene.title = scene.title.trim().to_owned();
                if scene.title.is_empty() { scene.title = language.text(T::NewStory).into(); }
                scene.player = scene.player.trim().to_owned();
                if scene.player.is_empty() { scene.player = language.text(T::You).into(); }
                if ui.change(|library| {
                    scene.messages = library.scene().messages.clone();
                    *library.scene_mut() = scene.clone();
                }) {
                    draft.set(scene);
                    ui.notice(T::ScenarioSaved);
                }
            },
                div { class: "page-heading",
                    div { h1 { "{language.text(T::Scenario)}" } p { "{language.text(T::ScenarioIntro)}" } }
                    button { class: "button primary", r#type: "submit", disabled: !changed || busy,
                        Icon { name: "check" } "{language.text(T::Save)}"
                    }
                }
                section { class: "panel form-panel",
                    div { class: "section-head editor-section-head",
                        h2 { "{language.text(T::Scene)}" }
                        generator::Toggle { kind: Kind::Scene }
                    }
                    generator::Panel { kind: Kind::Scene }
                    label { "{language.text(T::StoryTitle)}"
                        input { value: "{scene.title}", maxlength: "100", placeholder: "{language.text(T::StoryTitle)}",
                            oninput: move |evt| draft.write().title = evt.value() }
                    }
                    label { "{language.text(T::ScenarioDescription)}"
                        textarea { rows: "5", value: "{scene.setting}", maxlength: "24000",
                            placeholder: "{language.text(T::ScenarioPlaceholder)}",
                            oninput: move |evt| draft.write().setting = evt.value() }
                    }
                    label { "{language.text(T::OpeningField)}"
                        textarea { rows: "4", value: "{scene.opening}", maxlength: "16000",
                            placeholder: "{language.text(T::OpeningPlaceholder)}",
                            oninput: move |evt| draft.write().opening = evt.value() }
                    }
                }
                section { class: "panel form-panel",
                    h2 { "{language.text(T::YourRole)}" }
                    label { "{language.text(T::Name)}"
                        input { value: "{scene.player}", maxlength: "80", oninput: move |evt| draft.write().player = evt.value() }
                    }
                    label { "{language.text(T::Description)}"
                        textarea { rows: "3", value: "{scene.player_description}", maxlength: "12000",
                            placeholder: "{language.text(T::RolePlaceholder)}",
                            oninput: move |evt| draft.write().player_description = evt.value() }
                    }
                }
                section { class: "panel form-panel",
                    div { class: "section-head editor-section-head",
                        div { h2 { "{language.text(T::Characters)}" } p { "{language.text(T::CastIntro)}" } }
                        div { class: "cast-actions",
                            generator::Toggle { kind: Kind::Character }
                            button { r#type: "button", class: "button quiet",
                                disabled: *importing.read() || scene.cast_size >= 12,
                                onclick: move |_| import(None), Icon { name: "file" } "{language.text(T::ImportPngJson)}"
                            }
                        }
                    }
                    generator::Panel { kind: Kind::Character }
                    label { class: "inline-field",
                        span { "{language.text(T::CharacterCount)}" }
                        select {
                            value: "{scene.cast_size}",
                            disabled: *importing.read(),
                            onchange: move |evt| {
                                if let Ok(count) = evt.value().parse::<usize>() {
                                    let mut scene = draft.write();
                                    scene.cast_size = count.min(12);
                                    if scene.cast.len() < scene.cast_size {
                                        let size = scene.cast_size;
                                        scene.cast.resize_with(size, Character::default);
                                    }
                                }
                            },
                            for value in 0..=12 { option { value: "{value}", selected: value == scene.cast_size, "{value}" } }
                        }
                    }
                    for (index, character) in scene.active_cast().iter().enumerate() {
                        div { class: "character", key: "{index}",
                            div { class: "section-head editor-section-head",
                                div { class: "character-title",
                                    Avatar { portrait: character.portrait, name: character.name.clone() }
                                    h3 { "{T::CharacterNumber.with([index + 1]).render(language)}" }
                                }
                                div { class: "cast-actions",
                                    button { r#type: "button", class: "button quiet compact", disabled: *importing.read(),
                                        onclick: move |_| import(Some(index)), "{language.text(T::FromCard)}"
                                    }
                                    button { r#type: "button", class: "button quiet compact remove-character", disabled: *importing.read(),
                                        aria_label: T::RemoveCharacterNamed.with([if character.name.trim().is_empty() {
                                            T::CharacterNumber.with([index + 1]).render(language)
                                        } else { character.name.clone() }]).render(language),
                                        onclick: move |_| { draft.write().remove_character(index); },
                                        Icon { name: "trash" } "{language.text(T::RemoveCharacter)}"
                                    }
                                }
                            }
                            label { "{language.text(T::Name)}"
                                input { value: "{character.name}", maxlength: "100",
                                    oninput: move |evt| draft.write().cast[index].name = evt.value() }
                            }
                            label { "{language.text(T::CharacterDescription)}"
                                textarea { rows: "4", value: "{character.description}", maxlength: "20000",
                                    placeholder: "{language.text(T::CharacterPlaceholder)}",
                                    oninput: move |evt| draft.write().cast[index].description = evt.value() }
                            }
                            details { class: "extra",
                                summary { "{language.text(T::CharacterDetails)}" }
                                label { "{language.text(T::PersonalityTraits)}"
                                    textarea { rows: "2", value: "{character.personality}", maxlength: "12000",
                                        oninput: move |evt| draft.write().cast[index].personality = evt.value() }
                                }
                                label { "{language.text(T::CharacterSituation)}"
                                    textarea { rows: "2", value: "{character.scenario}", maxlength: "12000",
                                        oninput: move |evt| draft.write().cast[index].scenario = evt.value() }
                                }
                                label { "{language.text(T::FirstLine)}"
                                    textarea { rows: "3", value: "{character.greeting}", maxlength: "16000",
                                        oninput: move |evt| draft.write().cast[index].greeting = evt.value() }
                                }
                                label { "{language.text(T::DialogueExamples)}"
                                    textarea { rows: "2", value: "{character.examples}", maxlength: "16000",
                                        oninput: move |evt| draft.write().cast[index].examples = evt.value() }
                                }
                                label { "{language.text(T::CardInstructions)}"
                                    textarea { rows: "2", value: "{character.instructions}", maxlength: "12000",
                                        oninput: move |evt| draft.write().cast[index].instructions = evt.value() }
                                }
                                label { "{language.text(T::PostHistoryInstructions)}"
                                    textarea { rows: "2", value: "{character.after_history}", maxlength: "12000",
                                        oninput: move |evt| draft.write().cast[index].after_history = evt.value() }
                                }
                            }
                        }
                    }
                }
                div { class: "form-actions",
                    button { class: "button quiet", r#type: "button", onclick: move |_| ui.navigate(Page::Story), "{language.text(T::BackToStory)}" }
                    button { class: "button primary", r#type: "submit", disabled: !changed || busy, "{language.text(T::Save)}" }
                }
            }
        }
    }
}
