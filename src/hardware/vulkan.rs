use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

use ash::{Entry, Instance, vk};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use super::{Gpu, Memory};
use crate::story::Backend;

pub fn devices() -> Option<Vec<Gpu>> {
    // Load the optional system driver from its absolute location.
    let mut system_dir = [0u16; 260];
    let length =
        unsafe { GetSystemDirectoryW(system_dir.as_mut_ptr(), system_dir.len() as u32) } as usize;
    if length == 0 || length >= system_dir.len() {
        return None;
    }
    let loader = PathBuf::from(OsString::from_wide(&system_dir[..length])).join("vulkan-1.dll");
    let entry = unsafe { Entry::load_from(loader) }.ok()?;
    let loader_version = unsafe { entry.try_enumerate_instance_version() }.ok()??;
    if loader_version < vk::API_VERSION_1_2 {
        return None;
    }
    let app_info = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_2);
    let info = vk::InstanceCreateInfo::default().application_info(&app_info);
    let instance = unsafe { entry.create_instance(&info, None) }.ok()?;
    let devices = unsafe { instance.enumerate_physical_devices() }
        .ok()
        .map(|devices| {
            devices
                .into_iter()
                .filter_map(|device| read_gpu(&instance, device))
                .collect()
        });
    unsafe { instance.destroy_instance(None) };
    devices
}

fn read_gpu(instance: &Instance, device: vk::PhysicalDevice) -> Option<Gpu> {
    // Every device passed here was enumerated from this instance; no logical device
    // or GPU allocation is needed to query its capabilities.
    let properties = unsafe { instance.get_physical_device_properties(device) };
    let shared = match properties.device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => false,
        vk::PhysicalDeviceType::INTEGRATED_GPU | vk::PhysicalDeviceType::VIRTUAL_GPU => true,
        _ => return None,
    };
    if properties.api_version < vk::API_VERSION_1_2
        || !unsafe { instance.get_physical_device_queue_family_properties(device) }
            .iter()
            .any(|queue| queue.queue_flags.contains(vk::QueueFlags::COMPUTE))
    {
        return None;
    }
    let mut storage = vk::PhysicalDeviceVulkan11Features::default();
    let mut compute = vk::PhysicalDeviceVulkan12Features::default();
    let mut features = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut storage)
        .push_next(&mut compute);
    unsafe { instance.get_physical_device_features2(device, &mut features) };
    let budget_supported = unsafe { instance.enumerate_device_extension_properties(device) }
        .ok()
        .is_some_and(|extensions| {
            extensions.iter().any(|extension| {
                extension
                    .extension_name_as_c_str()
                    .is_ok_and(|name| name == ash::ext::memory_budget::NAME)
            })
        });
    let memory = (!shared)
        .then(|| device_memory(instance, device, budget_supported))
        .flatten();
    Some(Gpu {
        name: properties
            .device_name_as_c_str()
            .ok()?
            .to_string_lossy()
            .into_owned(),
        backend: Backend::Vulkan,
        memory,
        shared,
        fp16: compute.shader_float16 == vk::TRUE && storage.storage_buffer16_bit_access == vk::TRUE,
    })
}

fn device_memory(
    instance: &Instance,
    device: vk::PhysicalDevice,
    budget_supported: bool,
) -> Option<Memory> {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default();
    if budget_supported {
        properties = properties.push_next(&mut budget);
    }
    unsafe { instance.get_physical_device_memory_properties2(device, &mut properties) };
    let heaps = properties.memory_properties.memory_heaps_as_slice();
    let (index, heap) = heaps
        .iter()
        .enumerate()
        .filter(|(_, heap)| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) && heap.size > 0)
        .max_by_key(|(_, heap)| heap.size)?;
    Some(Memory {
        total: heap.size,
        available: (budget_supported && budget.heap_budget[index] > 0).then(|| {
            budget.heap_budget[index]
                .saturating_sub(budget.heap_usage[index])
                .min(heap.size)
        }),
    })
}
