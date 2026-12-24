use crate::RenderError;
use parking_lot::Mutex;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A shared wgpu device. Clones share it.
#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// Opens the fastest adapter, without a window: DX12 before Vulkan on Windows, Metal on macOS, Vulkan on
    /// Linux. A software adapter is the last resort. `WGPU_BACKEND` and `WGPU_ADAPTER_NAME` override the choice.
    pub fn headless() -> Result<Self, RenderError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        desc.backends = desc
            .backends
            .intersection(wgpu::Backends::PRIMARY.difference(wgpu::Backends::BROWSER_WEBGPU));
        let backends = desc.backends;
        let instance = wgpu::Instance::new(desc);
        let mut adapters = pollster::block_on(instance.enumerate_adapters(backends));
        if let Ok(name) = std::env::var("WGPU_ADAPTER_NAME") {
            let name = name.to_lowercase();
            adapters.retain(|a| a.get_info().name.to_lowercase().contains(&name));
        }
        adapters.sort_by_key(|a| {
            let i = a.get_info();
            rank(i.device_type, i.backend)
        });
        let mut why = String::from("nenhum adaptador encontrado");
        for adapter in adapters {
            let info = adapter.get_info();
            match pollster::block_on(adapter.request_device(&device_descriptor(&adapter))) {
                Ok((device, queue)) => {
                    // The default handler panics, and a driver's error must not take the application down.
                    device.on_uncaptured_error(Arc::new(|e| tracing::error!(target: "takeo_render", "{e}")));
                    tracing::info!(name = %info.name, backend = ?info.backend, "adaptador de vídeo");
                    return Ok(Self { device, queue });
                }
                Err(e) => {
                    tracing::warn!(name = %info.name, "adaptador recusado: {e}");
                    why = format!("{}: {e}", info.name);
                }
            }
        }
        Err(RenderError::NoGpu(why))
    }
    /// Draws what `Renderer::render` prepared. When windows are drawn with the same device, only their thread may: wgpu
    /// cannot configure one, as it does each time one opens or changes its size, while another thread goes on submitting,
    /// and the program would end there.
    pub fn submit(&self, commands: wgpu::CommandBuffer) -> Result<(), RenderError> {
        let scopes = Scopes::open(&self.device);
        self.queue.submit([commands]);
        scopes.close()
    }
}

/// The default limits are enough, except for big textures: a 6K recording must fit when the adapter allows it.
fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let max = adapter.limits();
    wgpu::DeviceDescriptor {
        label: Some("takeo"),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: max.max_texture_dimension_2d.min(16384),
            max_buffer_size: max.max_buffer_size,
            ..wgpu::Limits::default()
        }
        .or_worse_values_from(&max),
        ..Default::default()
    }
}

/// Lower is better. The kind of adapter counts more than the API: a real GPU under Vulkan beats WARP under DX12.
fn rank(kind: wgpu::DeviceType, backend: wgpu::Backend) -> (u8, u8) {
    use wgpu::{Backend, DeviceType};
    let kind = match kind {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::VirtualGpu | DeviceType::Other => 2,
        DeviceType::Cpu => 3,
    };
    let backend = match backend {
        Backend::Metal | Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        _ => 2,
    };
    (kind, backend)
}

/// Whether a device stopped working: driver reset, graphics card removed.
///
/// A device tells only the last callback it was given, and devices of different instances may compare as equal, so
/// renderers cannot look up a flag they would share. Instead, one whose callback was replaced registers it again; a
/// device that is already lost tells the new one too.
pub(crate) struct LostFlag(Mutex<Arc<Watch>>);
#[derive(Default)]
struct Watch {
    lost: AtomicBool,
    replaced: AtomicBool,
}
struct Callback(Arc<Watch>);
impl Drop for Callback {
    fn drop(&mut self) {
        self.0.replaced.store(true, Ordering::Release);
    }
}

impl LostFlag {
    pub fn watch(device: &wgpu::Device) -> Self {
        Self(Mutex::new(register(device)))
    }
    /// Gives wgpu the chance to report a loss, which it otherwise only does while something waits.
    pub fn poll(&self, gpu: &Gpu) -> Result<(), RenderError> {
        self.check()?;
        {
            let mut watch = self.0.lock();
            if watch.replaced.load(Ordering::Acquire) {
                *watch = register(&gpu.device);
            }
        }
        self.wait(gpu, wgpu::PollType::Poll)
    }
    /// `Device::poll` that returns an error when the device is lost.
    pub fn wait(&self, gpu: &Gpu, what: wgpu::PollType) -> Result<(), RenderError> {
        // wgpu panics here, and only here, when the driver itself says that the device is gone.
        let polled = catch_unwind(AssertUnwindSafe(|| gpu.device.poll(what)));
        let Ok(polled) = polled else {
            self.0.lock().lost.store(true, Ordering::Release);
            return Err(RenderError::DeviceLost);
        };
        self.check()?;
        polled.map_err(|e| RenderError::Gpu(format!("a placa de vídeo não respondeu: {e}")))?;
        Ok(())
    }
    pub fn check(&self) -> Result<(), RenderError> {
        if self.0.lock().lost.load(Ordering::Acquire) {
            return Err(RenderError::DeviceLost);
        }
        Ok(())
    }
}
fn register(device: &wgpu::Device) -> Arc<Watch> {
    let watch = Arc::new(Watch::default());
    let callback = Callback(watch.clone());
    device.set_device_lost_callback(move |reason, message| {
        tracing::error!(?reason, message, "a placa de vídeo parou de responder");
        callback.0.lost.store(true, Ordering::Release);
    });
    watch
}

/// Errors raised by wgpu on this thread while it is alive, instead of its panicking default.
pub(crate) struct Scopes(Vec<wgpu::ErrorScopeGuard>);
impl Scopes {
    pub fn open(device: &wgpu::Device) -> Self {
        use wgpu::ErrorFilter::*;
        Self(
            [Validation, OutOfMemory, Internal]
                .map(|f| device.push_error_scope(f))
                .into(),
        )
    }
    pub fn close(mut self) -> Result<(), RenderError> {
        let mut first = None;
        while let Some(scope) = self.0.pop() {
            first = pollster::block_on(scope.pop()).or(first);
        }
        match first {
            None => Ok(()),
            Some(wgpu::Error::OutOfMemory { .. }) => {
                Err(RenderError::Gpu("a memória da placa de vídeo acabou".into()))
            }
            Some(e) => Err(RenderError::Gpu(format!("erro da placa de vídeo: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::{Backend, DeviceType};

    #[test]
    fn adapters_are_tried_in_the_right_order() {
        let mut v = [
            (DeviceType::Cpu, Backend::Dx12),
            (DeviceType::IntegratedGpu, Backend::Dx12),
            (DeviceType::DiscreteGpu, Backend::Vulkan),
            (DeviceType::DiscreteGpu, Backend::Dx12),
        ];
        v.sort_by_key(|&(k, b)| rank(k, b));
        assert_eq!(v[0], (DeviceType::DiscreteGpu, Backend::Dx12));
        assert_eq!(v[1], (DeviceType::DiscreteGpu, Backend::Vulkan));
        assert_eq!(v[3].0, DeviceType::Cpu);
    }
}
