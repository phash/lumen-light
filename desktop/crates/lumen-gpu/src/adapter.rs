//! Kurzbeschreibung des Adapters (Ruling 22): gemeinsam fuer `lumen-bench`
//! (Gate) und die App (Software-Hinweis, Diagnose).

use crate::Gpu;

/// Namensteile von Software-Adaptern (WARP, Mesa llvmpipe/lavapipe,
/// SwiftShader). Manche melden `DeviceType::IntegratedGpu` oder `Other`,
/// deshalb zusaetzlich zum Geraetetyp.
const SOFTWARE_NAMEN: [&str; 4] = [
    "llvmpipe",
    "lavapipe",
    "SwiftShader",
    "Microsoft Basic Render Driver",
];

/// `true` fuer Software-Adapter: `DeviceType::Cpu` oder ein bekannter Name.
/// Dort gilt `core_p95` nicht (nur Funktion, Plugin-Spec).
pub fn is_software_adapter(info: &wgpu::AdapterInfo) -> bool {
    info.device_type == wgpu::DeviceType::Cpu
        || SOFTWARE_NAMEN.iter().any(|n| info.name.contains(n))
}

/// Adapter, auf dem gemessen bzw. gerendert wird.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterSummary {
    pub name: String,
    pub device_type: wgpu::DeviceType,
    pub backend: wgpu::Backend,
    /// Ergebnis von `is_software_adapter`.
    pub software: bool,
}

impl From<&wgpu::AdapterInfo> for AdapterSummary {
    fn from(info: &wgpu::AdapterInfo) -> Self {
        AdapterSummary {
            name: info.name.clone(),
            device_type: info.device_type,
            backend: info.backend,
            software: is_software_adapter(info),
        }
    }
}

impl Gpu {
    /// Kurzbeschreibung des Adapters dieses Geraets.
    pub fn adapter_summary(&self) -> AdapterSummary {
        AdapterSummary::from(&self.adapter_info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, typ: wgpu::DeviceType, backend: wgpu::Backend) -> wgpu::AdapterInfo {
        let mut i = wgpu::AdapterInfo::new(typ, backend);
        i.name = name.to_string();
        i
    }

    #[test]
    fn software_adapter_erkannt() {
        let gpu = wgpu::DeviceType::IntegratedGpu;
        for (name, typ, software) in [
            ("Microsoft Basic Render Driver", gpu, true),
            ("llvmpipe (LLVM 21.1.0, 256 bits)", gpu, true),
            ("lavapipe", gpu, true),
            ("SwiftShader Device (Subzero)", gpu, true),
            ("irgendein Name", wgpu::DeviceType::Cpu, true),
            ("AMD Radeon 680M (RADV REMBRANDT)", gpu, false),
            ("Intel(R) UHD Graphics 630 (CFL GT2)", gpu, false),
        ] {
            assert_eq!(
                is_software_adapter(&info(name, typ, wgpu::Backend::Vulkan)),
                software,
                "{name}"
            );
        }
    }

    #[test]
    fn zusammenfassung_aus_info() {
        let s = AdapterSummary::from(&info(
            "Intel(R) UHD Graphics 630 (CFL GT2)",
            wgpu::DeviceType::IntegratedGpu,
            wgpu::Backend::Vulkan,
        ));
        assert_eq!(
            s,
            AdapterSummary {
                name: "Intel(R) UHD Graphics 630 (CFL GT2)".to_string(),
                device_type: wgpu::DeviceType::IntegratedGpu,
                backend: wgpu::Backend::Vulkan,
                software: false,
            }
        );
        let warp = AdapterSummary::from(&info(
            "Microsoft Basic Render Driver",
            wgpu::DeviceType::Cpu,
            wgpu::Backend::Dx12,
        ));
        assert_eq!(
            (warp.backend, warp.device_type, warp.software),
            (wgpu::Backend::Dx12, wgpu::DeviceType::Cpu, true)
        );
    }
}
