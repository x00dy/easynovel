use std::io::Read;

use anyhow::{Context, Result, ensure};
use dioxus::prelude::*;

use super::{Avatar, Icon, Page, Ui, file_dialog, generator, setup, translation};
use crate::{
    cards,
    draft::Kind,
    i18n::{Key as T, Text},
    story::{Character, Scene},
};

const SETTING_LIMIT: usize = 24_000;

fn scene_text(path: &std::path::Path) -> Result<String> {
    let mut bytes = Vec::new();
    let limit = (SETTING_LIMIT * 3 + 3) as u64;
    std::fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .with_context(|| T::FileOpenFailed.with([path.display()]))?;
    ensure!(
        bytes.len() as u64 <= limit,
        Text::from(T::SetupInvalidSceneText)
    );
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let text =
        std::str::from_utf8(bytes).with_context(|| T::FileOpenFailed.with([path.display()]))?;
    ensure!(
        !text.trim().is_empty() && text.encode_utf16().count() <= SETTING_LIMIT,
        Text::from(T::SetupInvalidSceneText)
    );
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_utf8_scene_text_and_rejects_oversized_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.txt");
        let text = "Світанок. 新しい一日。\r\n";
        std::fs::write(&path, format!("\u{feff}{text}")).unwrap();
        assert_eq!(scene_text(&path).unwrap(), text);
        std::fs::write(&path, "字".repeat(SETTING_LIMIT + 1)).unwrap();
        assert!(scene_text(&path).is_err());
    }
}

#[component]
pub fn Editor(#[props(default)] guided: bool) -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let mut draft = ui.editor_draft;
    let mut scene = draft.read().clone();
    let changed = {
        let library = ui.library.read();
        let saved = library.scene();
        scene.messages = translation::editor_history(ui, &saved.messages);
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
                            None if guided => {
                                if !scene.add_generated_character(card) {
                                    ui.error(T::CardSlotFull);
                                }
                            }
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
    let import_scene = move |_| {
        if *importing.peek() {
            return;
        }
        importing.set(true);
        let scene_id = draft.peek().id;
        spawn(async move {
            let chosen = file_dialog(language.text(T::SetupImportScene))
                .add_filter(language.text(T::SetupSceneTextFilter), &["txt", "md"])
                .pick_file()
                .await;
            if let Some(file) = chosen
                && draft.peek().id == scene_id
            {
                match scene_text(file.path()) {
                    Ok(text) => {
                        let mut scene = draft.write();
                        scene.setting = text;
                        if scene.title.trim().is_empty()
                            && let Some(title) = file.path().file_stem()
                        {
                            scene.title = title.to_string_lossy().chars().take(100).collect();
                        }
                    }
                    Err(error) => ui.failure(error),
                }
            }
            importing.set(false);
        });
    };
    let role = rsx! {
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
    };

    rsx! {
        div { class: "page-scroll",
            form { class: if guided { "page editor setup-page" } else { "page editor" },
                id: guided.then_some("setup-scenario"), onsubmit: move |evt| {
                evt.prevent_default();
                if busy { return; }
                let mut scene = draft.peek().clone();
                if guided && (*importing.peek() || ui.generating.peek().is_some()
                    || ui.selected_endpoint().is_none() || !setup::has_story(&scene)) { return; }
                scene.title = scene.title.trim().to_owned();
                if scene.title.is_empty() { scene.title = language.text(T::NewStory).into(); }
                scene.player = scene.player.trim().to_owned();
                if scene.player.is_empty() { scene.player = language.text(T::You).into(); }
                if ui.change(|library| {
                    scene.messages = translation::editor_history(ui, &library.scene().messages);
                    *library.scene_mut() = scene.clone();
                    if guided { library.setup_complete = true; }
                }) {
                    draft.set(scene);
                    ui.translated_history.set(None);
                    if guided {
                        ui.animate_page.set(true);
                        ui.setup.set(None);
                        ui.navigate(Page::Story);
                    } else {
                        ui.notice(T::ScenarioSaved);
                    }
                }
            },
                if !guided {
                    div { class: "page-heading editor-section-head",
                        div { h1 { "{language.text(T::Scenario)}" } p { "{language.text(T::ScenarioIntro)}" } }
                        div { class: "cast-actions",
                            translation::Toggle {}
                            button { class: "button primary", r#type: "submit", disabled: !changed || busy,
                                Icon { name: "check" } "{language.text(T::Save)}"
                            }
                        }
                    }
                    translation::Panel {}
                }
                section { class: "panel form-panel",
                    div { class: "section-head editor-section-head",
                        h2 { "{language.text(T::Scene)}" }
                        div { class: "cast-actions",
                            if guided {
                                button { r#type: "button", class: "button quiet", disabled: *importing.read(),
                                    onclick: import_scene, Icon { name: "file" } "{language.text(T::SetupImportScene)}"
                                }
                            }
                            generator::Toggle { kind: Kind::Scene }
                        }
                    }
                    generator::Panel { kind: Kind::Scene }
                    label { "{language.text(T::StoryTitle)}"
                        input { value: "{scene.title}", maxlength: "100", placeholder: "{language.text(T::StoryTitle)}",
                            oninput: move |evt| draft.write().title = evt.value() }
                    }
                    label { "{language.text(T::ScenarioDescription)}"
                        textarea { rows: if guided { "3" } else { "5" }, value: "{scene.setting}", maxlength: "{SETTING_LIMIT}",
                            placeholder: "{language.text(T::ScenarioPlaceholder)}",
                            oninput: move |evt| draft.write().setting = evt.value() }
                    }
                    label { "{language.text(T::OpeningField)}"
                        textarea { rows: if guided { "2" } else { "4" }, value: "{scene.opening}", maxlength: "16000",
                            placeholder: "{language.text(T::OpeningPlaceholder)}",
                            oninput: move |evt| draft.write().opening = evt.value() }
                    }
                    if guided && !setup::has_story(&scene) {
                        button { r#type: "button", class: "button quiet compact generator-button",
                            disabled: *importing.read(), onclick: move |_| {
                                let example = Scene::sample();
                                let mut scene = draft.write();
                                if scene.title.trim().is_empty() { scene.title = example.title; }
                                scene.setting = example.setting;
                                scene.opening = example.opening;
                                if scene.active_cast().iter().all(|card| *card == Character::default()) {
                                    for card in example.cast { scene.add_generated_character(card); }
                                }
                            }, "{language.text(T::SetupUseExample)}"
                        }
                    }
                }
                if !guided { {role.clone()} }
                section { class: "panel form-panel",
                    div { class: "section-head editor-section-head",
                        div { h2 { "{language.text(T::Characters)}" } p { "{language.text(T::CastIntro)}" } }
                        div { class: "cast-actions",
                            generator::Toggle { kind: Kind::Character }
                            button { r#type: "button", class: "button quiet",
                                disabled: *importing.read() || if guided { !scene.can_add_generated_character() } else { scene.cast_size >= 12 },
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
                if guided {
                    {role}
                } else {
                    div { class: "form-actions",
                        button { class: "button quiet", r#type: "button", onclick: move |_| ui.navigate(Page::Story), "{language.text(T::BackToStory)}" }
                        button { class: "button primary", r#type: "submit", disabled: !changed || busy, "{language.text(T::Save)}" }
                    }
                }
            }
        }
    }
}
