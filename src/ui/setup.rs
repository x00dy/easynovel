use dioxus::prelude::*;

use super::{Icon, Page, Ui};
use crate::i18n::Key as T;

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Welcome,
    Model,
    Scenario,
}

#[component]
pub fn Guide(step: Step) -> Element {
    let mut ui = use_context::<Ui>();
    let language = ui.language();
    let ready = ui.ready(ui.library.read().selected_model);
    let page = *ui.page.read();
    let (number, title, hint) = match step {
        Step::Welcome => (1, T::SetupWelcome, T::SetupWelcomeHint),
        Step::Model => (
            2,
            T::SetupModelTitle,
            if ready {
                T::SetupReadyHint
            } else {
                T::SetupModelHint
            },
        ),
        Step::Scenario => (3, T::SetupSceneTitle, T::SetupSceneHint),
    };
    let finish = move |_| {
        let complete = ui.library.peek().setup_complete;
        if complete || ui.change(|library| library.setup_complete = true) {
            ui.setup.set(None);
        }
    };
    rsx! {
        section { class: "setup-guide", aria_label: language.text(T::SetupGuide),
            div { class: "setup-copy",
                p { class: "setup-step", "{T::SetupProgress.with([number]).render(language)}" }
                h2 { "{language.text(title)}" }
                p { "{language.text(hint)}" }
            }
            div { class: "setup-actions",
                match step {
                    Step::Welcome => rsx! {
                        button { class: "button quiet compact", onclick: finish, "{language.text(T::SetupSkip)}" }
                        button { class: "button primary compact", onclick: move |_| {
                            ui.setup.set(Some(Step::Model));
                            ui.navigate(Page::Models);
                        }, "{language.text(T::SetupNext)}" Icon { name: "arrow" } }
                    },
                    Step::Model => rsx! {
                        button { class: "button quiet compact", onclick: move |_| ui.setup.set(Some(Step::Welcome)),
                            "{language.text(T::SetupBack)}"
                        }
                        if page != Page::Models && !ready {
                            button { class: "button quiet compact", onclick: move |_| ui.navigate(Page::Models),
                                "{language.text(T::SetupOpenModels)}"
                            }
                        }
                        button { class: if ready { "button primary compact" } else { "button quiet compact" },
                            onclick: move |_| {
                                ui.setup.set(Some(Step::Scenario));
                                ui.navigate(Page::Scene);
                            },
                            if ready { "{language.text(T::SetupNext)}" } else { "{language.text(T::SetupLater)}" }
                            Icon { name: "arrow" }
                        }
                    },
                    Step::Scenario => rsx! {
                        button { class: "button quiet compact", onclick: move |_| {
                            ui.setup.set(Some(Step::Model));
                            ui.navigate(Page::Models);
                        }, "{language.text(T::SetupBack)}" }
                        button { class: "button primary compact", onclick: finish,
                            Icon { name: "check" } "{language.text(T::SetupFinish)}"
                        }
                    },
                }
            }
        }
    }
}
