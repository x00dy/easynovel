use dioxus::prelude::*;

use super::{Icon, Ui};
use crate::{
    i18n::Key as T,
    story::{Motion, Theme},
};

#[component]
pub fn Menu() -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let appearance = ui.library.read().appearance;
    let mut open = use_signal(|| false);
    rsx! {
        div { class: "appearance-menu",
            button { class: "icon-button appearance-toggle",
                aria_label: language.text(T::Appearance), title: language.text(T::Appearance),
                aria_expanded: open(),
                onclick: move |_| open.toggle(),
                Icon { name: "theme" }
            }
            if open() {
                div { class: "appearance-panel", onkeydown: move |event| {
                    if event.key() == dioxus::html::Key::Escape { open.set(false); }
                },
                    label { "{language.text(T::Theme)}"
                        select { value: appearance.theme.id(),
                            onchange: move |event| {
                                if let Some(theme) = Theme::ALL.into_iter().find(|theme| theme.id() == event.value()) {
                                    ui.change(|library| library.appearance.theme = theme);
                                }
                            },
                            for theme in Theme::ALL {
                                option { value: theme.id(), selected: appearance.theme == theme, "{language.text(theme.label())}" }
                            }
                        }
                    }
                    label { class: "contrast-field",
                        input { r#type: "checkbox", checked: appearance.high_contrast,
                            onchange: move |event| {
                                ui.change(|library| library.appearance.high_contrast = event.checked());
                            }
                        }
                        "{language.text(T::HighContrast)}"
                    }
                    label { "{language.text(T::Motion)}"
                        select { value: appearance.motion.id(),
                            onchange: move |event| {
                                if let Some(motion) = Motion::ALL.into_iter().find(|motion| motion.id() == event.value()) {
                                    ui.change(|library| library.appearance.motion = motion);
                                }
                            },
                            for motion in Motion::ALL {
                                option { value: motion.id(), selected: appearance.motion == motion, "{language.text(motion.label())}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
