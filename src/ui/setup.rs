use dioxus::prelude::*;

use super::{Feedback, Icon, LOGO, LanguageMenu, Ui, appearance, editor, launch, library};
use crate::{i18n::Key as T, story::Scene};

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Model,
    Scenario,
}

pub(super) fn has_story(scene: &Scene) -> bool {
    !scene.setting.trim().is_empty()
        || !scene.opening.trim().is_empty()
        || scene.active_cast().iter().any(|character| {
            [
                &character.name,
                &character.description,
                &character.scenario,
                &character.greeting,
            ]
            .iter()
            .any(|text| !text.trim().is_empty())
        })
}

#[component]
pub fn Guide(step: Step) -> Element {
    let mut ui = use_context::<Ui>();
    use_effect(move || {
        if ui.setup.read().is_some() {
            document::eval(
                "document.getElementById('setup-title')?.focus({ preventScroll: true })",
            );
        }
    });
    let language = ui.language();
    let (selected, can_close) = {
        let library = ui.library.read();
        (library.selected_model, library.setup_complete)
    };
    let ready = ui.ready(selected);
    let starting = *ui.starting.read();
    let downloading = ui.transfer.read().is_some();
    let generating = ui.generating.read().is_some();
    let has_story = step == Step::Scenario && has_story(&ui.editor_draft.read());
    let (title, hint) = match step {
        Step::Model => (T::SetupModelTitle, T::SetupModelHint),
        Step::Scenario => (T::SetupSceneTitle, T::SetupSceneHint),
    };
    let action_hint = match step {
        Step::Model if starting => T::ModelLoading,
        Step::Model if downloading => T::Downloading,
        Step::Model if ready => T::SetupReadyHint,
        Step::Model if selected.is_some() => T::SetupStartHint,
        Step::Model => T::SetupChooseHint,
        Step::Scenario if !ready => T::SetupModelRequired,
        Step::Scenario if !has_story => T::SetupStoryRequired,
        Step::Scenario => T::SetupFinishHint,
    };
    rsx! {
        main { class: "setup-window", aria_label: language.text(T::SetupGuide),
            header { class: "setup-bar",
                div { class: "setup-bar-inner",
                    div { class: "brand", img { class: "brand-logo", src: LOGO.as_str(), alt: "" } span { "EasyNovel" } }
                    div { class: "setup-actions",
                        LanguageMenu {}
                        appearance::Menu {}
                        if can_close {
                            button { class: "button quiet compact",
                                onclick: move |_| { ui.clear_feedback(); ui.setup.set(None); },
                                "{language.text(T::SetupClose)}"
                            }
                        }
                    }
                }
            }
            div { class: if step == Step::Scenario { "setup-step-pane enter-from-right" } else { "setup-step-pane" },
                div { class: "setup-heading setup-width",
                    ol { class: "setup-steps", aria_label: language.text(T::SetupGuide),
                        li { aria_current: (step == Step::Model).then_some("step"), "1. {language.text(T::Models)}" }
                        li { aria_current: (step == Step::Scenario).then_some("step"), "2. {language.text(T::Scenario)}" }
                    }
                    h1 { id: "setup-title", tabindex: "-1", "{language.text(title)}" }
                    p { "{language.text(hint)}" }
                }
                Feedback {}
                match step {
                    Step::Model => rsx! { library::Models { guided: true } },
                    Step::Scenario => rsx! { editor::Editor { guided: true } },
                }
            }
            footer { class: "setup-footer",
                div { class: "setup-width setup-footer-inner",
                    if step == Step::Scenario {
                        button { class: "button quiet", disabled: generating, onclick: move |_| {
                            ui.clear_feedback();
                            ui.setup.set(Some(Step::Model));
                        }, "{language.text(T::SetupBack)}" }
                    }
                    p { class: "setup-status", role: "status", "{language.text(action_hint)}" }
                    match step {
                        Step::Model if ready => rsx! {
                            button { class: "button primary", disabled: generating || downloading,
                                onclick: move |_| {
                                    if ui.selected_endpoint().is_some() {
                                        ui.clear_feedback();
                                        ui.setup.set(Some(Step::Scenario));
                                    }
                                }, "{language.text(T::SetupNext)}" Icon { name: "arrow" }
                            }
                        },
                        Step::Model => rsx! {
                            launch::Button {}
                        },
                        Step::Scenario => rsx! {
                            button { class: "button primary", r#type: "submit", form: "setup-scenario",
                                disabled: !has_story || !ready || generating,
                                Icon { name: "check" } "{language.text(T::SetupFinish)}"
                            }
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::{Character, Library};

    #[test]
    fn fresh_setup_requires_scene_text_or_a_character() {
        let library = Library::default();
        assert!(!library.setup_complete);
        let mut scene = library.scene().clone();
        assert!(!has_story(&scene));
        scene.title = "First story".into();
        assert!(!has_story(&scene));
        scene.add_generated_character(Character {
            name: "Mira".into(),
            ..Character::default()
        });
        assert!(has_story(&scene));
        scene.cast_size = 0;
        assert!(!has_story(&scene));
        scene.setting = "A cold wind blows over the lake.".into();
        assert!(has_story(&scene));
    }
}
