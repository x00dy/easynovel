use dioxus::prelude::*;

use super::{
    Icon, Ui,
    compatibility::{bytes, gpu_description, ram_description},
    library,
};
use crate::{
    hardware::{Gpu, Hardware, MemoryEstimate},
    i18n::Key as T,
    models::{self, LocalModelMemory},
    story::{Backend, Model, ModelFormat, Settings},
};

const LONG_CONTEXT: u32 = 24_576;
const BASELINE_CONTEXT: u32 = 4096;

#[derive(Clone, PartialEq)]
struct Request {
    model: Model,
    context: u32,
    preferred_backend: Backend,
    replacing: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Device {
    Cpu,
    Gpu,
}

#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Enough,
    Low,
    Unknown,
}

impl Fit {
    fn memory(budget: Option<u64>, estimate: Option<MemoryEstimate>) -> Self {
        match budget.zip(estimate) {
            Some((budget, estimate)) if budget >= estimate.high => Self::Enough,
            Some(_) => Self::Low,
            None => Self::Unknown,
        }
    }
}

fn gpu_for<'a>(
    machine: &'a Hardware,
    preferred: Backend,
    memory: Option<LocalModelMemory>,
    contexts: &[u32],
    goal: u32,
) -> Option<&'a Gpu> {
    let ram = machine.ram_budget();
    let prefer_specific = matches!(preferred, Backend::Cuda | Backend::Vulkan | Backend::Metal)
        && machine.gpus.iter().any(|gpu| gpu.backend == preferred);
    machine
        .gpus
        .iter()
        .filter(|gpu| !prefer_specific || gpu.backend == preferred)
        .max_by_key(|gpu| {
            let budget = gpu.budget(ram);
            (
                max_context(contexts, memory, budget).unwrap_or(0).min(goal),
                gpu.fp16,
                gpu.backend == Backend::Cuda,
                budget,
            )
        })
}

fn max_context(
    choices: &[u32],
    memory: Option<LocalModelMemory>,
    budget: Option<u64>,
) -> Option<u32> {
    let (memory, budget) = memory.zip(budget)?;
    Some(
        choices
            .iter()
            .rev()
            .copied()
            .find(|context| memory.estimate(*context).high <= budget)
            .unwrap_or(0),
    )
}

fn context_choices(saved: u32, ceiling: u32) -> (Vec<u32>, u32) {
    let goal = saved.max(LONG_CONTEXT).min(ceiling);
    let mut choices: Vec<_> = Settings::CONTEXT_OPTIONS
        .into_iter()
        .filter(|context| *context <= ceiling)
        .chain([saved, goal, ceiling])
        .collect();
    choices.sort_unstable();
    choices.dedup();
    (choices, goal)
}

fn recommend_context(
    cpu: Option<u32>,
    gpu: Option<u32>,
    target: u32,
    fast_gpu: bool,
    fast_cpu: bool,
) -> Option<Device> {
    let fits = |limit: Option<u32>| match limit {
        Some(limit) if target > 0 && limit >= target => Fit::Enough,
        Some(_) => Fit::Low,
        None => Fit::Unknown,
    };
    recommend(fits(cpu), fits(gpu), fast_gpu, fast_cpu)
}

fn recommend(cpu: Fit, gpu: Fit, fp16: bool, fast_cpu: bool) -> Option<Device> {
    if gpu == Fit::Enough && (fp16 || cpu != Fit::Enough || !fast_cpu) {
        Some(Device::Gpu)
    } else if cpu == Fit::Enough {
        Some(Device::Cpu)
    } else {
        None
    }
}

#[component]
pub(super) fn Button(#[props(default)] restart: bool) -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let mut request = use_signal(|| None::<Request>);
    let starting = *ui.starting.read();
    let disabled = starting
        || ui.transfer.read().is_some()
        || ui.generating.read().is_some()
        || ui.library.read().model().is_none();
    rsx! {
        button { class: "button primary", r#type: "button", disabled,
            aria_haspopup: "dialog",
            onclick: move |_| {
                let library = ui.library.peek();
                if let Some(model) = library.model() {
                    request.set(Some(Request {
                        model: model.clone(),
                        context: library.settings.context,
                        preferred_backend: library.settings.backend,
                        replacing: ui.engine.peek().is_some(),
                    }));
                }
            },
            Icon { name: "play" }
            if starting { "{language.text(T::Starting)}" }
            else if restart { "{language.text(T::RestartModel)}" }
            else { "{language.text(T::StartModel)}" }
        }
        if let Some(pending) = request.read().clone() {
            Dialog { request: pending, on_dismiss: move |_| request.set(None) }
        }
    }
}

#[component]
fn Dialog(request: Request, on_dismiss: EventHandler<()>) -> Element {
    let ui = use_context::<Ui>();
    let language = ui.language();
    let mut choice = use_signal(|| None::<Device>);
    let mut context_choice = use_signal(|| None::<u32>);
    let model = request.model.clone();
    let probe = use_resource(move || {
        let model = model.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                (
                    Hardware::detect(),
                    models::local_memory(&model),
                    models::local_context_limit(&model),
                )
            })
            .await
            .ok()
        }
    });
    let response = probe.read();
    let checking = response.is_none();
    let reading = response.as_ref().and_then(Option::as_ref);
    let machine = reading.map(|(machine, _, _)| machine);
    let memory = reading.and_then(|(_, memory, _)| *memory);
    let model_limit = reading.and_then(|(_, _, limit)| *limit);
    let app_limit = Settings::CONTEXT_OPTIONS
        .last()
        .copied()
        .expect("context options");
    let ceiling = model_limit.unwrap_or(app_limit).min(app_limit);
    let saved = request.context.clamp(1, ceiling);
    let (contexts, goal) = context_choices(saved, ceiling);
    let mlx = request.model.format == ModelFormat::Mlx;
    let preferred = if mlx {
        Backend::Metal
    } else {
        request.preferred_backend
    };
    let gpu = machine.and_then(|machine| gpu_for(machine, preferred, memory, &contexts, goal));
    let gpu_backend = if mlx {
        ModelFormat::mlx_available().then_some(Backend::Metal)
    } else {
        gpu.map(|gpu| gpu.backend)
    };
    let cpu_enabled = !mlx;
    let ram = machine.and_then(Hardware::ram_budget);
    let gpu_budget = gpu.and_then(|gpu| gpu.budget(ram));
    let cpu_max = max_context(&contexts, memory, ram).filter(|_| cpu_enabled);
    let gpu_max = max_context(&contexts, memory, gpu_budget).filter(|_| gpu_backend.is_some());
    let highest = cpu_max.unwrap_or(0).max(gpu_max.unwrap_or(0));
    let fast_gpu = gpu.is_some_and(|gpu| gpu.fp16);
    let fast_cpu = machine.is_some_and(Hardware::fast_cpu);
    let best = recommend_context(cpu_max, gpu_max, goal.min(highest), fast_gpu, fast_cpu);
    let custom = context_choice();
    let recommended = custom.map_or(best, |target| {
        recommend_context(cpu_max, gpu_max, target, fast_gpu, fast_cpu)
    });
    let selected = choice().or(recommended).or(best).unwrap_or(if cpu_enabled {
        Device::Cpu
    } else {
        Device::Gpu
    });
    let selected_limit = match selected {
        Device::Cpu => cpu_max,
        Device::Gpu => gpu_max,
    };
    let context = custom.unwrap_or_else(|| match selected_limit {
        Some(0) => contexts[0],
        Some(limit) => goal.min(limit),
        None => saved,
    });
    let position = contexts
        .binary_search(&context)
        .expect("selectable context");
    let last_position = contexts.len() - 1;
    let estimate = memory.map(|memory| memory.estimate(context));
    let extra_memory = memory.filter(|_| context > BASELINE_CONTEXT).map(|memory| {
        memory
            .estimate(context)
            .high
            .saturating_sub(memory.estimate(BASELINE_CONTEXT).high)
    });
    let cpu_fit = Fit::memory(ram, estimate);
    let gpu_fit = Fit::memory(gpu_budget, estimate);
    let cpu_context_advantage = recommended == Some(Device::Cpu)
        && cpu_max
            .zip(gpu_max)
            .is_some_and(|(cpu, gpu)| cpu > gpu && gpu < custom.unwrap_or(goal));
    let backend = match selected {
        Device::Cpu => cpu_enabled.then_some(Backend::Cpu),
        Device::Gpu => gpu_backend,
    };
    let cpu_reason = if mlx {
        T::LaunchMlxCpu
    } else {
        match cpu_fit {
            Fit::Enough => T::LaunchCpuFits,
            Fit::Low => T::LaunchCpuLow,
            Fit::Unknown => T::LaunchCpuUnknown,
        }
    };
    let gpu_reason = if gpu_backend.is_none() {
        if mlx {
            T::MlxUnavailable
        } else {
            T::HardwareNoGpu
        }
    } else {
        match gpu_fit {
            Fit::Enough if !fast_gpu && fast_cpu && cpu_fit == Fit::Enough => T::LaunchGpuSlow,
            Fit::Enough => T::LaunchGpuFits,
            Fit::Low => T::LaunchGpuLow,
            Fit::Unknown => T::LaunchGpuUnknown,
        }
    };
    let gpu_api = match gpu_backend {
        Some(Backend::Cuda) => "GPU · CUDA",
        Some(Backend::Vulkan) => "GPU · Vulkan",
        Some(Backend::Metal) => "GPU · Metal",
        _ => "GPU",
    };
    let dismiss = move || {
        document::eval("document.getElementById('launch-device')?.close()");
        on_dismiss.call(());
    };
    rsx! {
        dialog { id: "launch-device", class: "launch-dialog", aria_labelledby: "launch-device-title",
            onmounted: move |_| {
                document::eval("document.getElementById('launch-device')?.showModal()");
            },
            onkeydown: move |event| {
                if event.key() == dioxus::html::Key::Escape {
                    event.prevent_default();
                    dismiss();
                }
            },
            form { onsubmit: move |event| {
                event.prevent_default();
                if !checking && let Some(backend) = backend {
                    dismiss();
                    library::start(ui, request.model.id, backend, context);
                }
            },
                h2 { id: "launch-device-title", "{language.text(T::LaunchDevice)}" }
                p { class: "launch-model", "{request.model.name}" }
                if checking {
                    p { role: "status", "{language.text(T::HardwareDetecting)}" }
                } else {
                    section { class: "launch-context",
                        label { class: "launch-context-label", r#for: "launch-context-length",
                            span { "{language.text(T::ContextTokens)}" }
                            span { class: "launch-context-value", "{context}" }
                        }
                        input { id: "launch-context-length", r#type: "range", min: "0", max: "{last_position}",
                            value: "{position}", aria_valuetext: "{T::LaunchContextTokens.with([context]).render(language)}",
                            aria_describedby: "launch-context-hint", disabled: last_position == 0,
                            oninput: move |event| {
                                if let Ok(index) = event.value().parse::<usize>()
                                    && let Some(length) = contexts.get(index)
                                {
                                    context_choice.set(Some(*length));
                                }
                            }
                        }
                        p { id: "launch-context-hint", class: "launch-meta", "{T::LaunchContextGoal.with([LONG_CONTEXT]).render(language)}" }
                        if let Some(limit) = model_limit.filter(|limit| *limit < LONG_CONTEXT) {
                            p { class: "launch-meta", "{T::LaunchContextModelLimit.with([limit]).render(language)}" }
                        }
                        if let Some(estimate) = estimate {
                            p { class: "launch-meta",
                                "{T::FitMemory.with([bytes(estimate.low, language), bytes(estimate.high, language), context.to_string()]).render(language)}"
                            }
                        } else {
                            p { class: "launch-meta", "{language.text(T::FitSizeUnknown)}" }
                        }
                        if let Some(extra) = extra_memory.filter(|value| *value > 0) {
                            p { class: "launch-meta",
                                "{T::LaunchContextExtra.with([bytes(extra, language), BASELINE_CONTEXT.to_string()]).render(language)}"
                            }
                        }
                    }
                    div { class: "launch-options", role: "radiogroup", aria_label: language.text(T::Device),
                        label { class: "launch-option",
                            input { r#type: "radio", name: "launch-device", checked: selected == Device::Cpu && cpu_enabled,
                                disabled: !cpu_enabled, onchange: move |_| choice.set(Some(Device::Cpu)) }
                            div {
                                div { class: "launch-option-title",
                                    strong { "{language.text(T::Cpu)}" }
                                    if recommended == Some(Device::Cpu) {
                                        span { class: "preset-recommended", "{language.text(T::LaunchRecommended)}" }
                                    }
                                }
                                if let Some(machine) = machine {
                                    small { "{machine.cpu_name}" }
                                }
                                small { "{ram_description(language, machine.and_then(|machine| machine.ram))}" }
                                if let Some(limit) = cpu_max.filter(|limit| *limit > 0) {
                                    small { "{T::LaunchContextCapacity.with([limit]).render(language)}" }
                                }
                                p { "{language.text(cpu_reason)}" }
                            }
                        }
                        label { class: "launch-option",
                            input { r#type: "radio", name: "launch-device", checked: selected == Device::Gpu && gpu_backend.is_some(),
                                disabled: gpu_backend.is_none(), onchange: move |_| choice.set(Some(Device::Gpu)) }
                            div {
                                div { class: "launch-option-title",
                                    strong { "{gpu_api}" }
                                    if recommended == Some(Device::Gpu) {
                                        span { class: "preset-recommended", "{language.text(T::LaunchRecommended)}" }
                                    }
                                }
                                if let Some(gpu) = gpu {
                                    small { "{gpu.name}" }
                                    if let Some(detail) = gpu_description(language, gpu) {
                                        small { "{detail}" }
                                    }
                                }
                                if let Some(limit) = gpu_max.filter(|limit| *limit > 0) {
                                    small { "{T::LaunchContextCapacity.with([limit]).render(language)}" }
                                }
                                p { "{language.text(gpu_reason)}" }
                            }
                        }
                    }
                    if cpu_context_advantage {
                        p { class: "launch-meta", "{language.text(T::LaunchContextPreferCpu)}" }
                    }
                    if request.replacing {
                        p { class: "launch-meta", "{language.text(T::LaunchRunningMemory)}" }
                    }
                }
                div { class: "form-actions",
                    button { class: "button quiet", r#type: "button", onclick: move |_| dismiss(), "{language.text(T::LaunchCancel)}" }
                    button { class: "button primary", r#type: "submit", disabled: checking || backend.is_none(),
                        Icon { name: "play" } "{language.text(T::StartModel)}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommends_a_device_only_when_the_model_has_memory_headroom() {
        let estimate = Some(MemoryEstimate { low: 80, high: 100 });
        let full = Fit::memory(Some(110), estimate);
        let low = Fit::memory(Some(90), estimate);
        assert!(recommend(full, full, true, true) == Some(Device::Gpu));
        assert!(recommend(full, low, true, true) == Some(Device::Cpu));
        assert!(recommend(full, full, false, true) == Some(Device::Cpu));
        assert!(recommend(low, full, false, true) == Some(Device::Gpu));
        assert!(recommend(low, Fit::Unknown, true, true).is_none());
    }

    #[test]
    fn prefers_cpu_when_only_ram_can_hold_the_long_context() {
        assert!(
            recommend_context(Some(65536), Some(16384), LONG_CONTEXT, true, true)
                == Some(Device::Cpu)
        );
        assert!(
            recommend_context(Some(65536), Some(32768), LONG_CONTEXT, true, true)
                == Some(Device::Gpu)
        );
        assert!(recommend_context(Some(65536), Some(16384), 8192, true, true) == Some(Device::Gpu));
        assert!(recommend_context(Some(65536), Some(32768), 98304, true, true).is_none());
    }

    #[test]
    fn keeps_the_models_context_limit_and_custom_saved_length() {
        let (choices, goal) = context_choices(4096, 12_000);
        assert_eq!(goal, 12_000);
        assert_eq!(choices.last(), Some(&12_000));
        let (choices, goal) = context_choices(28_000, 65_536);
        assert_eq!(goal, 28_000);
        assert!(choices.contains(&LONG_CONTEXT) && choices.contains(&28_000));
    }
}
