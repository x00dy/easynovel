use std::thread;

use crate::story::Backend;

#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
mod vulkan;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

#[derive(Clone, Copy)]
pub struct Memory {
    pub total: u64,
    pub available: Option<u64>,
}

impl Memory {
    fn budget(self, fallback_reserve: u64, headroom: u64) -> u64 {
        self.available
            .unwrap_or_else(|| self.total.saturating_sub(fallback_reserve))
            .min(self.total)
            .saturating_sub(headroom)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CpuFeatures {
    Basic,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Avx,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Avx2,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    Vnni,
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl CpuFeatures {
    fn detect() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            if std::is_x86_feature_detected!("avx2") {
                if std::is_x86_feature_detected!("avxvnni")
                    || std::is_x86_feature_detected!("avx512vnni")
                {
                    return Self::Vnni;
                }
                return Self::Avx2;
            }
            if std::is_x86_feature_detected!("avx") {
                return Self::Avx;
            }
        }
        #[cfg(target_arch = "aarch64")]
        if std::arch::is_aarch64_feature_detected!("neon") {
            return Self::Neon;
        }
        Self::Basic
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Basic => "",
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Avx => "AVX",
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Avx2 => "AVX2",
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Vnni => "AVX2 + VNNI",
            #[cfg(target_arch = "aarch64")]
            Self::Neon => "NEON",
        }
    }

    fn modern(self) -> bool {
        match self {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            Self::Avx2 | Self::Vnni => true,
            #[cfg(target_arch = "aarch64")]
            Self::Neon => true,
            _ => false,
        }
    }
}

pub struct Gpu {
    pub name: String,
    pub backend: Backend,
    pub memory: Option<Memory>,
    pub shared: bool,
    pub fp16: bool,
}

impl Gpu {
    pub fn budget(&self, ram: Option<u64>) -> Option<u64> {
        let memory = self.memory?;
        if self.shared {
            return (self.backend == Backend::Metal)
                .then(|| memory.budget(0, 256 * MIB).min(ram.unwrap_or(u64::MAX)));
        }
        Some(memory.budget(memory.total / 6, 256 * MIB))
    }
}

pub struct Hardware {
    pub cpu_name: String,
    pub threads: usize,
    cpu_features: CpuFeatures,
    pub ram: Option<Memory>,
    pub gpus: Vec<Gpu>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryEstimate {
    pub low: u64,
    pub high: u64,
}

impl MemoryEstimate {
    pub fn new(weights: Option<u64>, parameters: Option<u64>, context: u32) -> Option<Self> {
        let weights = weights.filter(|size| *size > 0)?;
        // Quantized weights occupy roughly their on-disk size. Runtime buffers and the
        // usually unquantized KV cache are estimated separately. Actual KV layout varies.
        let parameters = parameters
            .filter(|count| *count > 0)
            .unwrap_or_else(|| weights.saturating_mul(2));
        let kv_kib_per_token = match parameters {
            0..=2_000_000_000 => 64,
            2_000_000_001..=9_000_000_000 => 128,
            9_000_000_001..=32_000_000_000 => 192,
            _ => 320,
        };
        let kv = u64::from(context) * kv_kib_per_token * 1024;
        Some(Self::with_cache(weights, kv))
    }

    pub fn gemma4_edge(weights: u64, parameters: u64, context: u32) -> Self {
        // E2B and E4B reuse the KV caches for their last 20 and 18 layers.
        // The remaining layers have 512-wide global or 256-wide sliding keys and values.
        let (full, sliding, heads) = if parameters < 6_000_000_000 {
            (3, 12, 1)
        } else {
            (4, 20, 2)
        };
        let tokens = u64::from(context);
        let sliding_tokens = tokens.min(1536); // 512-token window plus batching and alignment space.
        let cache = (full * tokens * 512 + sliding * sliding_tokens * 256) * heads * 4;
        Self::with_cache(weights, cache)
    }

    fn with_cache(weights: u64, kv: u64) -> Self {
        let buffers = (384 * MIB).max(weights / 20);
        Self {
            low: weights.saturating_add(buffers).saturating_add(kv),
            high: weights
                .saturating_add(buffers.saturating_add(384 * MIB))
                .saturating_add(kv * 2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Advice {
    Cuda,
    Vulkan,
    Metal,
    Cpu,
    SlowCpu,
    Split,
    Tight,
    TooLarge,
    UnknownHardware,
    UnknownSize,
}

impl Advice {
    pub fn gpu(self) -> bool {
        matches!(self, Self::Cuda | Self::Vulkan | Self::Metal)
    }

    pub fn preference(self) -> u8 {
        if self.gpu() {
            return 4;
        }
        match self {
            Self::Cpu => 3,
            Self::Split => 2,
            Self::SlowCpu => 1,
            _ => 0,
        }
    }
}

impl Hardware {
    pub fn detect() -> Self {
        let ram = system_memory();
        Self {
            cpu_name: cpu_name(),
            threads: thread::available_parallelism().map_or(1, usize::from),
            cpu_features: CpuFeatures::detect(),
            ram,
            gpus: graphics(),
        }
    }

    pub fn cpu_capability(&self) -> &'static str {
        self.cpu_features.label()
    }

    pub fn has_cuda(&self) -> bool {
        self.gpus.iter().any(|gpu| gpu.backend == Backend::Cuda)
    }

    pub fn automatic_backend(&self) -> Backend {
        if self.has_cuda() {
            Backend::Cuda
        } else if crate::story::ModelFormat::mlx_available() {
            Backend::Metal
        } else {
            Backend::Cpu
        }
    }

    pub fn ram_budget(&self) -> Option<u64> {
        self.ram
            .map(|ram| ram.budget((2 * GIB).max(ram.total / 6), 512 * MIB))
    }

    pub fn fast_cpu(&self) -> bool {
        self.threads >= 6 && self.cpu_features.modern()
    }

    pub fn advise(&self, estimate: Option<MemoryEstimate>) -> Advice {
        let Some(estimate) = estimate else {
            return Advice::UnknownSize;
        };
        let ram = self.ram_budget();
        let fast_cpu = self.fast_cpu();
        let cpu_fits = ram.is_some_and(|budget| budget >= estimate.high);
        let best_gpu = self
            .gpus
            .iter()
            .filter_map(|gpu| Some((gpu, gpu.budget(ram)?)))
            .filter(|(gpu, budget)| {
                *budget >= estimate.high && (gpu.fp16 || !cpu_fits || !fast_cpu)
            })
            .max_by_key(|(gpu, budget)| (gpu.fp16, gpu.backend == Backend::Cuda, *budget));
        if let Some((gpu, _)) = best_gpu {
            return match gpu.backend {
                Backend::Cuda => Advice::Cuda,
                Backend::Metal => Advice::Metal,
                _ => Advice::Vulkan,
            };
        }
        if cpu_fits {
            return if fast_cpu {
                Advice::Cpu
            } else {
                Advice::SlowCpu
            };
        }
        let dedicated = self
            .gpus
            .iter()
            .filter(|gpu| !gpu.shared)
            .filter_map(|gpu| gpu.budget(ram))
            .max()
            .unwrap_or(0);
        let gpu_budget = self
            .gpus
            .iter()
            .filter_map(|gpu| gpu.budget(ram))
            .max()
            .unwrap_or(0);
        let combined = ram.unwrap_or(0).saturating_add(dedicated);
        if dedicated >= GIB
            && ram.is_some_and(|budget| budget >= GIB)
            && combined >= estimate.high.saturating_add(512 * MIB)
        {
            return Advice::Split;
        }
        if ram.unwrap_or(0).max(gpu_budget).max(combined) >= estimate.low {
            return Advice::Tight;
        }
        if ram.is_none() {
            Advice::UnknownHardware
        } else {
            Advice::TooLarge
        }
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn cpu_name() -> String {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::__cpuid;

    if __cpuid(0x80000000).eax >= 0x80000004 {
        let name = (0x80000002..=0x80000004)
            .flat_map(|leaf| {
                let info = __cpuid(leaf);
                [info.eax, info.ebx, info.ecx, info.edx]
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
            })
            .collect::<Vec<_>>();
        let name = String::from_utf8_lossy(&name);
        let name = name.trim_matches(char::from(0)).trim();
        if !name.is_empty() {
            return name.into();
        }
    }
    std::env::consts::ARCH.into()
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
fn cpu_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = sysctl("machdep.cpu.brand_string") {
        return name;
    }
    std::env::consts::ARCH.into()
}

#[cfg(windows)]
fn system_memory() -> Option<Memory> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // Windows writes the current physical-memory totals to this initialized structure.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    (ok && status.ullTotalPhys > 0).then_some(Memory {
        total: status.ullTotalPhys,
        available: Some(status.ullAvailPhys),
    })
}

#[cfg(target_os = "macos")]
fn sysctl(key: &str) -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", key])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(target_os = "macos")]
fn system_memory() -> Option<Memory> {
    let total: u64 = sysctl("hw.memsize")?.parse().ok()?;
    let available = free_macos_memory();
    Some(Memory { total, available })
}

#[cfg(target_os = "macos")]
fn free_macos_memory() -> Option<u64> {
    let output = std::process::Command::new("/usr/bin/vm_stat")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stats = String::from_utf8_lossy(&output.stdout);
    let page_size: u64 = stats
        .lines()
        .next()?
        .split_once("page size of ")?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    // Allow for some reclaimable inactive pages without assuming they're all clean.
    let pages = |key: &str| -> Option<u64> {
        stats
            .lines()
            .find_map(|line| line.strip_prefix(key))?
            .trim()
            .trim_end_matches('.')
            .parse()
            .ok()
    };
    let reusable = pages("Pages free:")? + pages("Pages inactive:").unwrap_or(0) / 2;
    Some(reusable.saturating_mul(page_size))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_memory() -> Option<Memory> {
    None
}

#[cfg(windows)]
fn graphics() -> Vec<Gpu> {
    let mut cuda = nvidia::devices();
    let vulkan = vulkan::devices().unwrap_or_default();
    let other = vulkan
        .into_iter()
        .filter(|gpu| {
            !cuda
                .iter()
                .any(|device| device.name.eq_ignore_ascii_case(&gpu.name))
        })
        .collect::<Vec<_>>();
    cuda.extend(other);
    cuda
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn graphics() -> Vec<Gpu> {
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};
    let Some(device) = MTLCreateSystemDefaultDevice() else {
        return vec![];
    };
    let memory = device.recommendedMaxWorkingSetSize();
    vec![Gpu {
        name: device.name().to_string(),
        backend: Backend::Metal,
        memory: (memory > 0).then_some(Memory {
            total: memory,
            available: None,
        }),
        shared: true,
        fp16: true,
    }]
}

#[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
fn graphics() -> Vec<Gpu> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(total: u64, available: u64) -> Memory {
        Memory {
            total: total * GIB,
            available: Some(available * GIB),
        }
    }

    fn machine(ram_available: u64, gpus: Vec<Gpu>) -> Hardware {
        Hardware {
            cpu_name: String::new(),
            threads: 12,
            cpu_features: CpuFeatures::detect(),
            ram: Some(memory(32, ram_available)),
            gpus,
        }
    }

    fn gpu(backend: Backend, shared: bool, available: u64) -> Gpu {
        Gpu {
            name: String::new(),
            backend,
            shared,
            fp16: true,
            memory: Some(memory(16, available)),
        }
    }

    const NEED: Option<MemoryEstimate> = Some(MemoryEstimate {
        low: 8 * GIB,
        high: 10 * GIB,
    });

    #[test]
    fn suggestions_use_available_memory_and_gpu_capabilities() {
        let mut hardware = machine(20, vec![gpu(Backend::Vulkan, false, 14)]);
        assert_eq!(hardware.advise(NEED), Advice::Vulkan);
        hardware.gpus[0].memory = Some(memory(16, 4));
        hardware.cpu_features = CpuFeatures::Basic;
        assert_eq!(hardware.advise(NEED), Advice::SlowCpu);
        hardware.ram = Some(memory(32, 5));
        assert_eq!(hardware.advise(NEED), Advice::Tight);
        hardware.ram = Some(memory(32, 7));
        hardware.gpus[0].memory = Some(memory(16, 6));
        assert_eq!(hardware.advise(NEED), Advice::Split);
        hardware.ram = Some(memory(32, 3));
        hardware.gpus[0].memory = Some(memory(16, 3));
        hardware.gpus.push(gpu(Backend::Vulkan, false, 4));
        assert_eq!(hardware.advise(NEED), Advice::TooLarge);
    }

    #[test]
    fn unified_memory_is_counted_once() {
        let mut hardware = machine(7, vec![gpu(Backend::Metal, true, 14)]);
        assert_eq!(hardware.advise(NEED), Advice::TooLarge);
        hardware.ram = Some(memory(32, 20));
        assert_eq!(hardware.advise(NEED), Advice::Metal);
        assert_eq!(hardware.advise(None), Advice::UnknownSize);
    }

    #[test]
    fn cache_estimate_grows_with_context_and_is_independent_of_weight_size_when_known() {
        let params = Some(7_000_000_000);
        let four_k = MemoryEstimate::new(Some(4 * GIB), params, 4096).unwrap();
        let eight_k = MemoryEstimate::new(Some(4 * GIB), params, 8192).unwrap();
        assert!(four_k.low > 4 * GIB && eight_k.low > four_k.low && eight_k.high > four_k.high);
        let larger_weights = MemoryEstimate::new(Some(5 * GIB), params, 4096).unwrap();
        assert_eq!(larger_weights.high - four_k.high, GIB);
        assert_eq!(MemoryEstimate::new(None, params, 8192), None);
    }
}
