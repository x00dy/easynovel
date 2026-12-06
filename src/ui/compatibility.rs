use dioxus::prelude::*;

use crate::{
    hardware::{Advice, Hardware, MemoryEstimate},
    i18n::{Key as T, Language},
    story::Backend,
};

pub fn bytes(value: u64, language: Language) -> String {
    let cyrillic = matches!(language, Language::Ukrainian | Language::Russian);
    if value < 1024 * 1024 * 1024 {
        let unit = if cyrillic { "МиБ" } else { "MiB" };
        return format!("{:.0} {unit}", value as f64 / 1024.0_f64.powi(2));
    }
    let unit = if cyrillic { "ГиБ" } else { "GiB" };
    let number = format!("{:.1}", value as f64 / 1024.0_f64.powi(3));
    let number = if matches!(
        language,
        Language::English | Language::Japanese | Language::Chinese
    ) {
        number
    } else {
        number.replace('.', ",")
    };
    format!("{number} {unit}")
}

pub fn model_fit(
    language: Language,
    machine: Option<&Hardware>,
    estimate: Option<MemoryEstimate>,
    context: u32,
    preview: bool,
) -> Element {
    let advice = if estimate.is_none() {
        Advice::UnknownSize
    } else {
        machine.map_or(Advice::UnknownHardware, |hardware| {
            hardware.advise(estimate)
        })
    };
    let (label, rating) = match advice {
        Advice::Cuda => (T::FitCuda, "good"),
        Advice::Vulkan => (T::FitVulkan, "good"),
        Advice::Metal => (T::FitMetal, "good"),
        Advice::Cpu => (T::FitCpu, "good"),
        Advice::SlowCpu => (T::FitSlowCpu, "caution"),
        Advice::Split => (T::FitSplit, "caution"),
        Advice::Tight => (T::FitTight, "caution"),
        Advice::TooLarge => (T::FitTooLarge, "poor"),
        Advice::UnknownHardware => (T::FitHardwareUnknown, "unknown"),
        Advice::UnknownSize => (T::FitSizeUnknown, "unknown"),
    };
    let requirement = estimate.map(|estimate| {
        T::FitMemory
            .with([
                bytes(estimate.low, language),
                bytes(estimate.high, language),
                context.to_string(),
            ])
            .render(language)
    });
    rsx! {
        span { class: "model-fit",
            if preview && requirement.is_some() {
                small { "{language.text(T::FitQ4)}" }
            }
            span { class: "fit-badge", "data-rating": rating, "{language.text(label)}" }
            if let Some(requirement) = requirement { small { "{requirement}" } }
        }
    }
}

pub fn hardware_panel(
    language: Language,
    machine: Option<&Hardware>,
    checking: bool,
    refresh: impl FnMut(MouseEvent) + 'static,
) -> Element {
    rsx! {
        details { class: "extra hardware-panel",
            summary { "{language.text(T::HardwareTitle)}" }
            if checking {
                p { class: "field-hint", role: "status", "{language.text(T::HardwareDetecting)}" }
            } else if let Some(machine) = machine {
                ul { class: "hardware-list",
                    li {
                        "{T::HardwareCpu.with([machine.cpu_name.clone(), machine.threads.to_string()]).render(language)}"
                        if !machine.cpu_capability().is_empty() { " · {machine.cpu_capability()}" }
                    }
                    li {
                        if let Some(ram) = machine.ram {
                            if let Some(available) = ram.available {
                                "{T::HardwareRamAvailable.with([bytes(available, language), bytes(ram.total, language)]).render(language)}"
                            } else {
                                "{T::HardwareRamTotal.with([bytes(ram.total, language)]).render(language)}"
                            }
                        } else {
                            "{language.text(T::HardwareRamUnknown)}"
                        }
                    }
                    if machine.gpus.is_empty() {
                        li { "{language.text(T::HardwareNoGpu)}" }
                    }
                    for (index, gpu) in machine.gpus.iter().enumerate() {
                        li { key: "{index}",
                            "GPU · {gpu.name}"
                            match gpu.backend {
                                Backend::Metal => " · Metal",
                                Backend::Cuda => " · CUDA",
                                _ => " · Vulkan",
                            }
                            if gpu.fp16 { " · FP16" }
                            if let Some(memory) = gpu.memory {
                                if gpu.shared {
                                    " · {T::HardwareMetalLimit.with([bytes(memory.total, language)]).render(language)}"
                                } else if let Some(available) = memory.available {
                                    " · {T::HardwareVramAvailable.with([bytes(available, language), bytes(memory.total, language)]).render(language)}"
                                } else {
                                    " · {T::HardwareVramTotal.with([bytes(memory.total, language)]).render(language)}"
                                }
                            } else if gpu.shared {
                                " · {language.text(T::HardwareShared)}"
                            }
                        }
                    }
                }
            } else {
                p { class: "field-hint", "{language.text(T::HardwareUnavailable)}" }
            }
            p { class: "field-hint", "{language.text(T::HardwareMethod)}" }
            button { class: "button quiet compact", disabled: checking,
                onclick: refresh, "{language.text(T::HardwareRefresh)}"
            }
        }
    }
}
