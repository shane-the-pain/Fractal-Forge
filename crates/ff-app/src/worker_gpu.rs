// SPDX-License-Identifier: GPL-3.0-or-later

//! The GPU device that background threads render with.
//!
//! Exports, movies, thumbnails, the evolver and the Showcase's zoom ladder
//! render on threads of their own. They use a second device on the
//! window's adapter, not the window's device: wgpu 30 cannot reconfigure
//! the window's surface, which it does on every resize, while another
//! thread submits work to the device that presents it. The reconfigure
//! fails ("Failed to wait for GPU to come idle") and the app stops. What
//! the threads make comes back as pixels or records on the CPU.

use eframe::egui_wgpu::{self, wgpu};

/// The background device of one window's render state.
#[derive(Clone)]
struct Worker {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

/// The device and queue for background renders on `rs`'s adapter, made the
/// first time they are asked for (call it on the UI thread). Falls back to
/// `rs`'s own device, and says so in the log, if the adapter will not make a
/// second one.
pub fn of(rs: &egui_wgpu::RenderState) -> (wgpu::Device, wgpu::Queue) {
    if let Some(w) = rs.renderer.read().callback_resources.get::<Worker>() {
        return (w.device.clone(), w.queue.clone());
    }
    let worker = match ff_render::request_worker_device(&rs.adapter, &rs.device) {
        Ok((device, queue)) => Worker { device, queue },
        Err(e) => {
            log::warn!(
                "background renders share the window's GPU device ({e}); \
                 resizing the window while one runs may fail"
            );
            Worker {
                device: rs.device.clone(),
                queue: rs.queue.clone(),
            }
        }
    };
    rs.renderer
        .write()
        .callback_resources
        .insert(worker.clone());
    (worker.device, worker.queue)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eframe::egui::mutex::RwLock;

    use super::*;

    #[test]
    fn workers_get_a_device_of_their_own_once() {
        let Some(gpu) = crate::test_gpu::gpu() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        let rs = egui_wgpu::RenderState {
            adapter: gpu.adapter.clone(),
            available_adapters: vec![gpu.adapter.clone()],
            instance: gpu.instance.clone(),
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
            target_format: format,
            renderer: Arc::new(RwLock::new(renderer)),
        };
        let (device, queue) = of(&rs);
        assert!(device != rs.device && queue != rs.queue);
        assert_eq!(device.limits(), rs.device.limits());
        assert_eq!(device.features(), rs.device.features());
        let (again, _) = of(&rs);
        assert!(again == device, "made once");
    }
}
