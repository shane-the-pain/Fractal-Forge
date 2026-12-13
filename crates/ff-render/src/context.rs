// SPDX-License-Identifier: GPL-3.0-or-later

//! Device creation shared by the GUI and headless tools.

use std::fmt;
use std::str::FromStr;

/// Which wgpu backend to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackendChoice {
    /// Let wgpu pick from Vulkan, Metal and DX12 (honours `WGPU_BACKEND`).
    #[default]
    Auto,
    /// Vulkan (Linux, Windows; macOS through MoltenVK if installed).
    Vulkan,
    /// Metal (macOS).
    Metal,
    /// Direct3D 12 (Windows).
    Dx12,
    /// OpenGL / GLES, a fallback for old Linux drivers.
    Gl,
}

impl BackendChoice {
    /// The wgpu backend set to try.
    pub fn backends(self) -> wgpu::Backends {
        match self {
            Self::Auto => wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY),
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Metal => wgpu::Backends::METAL,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Gl => wgpu::Backends::GL,
        }
    }
}

impl FromStr for BackendChoice {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "vulkan" | "vk" => Ok(Self::Vulkan),
            "metal" | "mtl" => Ok(Self::Metal),
            "dx12" | "d3d12" => Ok(Self::Dx12),
            "gl" | "gles" | "opengl" => Ok(Self::Gl),
            other => Err(format!(
                "unknown backend `{other}` (expected auto, vulkan, metal, dx12 or gl)"
            )),
        }
    }
}

impl fmt::Display for BackendChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::Metal => "metal",
            Self::Dx12 => "dx12",
            Self::Gl => "gl",
        })
    }
}

/// Errors from GPU setup.
#[derive(Debug)]
pub enum GpuError {
    /// No adapter matched the requested backends.
    NoAdapter {
        /// The backends that were tried.
        backends: wgpu::Backends,
        /// wgpu's explanation.
        reason: String,
    },
    /// The adapter refused to create a device.
    RequestDevice(wgpu::RequestDeviceError),
    /// The adapter cannot run compute shaders.
    NoCompute(String),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter { backends, reason } => {
                write!(f, "no GPU adapter for backends {backends:?}: {reason}")
            }
            Self::RequestDevice(e) => write!(f, "could not create GPU device: {e}"),
            Self::NoCompute(name) => write!(f, "GPU adapter `{name}` lacks compute shaders"),
        }
    }
}

impl std::error::Error for GpuError {}

/// Largest texture edge Fractal Forge asks for (16K exports are tiled anyway).
const MAX_TEXTURE_EDGE: u32 = 16_384;

/// The device descriptor Fractal Forge wants from `adapter`.
///
/// It enables timestamp queries when available, and raises the storage-buffer
/// limits to what the adapter supports so a 5K or 6K Retina canvas of 16-byte
/// records fits in one binding (the WebGPU default of 128 MiB holds 8.4 Mpx,
/// just enough for 4K UHD).
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let supported = adapter.limits();
    let base = if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_defaults()
    } else {
        wgpu::Limits::default()
    };
    let required_limits = wgpu::Limits {
        max_texture_dimension_2d: supported.max_texture_dimension_2d.min(MAX_TEXTURE_EDGE),
        max_storage_buffer_binding_size: supported.max_storage_buffer_binding_size,
        max_buffer_size: supported.max_buffer_size,
        ..base
    };
    let required_features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    wgpu::DeviceDescriptor {
        label: Some("fractal-forge device"),
        required_features,
        required_limits,
        ..Default::default()
    }
}

/// A wgpu instance, adapter, device and queue created without a window.
#[derive(Debug)]
pub struct GpuContext {
    /// The instance.
    pub instance: wgpu::Instance,
    /// The chosen adapter.
    pub adapter: wgpu::Adapter,
    /// The device.
    pub device: wgpu::Device,
    /// The queue.
    pub queue: wgpu::Queue,
}

/// A second device on `adapter` with the features and limits of `like`, for
/// threads that render in the background.
///
/// wgpu 30 cannot reconfigure a window's surface while another thread submits
/// work to the device that presents it: `Surface::configure`, which runs on
/// every resize of the window, fails with "Failed to wait for GPU to come
/// idle", and an uncaught wgpu error is fatal. Work on a device of its own
/// never holds the window's up. (wgpu 31 no longer fails there.)
pub fn request_worker_device(
    adapter: &wgpu::Adapter,
    like: &wgpu::Device,
) -> Result<(wgpu::Device, wgpu::Queue), GpuError> {
    let desc = wgpu::DeviceDescriptor {
        label: Some("fractal-forge background device"),
        required_features: like.features(),
        required_limits: like.limits(),
        ..Default::default()
    };
    pollster::block_on(adapter.request_device(&desc)).map_err(GpuError::RequestDevice)
}

impl GpuContext {
    /// Creates a headless context on the best adapter for `choice`.
    pub fn new_headless(choice: BackendChoice) -> Result<Self, GpuError> {
        pollster::block_on(Self::new_headless_async(choice))
    }

    async fn new_headless_async(choice: BackendChoice) -> Result<Self, GpuError> {
        let backends = choice.backends();
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .map_err(|e| GpuError::NoAdapter {
                backends,
                reason: e.to_string(),
            })?;
        let info = adapter.get_info();
        if !adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            return Err(GpuError::NoCompute(info.name));
        }
        let (device, queue) = adapter
            .request_device(&device_descriptor(&adapter))
            .await
            .map_err(GpuError::RequestDevice)?;
        log::info!(
            "GPU: {} ({:?}, {:?})",
            info.name,
            info.backend,
            info.device_type
        );
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// "Adapter name · Backend", as shown in the status bar.
    pub fn summary(&self) -> String {
        adapter_summary(&self.adapter.get_info())
    }

    /// Blocks until all submitted GPU work is done.
    pub fn wait_idle(&self) {
        if let Err(e) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            log::warn!("device poll failed: {e}");
        }
    }
}

/// "Adapter name · Backend" for any adapter info.
pub fn adapter_summary(info: &wgpu::AdapterInfo) -> String {
    format!("{} · {:?}", info.name, info.backend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_round_trip() {
        for b in [
            BackendChoice::Auto,
            BackendChoice::Vulkan,
            BackendChoice::Metal,
            BackendChoice::Dx12,
            BackendChoice::Gl,
        ] {
            assert_eq!(b.to_string().parse::<BackendChoice>(), Ok(b));
        }
        assert_eq!("D3D12".parse(), Ok(BackendChoice::Dx12));
        assert!("glide".parse::<BackendChoice>().is_err());
    }

    #[test]
    fn explicit_backends_map_to_one_backend() {
        assert_eq!(BackendChoice::Metal.backends(), wgpu::Backends::METAL);
        assert_eq!(BackendChoice::Vulkan.backends(), wgpu::Backends::VULKAN);
        assert_eq!(BackendChoice::Dx12.backends(), wgpu::Backends::DX12);
    }
}
