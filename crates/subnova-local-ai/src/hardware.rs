use std::path::Path;

use sysinfo::{CpuRefreshKind, Disks, System};

use super::{BackendKind, GpuAdapterInfo, GpuVendor, HardwareCapabilities};

const BYTES_PER_MB: u64 = 1024 * 1024;
const DISCRETE_MIN_VRAM_MB: u64 = 512;
const DISCRETE_VRAM_HEADROOM_MB: u64 = 1228;

pub fn vendor_from_id(vendor_id: u32) -> GpuVendor {
    match vendor_id {
        0x10DE => GpuVendor::Nvidia,
        0x1002 => GpuVendor::Amd,
        0x8086 => GpuVendor::Intel,
        _ => GpuVendor::Unknown,
    }
}

pub fn has_avx2() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        false
    }
}

pub fn probe_hardware(target_disk_path: &Path) -> HardwareCapabilities {
    let mut sys = System::new();
    sys.refresh_memory();
    sys.refresh_cpu_list(CpuRefreshKind::nothing());

    let total_ram_mb = sys.total_memory() / BYTES_PER_MB;
    let available_ram_mb = sys.available_memory() / BYTES_PER_MB;
    let cpu_cores = sys.cpus().len().max(1);
    let free_disk_mb = query_free_disk_mb(target_disk_path);
    let gpus = enumerate_gpus();
    let avx2 = has_avx2();

    build_hardware_capabilities(
        gpus,
        total_ram_mb,
        available_ram_mb,
        free_disk_mb,
        cpu_cores,
        avx2,
    )
}

pub fn build_hardware_capabilities(
    gpus: Vec<GpuAdapterInfo>,
    total_ram_mb: u64,
    available_ram_mb: u64,
    free_disk_mb: u64,
    cpu_cores: usize,
    has_avx2: bool,
) -> HardwareCapabilities {
    let has_discrete = gpus.iter().any(|g| g.is_discrete && !g.is_software);
    let has_igpu = gpus.iter().any(|g| !g.is_discrete && !g.is_software);
    let is_hybrid_laptop = has_discrete && has_igpu;

    let cuda_available = gpus
        .iter()
        .any(|g| !g.is_software && g.vendor == GpuVendor::Nvidia);

    let primary_gpu = gpus
        .iter()
        .filter(|g| !g.is_software && g.is_discrete)
        .max_by_key(|g| g.dedicated_vram_mb)
        .or_else(|| {
            gpus.iter()
                .filter(|g| !g.is_software && !g.is_discrete)
                .max_by_key(|g| g.shared_system_mb)
        })
        .cloned();

    let is_cpu_only = primary_gpu.is_none();

    let usable_memory_mb = match &primary_gpu {
        Some(gpu) if gpu.is_discrete => gpu.dedicated_vram_mb.saturating_sub(DISCRETE_VRAM_HEADROOM_MB),
        Some(gpu) => gpu.shared_system_mb.min((available_ram_mb * 55) / 100),
        None => (available_ram_mb * 60) / 100,
    };

    let recommended_backend = if !is_cpu_only && cuda_available {
        BackendKind::Cuda
    } else if !is_cpu_only {
        BackendKind::Vulkan
    } else if has_avx2 {
        BackendKind::CpuAvx2
    } else {
        BackendKind::CpuNoAvx
    };

    HardwareCapabilities {
        gpus,
        primary_gpu,
        total_ram_mb,
        available_ram_mb,
        free_disk_mb,
        cpu_cores: cpu_cores.max(1),
        has_avx2,
        usable_memory_mb,
        recommended_backend,
        cuda_available,
        is_hybrid_laptop,
        is_cpu_only,
    }
}

fn query_free_disk_mb(target_disk_path: &Path) -> u64 {
    let disks = Disks::new_with_refreshed_list();
    let target_norm = normalize_path_for_prefix(target_disk_path);

    let matched = disks
        .list()
        .iter()
        .filter_map(|disk| {
            let mount_norm = normalize_path_for_prefix(disk.mount_point());
            if !mount_norm.is_empty() && target_norm.starts_with(&mount_norm) {
                Some((mount_norm.len(), disk.available_space() / BYTES_PER_MB))
            } else {
                None
            }
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, mb)| mb);

    if let Some(mb) = matched {
        return mb;
    }

    disks
        .list()
        .first()
        .map(|disk| disk.available_space() / BYTES_PER_MB)
        .unwrap_or(0)
}

fn normalize_path_for_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    #[cfg(windows)]
    {
        raw.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw
    }
}

#[cfg(windows)]
fn enumerate_gpus() -> Vec<GpuAdapterInfo> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
        DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
    };

    let mut adapters = Vec::new();
    let factory1: IDXGIFactory1 = match unsafe { CreateDXGIFactory1() } {
        Ok(f) => f,
        Err(_) => return adapters,
    };

    let factory6 = factory1.cast::<IDXGIFactory6>().ok();
    let mut index = 0u32;

    loop {
        let adapter_res = match &factory6 {
            Some(f6) => unsafe {
                f6.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                    index,
                    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                )
            },
            None => unsafe { factory1.EnumAdapters1(index) },
        };

        let adapter = match adapter_res {
            Ok(a) => a,
            Err(_) => break,
        };
        index = index.saturating_add(1);

        let desc = match unsafe { adapter.GetDesc1() } {
            Ok(d) => d,
            Err(_) => continue,
        };

        let name = decode_utf16_nul(&desc.Description);
        let vendor_id = desc.VendorId;
        let device_id = desc.DeviceId;
        let dedicated_vram_mb = (desc.DedicatedVideoMemory as u64) / BYTES_PER_MB;
        let shared_system_mb = (desc.SharedSystemMemory as u64) / BYTES_PER_MB;
        let is_software = (desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0;
        let is_discrete = !is_software && dedicated_vram_mb >= DISCRETE_MIN_VRAM_MB;

        adapters.push(GpuAdapterInfo {
            name,
            vendor: vendor_from_id(vendor_id),
            vendor_id,
            device_id,
            dedicated_vram_mb,
            shared_system_mb,
            is_discrete,
            is_software,
        });
    }

    adapters
}

#[cfg(not(windows))]
fn enumerate_gpus() -> Vec<GpuAdapterInfo> {
    Vec::new()
}

#[cfg(windows)]
fn decode_utf16_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(
        name: &str,
        vendor: GpuVendor,
        vendor_id: u32,
        dedicated_vram_mb: u64,
        shared_system_mb: u64,
        is_discrete: bool,
        is_software: bool,
    ) -> GpuAdapterInfo {
        GpuAdapterInfo {
            name: name.to_string(),
            vendor,
            vendor_id,
            device_id: 0x1234,
            dedicated_vram_mb,
            shared_system_mb,
            is_discrete,
            is_software,
        }
    }

    #[test]
    fn hybrid_laptop_prefers_discrete_nvidia_and_sets_flags() {
        let gpus = vec![
            gpu(
                "Intel Iris Xe Graphics",
                GpuVendor::Intel,
                0x8086,
                128,
                8192,
                false,
                false,
            ),
            gpu(
                "NVIDIA GeForce RTX 4060 Laptop GPU",
                GpuVendor::Nvidia,
                0x10DE,
                8188,
                8192,
                true,
                false,
            ),
            gpu(
                "Microsoft Basic Render Driver",
                GpuVendor::Unknown,
                0x1414,
                0,
                8192,
                false,
                true,
            ),
        ];

        let hw = build_hardware_capabilities(gpus, 16384, 12000, 15000, 16, true);
        assert!(hw.is_hybrid_laptop);
        assert!(hw.cuda_available);
        assert!(!hw.is_cpu_only);
        assert_eq!(hw.recommended_backend, BackendKind::Cuda);
        assert_eq!(hw.usable_memory_mb, 8188 - 1228);
        assert_eq!(hw.free_disk_mb, 15000);
        assert_eq!(
            hw.primary_gpu.as_ref().map(|g| g.vendor),
            Some(GpuVendor::Nvidia)
        );
    }

    #[test]
    fn cpu_only_uses_avx2_or_no_avx_fallback() {
        let sw_only = vec![gpu(
            "Microsoft Basic Render Driver",
            GpuVendor::Unknown,
            0x1414,
            0,
            4096,
            false,
            true,
        )];

        let hw_avx2 = build_hardware_capabilities(sw_only.clone(), 8192, 5000, 2048, 4, true);
        assert!(hw_avx2.is_cpu_only);
        assert!(!hw_avx2.cuda_available);
        assert!(!hw_avx2.is_hybrid_laptop);
        assert_eq!(hw_avx2.recommended_backend, BackendKind::CpuAvx2);
        assert_eq!(hw_avx2.usable_memory_mb, 3000);
        assert_eq!(hw_avx2.free_disk_mb, 2048);

        let hw_no_avx = build_hardware_capabilities(sw_only, 8192, 5000, 1024, 4, false);
        assert!(hw_no_avx.is_cpu_only);
        assert_eq!(hw_no_avx.recommended_backend, BackendKind::CpuNoAvx);
    }

    #[test]
    fn igpu_usable_memory_uses_min_of_shared_and_55_percent_ram() {
        let gpus = vec![gpu(
            "AMD Radeon Graphics",
            GpuVendor::Amd,
            0x1002,
            256,
            8192,
            false,
            false,
        )];

        let hw = build_hardware_capabilities(gpus, 16384, 10000, 50000, 8, true);
        assert!(!hw.is_cpu_only);
        assert!(!hw.is_hybrid_laptop);
        assert!(!hw.cuda_available);
        assert_eq!(hw.recommended_backend, BackendKind::Vulkan);
        assert_eq!(hw.usable_memory_mb, 5500);
    }

    #[test]
    fn vendor_ids_map_correctly() {
        assert_eq!(vendor_from_id(0x10DE), GpuVendor::Nvidia);
        assert_eq!(vendor_from_id(0x1002), GpuVendor::Amd);
        assert_eq!(vendor_from_id(0x8086), GpuVendor::Intel);
        assert_eq!(vendor_from_id(0x1414), GpuVendor::Unknown);
    }

    #[test]
    fn nvidia_gpu_recommends_cuda() {
        let gpus = vec![gpu(
            "NVIDIA GeForce RTX 4090",
            GpuVendor::Nvidia,
            0x10DE,
            24564,
            16384,
            true,
            false,
        )];

        let hw = build_hardware_capabilities(gpus, 32768, 24000, 50000, 16, true);
        assert!(!hw.is_cpu_only);
        assert!(hw.cuda_available);
        assert_eq!(hw.recommended_backend, BackendKind::Cuda);
    }

    #[test]
    fn amd_and_intel_gpus_recommend_vulkan() {
        let amd_gpus = vec![gpu(
            "AMD Radeon RX 7900 XTX",
            GpuVendor::Amd,
            0x1002,
            24576,
            16384,
            true,
            false,
        )];
        let hw_amd = build_hardware_capabilities(amd_gpus, 32768, 24000, 50000, 16, true);
        assert!(!hw_amd.is_cpu_only);
        assert!(!hw_amd.cuda_available);
        assert_eq!(hw_amd.recommended_backend, BackendKind::Vulkan);

        let intel_gpus = vec![gpu(
            "Intel Arc A770",
            GpuVendor::Intel,
            0x8086,
            16384,
            16384,
            true,
            false,
        )];
        let hw_intel = build_hardware_capabilities(intel_gpus, 32768, 24000, 50000, 16, true);
        assert!(!hw_intel.is_cpu_only);
        assert!(!hw_intel.cuda_available);
        assert_eq!(hw_intel.recommended_backend, BackendKind::Vulkan);
    }

    #[test]
    fn no_gpu_recommends_cpu_backend() {
        let hw_avx2 = build_hardware_capabilities(Vec::new(), 8192, 5000, 2048, 4, true);
        assert!(hw_avx2.is_cpu_only);
        assert!(!hw_avx2.cuda_available);
        assert_eq!(hw_avx2.recommended_backend, BackendKind::CpuAvx2);

        let hw_no_avx = build_hardware_capabilities(Vec::new(), 8192, 5000, 2048, 4, false);
        assert!(hw_no_avx.is_cpu_only);
        assert!(!hw_no_avx.cuda_available);
        assert_eq!(hw_no_avx.recommended_backend, BackendKind::CpuNoAvx);
    }
}
