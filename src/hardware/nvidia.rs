use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::Command,
};

use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use super::{Gpu, MIB, Memory};
use crate::story::Backend;

pub fn devices() -> Vec<Gpu> {
    let mut directory = [0u16; 260];
    // Windows writes the absolute System32 directory into this buffer.
    let length =
        unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    let system = (length > 0 && length < directory.len())
        .then(|| PathBuf::from(OsString::from_wide(&directory[..length])).join("nvidia-smi.exe"));
    let legacy = std::env::var_os("ProgramW6432")
        .map(|programs| PathBuf::from(programs).join("NVIDIA Corporation/NVSMI/nvidia-smi.exe"));
    let Some(output) = system
        .into_iter()
        .chain(legacy)
        .filter(|path| path.is_absolute() && path.is_file())
        .find_map(|path| {
            Command::new(path)
                .creation_flags(0x08000000)
                .args([
                    "--query-gpu=name,memory.total,memory.free,compute_cap,driver_version",
                    "--format=csv,noheader,nounits",
                ])
                .output()
                .ok()
                .filter(|output| output.status.success())
        })
    else {
        return Vec::new();
    };
    parse(&String::from_utf8_lossy(&output.stdout)).collect()
}

fn parse(output: &str) -> impl Iterator<Item = Gpu> + '_ {
    output.lines().filter_map(|line| {
        let mut fields = line.split(',').map(str::trim);
        let name = fields.next()?;
        let total = fields.next()?.parse::<u64>().ok()?;
        let available = fields.next()?.parse::<u64>().ok();
        let (major, minor) = fields.next()?.split_once('.')?;
        let capability = (major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?);
        let driver = fields.next()?.split('.').next()?.parse::<u32>().ok()?;
        // The pinned CUDA 12 build targets modern RTX cards, including Blackwell.
        if !name.contains("RTX") || total == 0 || capability < (7, 5) || driver < 531 {
            return None;
        }
        Some(Gpu {
            name: name.to_owned(),
            backend: Backend::Cuda,
            memory: Some(Memory {
                total: total * MIB,
                available: available.map(|free| free.min(total) * MIB),
            }),
            shared: false,
            fp16: true,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_rtx_with_a_working_driver() {
        let devices = parse(
            "NVIDIA GeForce RTX 5070, 12227, 10000, 12.0, 621.24\n\
            NVIDIA GeForce RTX 2060, 6144, 4000, 7.5, 528.80\n\
            NVIDIA GeForce GTX 1660, 6144, 4100, 7.5, 621.24\n",
        )
        .collect::<Vec<_>>();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].memory.unwrap().available, Some(10000 * MIB));
    }
}
