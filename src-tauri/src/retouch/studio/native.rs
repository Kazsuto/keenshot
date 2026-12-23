//! One flip chain per video child window. Only the render thread uses its D3D context.

use windows::core::{Interface, Owned, Result};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, HANDLE, HMODULE, HWND, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::System::Threading::WaitForSingleObject;

pub struct Surface {
    ready: Owned<HANDLE>,
    pub(super) buffer: ID3D11Texture2D,
    pub(super) chain: IDXGISwapChain2,
    pub(super) context: ID3D11DeviceContext,
    /// Where the image lands in the buffer. The rest keeps the calibration black.
    image: D3D11_BOX,
}

pub struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Device {
    pub fn check(&self) -> Result<()> {
        // SAFETY: The renderer owns the device throughout this call.
        unsafe { self.device.GetDeviceRemovedReason() }
    }

    pub fn new() -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: Both outputs are owned by this document's renderer.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        Ok(Self {
            device: device.ok_or(E_FAIL)?,
            context: context.ok_or(E_FAIL)?,
        })
    }

    /// Called only after dropping the last buffer and swap chain.
    pub fn release_chain(self) -> Option<Self> {
        // SAFETY: Only one render thread holds this immediate context.
        // Force deferred destruction before reusing the same child window.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            self.check().ok()?;
        }
        Some(self)
    }
}

impl Surface {
    /// The caller keeps the window alive until the surface has been dropped.
    /// `size` is the whole buffer. A smaller `image` is centred in it.
    pub fn create(gpu: &Device, child: HWND, image: (u32, u32), size: (u32, u32)) -> Result<Self> {
        let (width, height) = size;
        if image.0 == 0
            || image.1 == 0
            || image.0 > width
            || image.1 > height
            || width.max(height) > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION
        {
            return Err(E_INVALIDARG.into());
        }
        let (left, top) = ((width - image.0) / 2, (height - image.1) / 2);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..Default::default()
        };
        // SAFETY: The device and descriptor live through their calls.
        // The chain and its buffer belong to the same device as the context.
        unsafe {
            let device = &gpu.device;
            let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain: IDXGISwapChain2 = factory
                .CreateSwapChainForHwnd(device, child, &desc, None, None)?
                .cast()?;
            chain.SetMaximumFrameLatency(1)?;
            let handle = chain.GetFrameLatencyWaitableObject();
            if handle.is_invalid() {
                return Err(E_FAIL.into());
            }
            Ok(Self {
                ready: Owned::new(handle),
                buffer: chain.GetBuffer(0)?,
                chain,
                context: gpu.context.clone(),
                image: D3D11_BOX {
                    left,
                    top,
                    front: 0,
                    right: left + image.0,
                    bottom: top + image.1,
                    back: 1,
                },
            })
        }
    }

    /// True once DXGI accepts another frame. Every true pays for exactly one
    /// present, and must come before the first write to the buffer.
    pub fn wait_ready(&self, ms: u32) -> Result<bool> {
        // SAFETY: The surface owns the handle throughout the wait.
        match unsafe { WaitForSingleObject(*self.ready, ms) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(windows::core::Error::from_thread()),
        }
    }

    pub fn black_target(&self, gpu: &Device) -> Result<ID3D11RenderTargetView> {
        let mut target = None;
        // SAFETY: The chain's buffer was created for render target output.
        unsafe {
            gpu.device
                .CreateRenderTargetView(&self.buffer, None, Some(&mut target))?;
        }
        Ok(target.ok_or(E_FAIL)?)
    }

    pub fn clear_black(&self, target: &ID3D11RenderTargetView) {
        // SAFETY: The render thread owns this view of the entire back buffer.
        unsafe {
            self.context
                .ClearRenderTargetView(target, &[0., 0., 0., 1.])
        };
    }

    /// Upload one top-down BGRA image, including the first, only after `wait_ready`.
    pub fn upload(&self, pixels: &[u8]) -> Result<()> {
        let area = &self.image;
        let pitch = (area.right - area.left) * 4;
        if pixels.len() != (pitch * (area.bottom - area.top)) as usize {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: The box lies inside the buffer and the slice covers it
        // at the supplied row pitch. UpdateSubresource copies it before returning.
        unsafe {
            self.context.UpdateSubresource(
                &self.buffer,
                0,
                Some(area),
                pixels.as_ptr().cast(),
                pitch,
                0,
            );
        }
        Ok(())
    }

    /// A submission ID, not confirmation that the frame reached the display.
    pub fn present(&self) -> Result<u32> {
        // SAFETY: The same render thread owns the chain and the uploaded buffer.
        unsafe {
            let status = self.chain.Present(1, DXGI_PRESENT(0));
            if status != S_OK {
                status.ok()?;
                return Err(E_FAIL.into());
            }
            self.chain.GetLastPresentCount()
        }
    }
}
