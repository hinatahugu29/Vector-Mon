//! 描画に使う GPU の方式を選ぶ。
//!
//! Windows では DirectX 12 を先に使う。何も決めないと Vulkan が選ばれ、Intel の内蔵 GPU で、
//! 画面を描き直すたびに真っ黒なコマが混ざってちらついた（同じ絵を描き続けて画面を連続で撮り、確かめた）。
//! 環境変数 `WGPU_BACKEND`（vulkan・dx12・gl）を書けば、その方式だけから選ぶ。

use std::sync::Arc;

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
use eframe::wgpu::{Backend, DeviceType};

pub fn options() -> WgpuConfiguration {
    let mut c = WgpuConfiguration::default();
    if cfg!(target_os = "windows")
        && let WgpuSetup::CreateNew(setup) = &mut c.wgpu_setup
    {
        setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            adapters
                .iter()
                .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                .min_by_key(|a| {
                    let i = a.get_info();
                    rank(i.backend, i.device_type)
                })
                .cloned()
                .ok_or_else(|| "描画に使える GPU が見つかりません".to_string())
        }));
    }
    c
}

/// 小さいほど先に選ぶ。ソフトウェア描画は、ほかに何もないときだけ。
fn rank(backend: Backend, device: DeviceType) -> (bool, u8, u8) {
    let b = match backend {
        Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        _ => 2,
    };
    let d = match device {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        _ => 2,
    };
    (device == DeviceType::Cpu, b, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directx_comes_first_and_software_last() {
        let mut v = [
            (Backend::Dx12, DeviceType::Cpu),
            (Backend::Vulkan, DeviceType::DiscreteGpu),
            (Backend::Gl, DeviceType::IntegratedGpu),
            (Backend::Dx12, DeviceType::IntegratedGpu),
            (Backend::Dx12, DeviceType::DiscreteGpu),
        ];
        v.sort_by_key(|(b, d)| rank(*b, *d));
        assert_eq!(
            v,
            [
                (Backend::Dx12, DeviceType::DiscreteGpu),
                (Backend::Dx12, DeviceType::IntegratedGpu),
                (Backend::Vulkan, DeviceType::DiscreteGpu),
                (Backend::Gl, DeviceType::IntegratedGpu),
                (Backend::Dx12, DeviceType::Cpu),
            ]
        );
    }
}
