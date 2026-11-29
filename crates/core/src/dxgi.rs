//! Capture layar via GPU (DXGI Desktop Duplication API).
//! Jauh lebih cepat daripada GDI BitBlt (±1–4 ms vs ±35 ms di layar 1440p) dan
//! tidak memakan CPU sama sekali saat layar diam (frame hanya datang jika ada perubahan).

use anyhow::{anyhow, Result};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};

pub struct DxgiCapturer {
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    pub width: usize,
    pub height: usize,
}

// Hanya dipakai dari 1 thread capture per sesi
unsafe impl Send for DxgiCapturer {}

pub enum Grab {
    /// Ada frame baru dan sudah disalin ke buffer
    NewFrame,
    /// Layar tidak berubah sejak frame terakhir
    NoChange,
}

impl DxgiCapturer {
    /// Buka duplikasi layar utama (monitor yang posisinya di 0,0)
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut i = 0;
            while let Ok(adapter) = factory.EnumAdapters1(i) {
                i += 1;
                let mut j = 0;
                while let Ok(output) = adapter.EnumOutputs(j) {
                    j += 1;
                    let Ok(desc) = output.GetDesc() else { continue };
                    let r = desc.DesktopCoordinates;
                    if !desc.AttachedToDesktop.as_bool() || r.left != 0 || r.top != 0 {
                        continue;
                    }
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                        && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
                    {
                        return Err(anyhow!("layar diputar, pakai GDI"));
                    }
                    let output1: IDXGIOutput1 = output.cast()?;
                    return Self::open(&adapter, &output1);
                }
            }
            Err(anyhow!("monitor utama tidak ditemukan untuk DXGI"))
        }
    }

    fn open(adapter: &IDXGIAdapter1, output: &IDXGIOutput1) -> Result<Self> {
        unsafe { Self::open_inner(adapter, output) }
    }

    unsafe fn open_inner(adapter: &IDXGIAdapter1, output: &IDXGIOutput1) -> Result<Self> {
      unsafe {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.ok_or_else(|| anyhow!("D3D11 device null"))?;
        let context = context.ok_or_else(|| anyhow!("D3D11 context null"))?;

        let dup = output.DuplicateOutput(&device)?;
        let dd = dup.GetDesc();
        let width = dd.ModeDesc.Width as usize;
        let height = dd.ModeDesc.Height as usize;

        let desc = D3D11_TEXTURE2D_DESC {
            Width: width as u32,
            Height: height as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.ok_or_else(|| anyhow!("staging texture null"))?;

        Ok(Self {
            _device: device,
            context,
            dup,
            staging,
            width,
            height,
        })
      }
    }

    /// Ambil frame berikutnya (menunggu maks. `timeout_ms`). Jika ada frame baru,
    /// pikselnya (BGRA top-down, rapat tanpa padding) disalin ke `out`.
    pub fn grab(&mut self, timeout_ms: u32, out: &mut [u8]) -> Result<Grab> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res: Option<IDXGIResource> = None;
            if let Err(e) = self.dup.AcquireNextFrame(timeout_ms, &mut info, &mut res) {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(Grab::NoChange);
                }
                if e.code() == DXGI_ERROR_ACCESS_LOST {
                    return Err(anyhow!("DXGI access lost (resolusi/desktop berubah)"));
                }
                return Err(e.into());
            }

            // LastPresentTime == 0 artinya hanya kursor yang bergerak, gambar layar sama
            let has_image = info.LastPresentTime != 0 && info.AccumulatedFrames > 0;
            let result = if has_image {
                match res.as_ref().map(|r| r.cast::<ID3D11Texture2D>()) {
                    Some(Ok(tex)) => {
                        self.context.CopyResource(&self.staging, &tex);
                        self.copy_staging(out).map(|_| Grab::NewFrame)
                    }
                    _ => Ok(Grab::NoChange),
                }
            } else {
                Ok(Grab::NoChange)
            };
            drop(res);
            let _ = self.dup.ReleaseFrame();
            result
        }
    }

    unsafe fn copy_staging(&self, out: &mut [u8]) -> Result<()> {
      unsafe {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        self.context
            .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let row = self.width * 4;
        let pitch = mapped.RowPitch as usize;
        let src = mapped.pData as *const u8;
        if pitch == row {
            std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), row * self.height);
        } else {
            for y in 0..self.height {
                std::ptr::copy_nonoverlapping(
                    src.add(y * pitch),
                    out.as_mut_ptr().add(y * row),
                    row,
                );
            }
        }
        self.context.Unmap(&self.staging, 0);
        Ok(())
      }
    }
}
