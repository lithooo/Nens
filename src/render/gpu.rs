//! GPU-accelerated Direct3D 11 + DXGI SwapChain1 + Direct2D + DirectWrite + Windows.UI.Composition
//! visual tree (clean swapchain surface with zero desktop backdrop capture).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, OnceLock};

pub const WM_APP_SHELF_THUMB_READY: u32 = 0x8000 + 89;

struct ShelfThumbJob {
    path: PathBuf,
    ext_upper: String,
    hwnd_raw: usize,
}

enum ShelfThumbDecoded {
    Animated(Vec<crate::render::geometry::DecodedAnimFrame>),
    Thumb(crate::render::geometry::DecodedBgraImage),
    Icon(crate::render::geometry::DecodedBgraImage),
    Empty,
}

pub enum ShelfVisual {
    Animated(ID2D1Bitmap, bool),
    Thumb(ID2D1Bitmap),
    Icon(ID2D1Bitmap),
    None,
}

struct ShelfThumbWorkerHandle {
    tx: mpsc::SyncSender<ShelfThumbJob>,
    results: Arc<Mutex<VecDeque<(PathBuf, ShelfThumbDecoded)>>>,
}

static SHELF_THUMB_WORKER: OnceLock<ShelfThumbWorkerHandle> = OnceLock::new();

fn shelf_thumb_worker() -> &'static ShelfThumbWorkerHandle {
    SHELF_THUMB_WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<ShelfThumbJob>(64);
        let results: Arc<Mutex<VecDeque<(PathBuf, ShelfThumbDecoded)>>> =
            Arc::new(Mutex::new(VecDeque::with_capacity(16)));
        let res_clone = Arc::clone(&results);
        let _ = std::thread::Builder::new()
            .name("NensShelfThumbs".into())
            .spawn(move || {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                    );
                }
                while let Ok(job) = rx.recv() {
                    let decoded = decode_shelf_visual_off_thread(&job.path, &job.ext_upper);
                    if let Ok(mut q) = res_clone.lock() {
                        if q.len() >= 64 {
                            q.pop_front();
                        }
                        q.push_back((job.path, decoded));
                    }
                    if job.hwnd_raw != 0 {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(HWND(job.hwnd_raw as *mut std::ffi::c_void)),
                                WM_APP_SHELF_THUMB_READY,
                                windows::Win32::Foundation::WPARAM(0),
                                windows::Win32::Foundation::LPARAM(0),
                            );
                        }
                    }
                }
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            });
        ShelfThumbWorkerHandle { tx, results }
    })
}

fn decode_shelf_visual_off_thread(path: &std::path::Path, ext_upper: &str) -> ShelfThumbDecoded {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or(ext_upper);
    let mut maybe_anim = is_animated_image_extension(ext);
    if !maybe_anim && ext.is_empty() {
        if let Ok(mut f) = std::fs::File::open(path) {
            use std::io::Read;
            let mut hdr = [0u8; 12];
            if f.read_exact(&mut hdr).is_ok() {
                maybe_anim = hdr.starts_with(b"GIF8")
                    || (&hdr[..4] == b"RIFF" && &hdr[8..12] == b"WEBP");
            }
        }
    }
    if maybe_anim {
        if let Some(frames) = decode_animated_image_file(path, 160, 48) {
            if frames.len() > 1 {
                return ShelfThumbDecoded::Animated(frames);
            } else if let Some(first) = frames.into_iter().next() {
                return ShelfThumbDecoded::Thumb(crate::render::geometry::DecodedBgraImage {
                    width: first.width,
                    height: first.height,
                    bgra: first.bgra,
                });
            }
        }
    }
    if is_image_extension(ext_upper) {
        if let Some(img) = crate::render::geometry::decode_scaled_thumbnail_bgra(path, 96) {
            return ShelfThumbDecoded::Thumb(img);
        }
    } else {
        let ext_low = ext_upper.trim().trim_start_matches('.').to_ascii_lowercase();
        let is_vid_or_pdf = ext_low == "pdf"
            || matches!(
                ext_low.as_str(),
                "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "3gp" | "flv"
            );
        if is_vid_or_pdf {
            if let Ok(bytes) = crate::widgets::phone_drop::extract_file_thumbnail_jpeg(path, 128) {
                if let Some(img) = crate::render::geometry::decode_bytes_to_bgra(&bytes) {
                    return ShelfThumbDecoded::Thumb(img);
                }
            }
        }
    }
    if let Some(icon) = crate::render::geometry::decode_shell_icon_bgra(path) {
        return ShelfThumbDecoded::Icon(icon);
    }
    ShelfThumbDecoded::Empty
}

static GPU_ADAPTER_DESC: OnceLock<String> = OnceLock::new();

pub fn detected_gpu_adapter_name() -> String {
    GPU_ADAPTER_DESC
        .get()
        .cloned()
        .unwrap_or_else(|| "Direct3D 11 Hardware/WARP Adapter".to_string())
}

use windows::core::{Interface, PCWSTR};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual, SpriteVisual};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE_PREMULTIPLIED;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory,
    ID2D1Factory1, ID2D1PathGeometry, ID2D1RenderTarget, ID2D1StrokeStyle,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES,
    D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_DASH,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTypography, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE,
    DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTYPE_THREAD_CURRENT,
    DQTAT_COM_STA,
};
use windows_numerics::{Vector2, Vector3};

use crate::logger;
use crate::render::geometry::{
    create_elastic_notch_path, create_floating_island_path, create_notch_path,
    create_squircle_rect_path, decode_animated_image_file, decode_bitmap_from_bytes,
    decode_scaled_thumbnail_file, extract_album_palette, extract_dominant_ambient_color,
    is_animated_image_extension, is_image_extension, load_shell_icon_bitmap,
    select_animated_frame_index, ElasticNotchDeform,
};

struct CachedAnimatedImage {
    frames: Vec<ID2D1Bitmap>,
    delays_ms: Vec<u32>,
    started_ms: u64,
}

#[allow(dead_code)]
pub struct TextStyles {
    pub title: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub bold: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub caption: IDWriteTextFormat,
    pub mono: IDWriteTextFormat,
    pub pixel: IDWriteTextFormat,
    pub hero: IDWriteTextFormat,
    pub display: IDWriteTextFormat,
    pub lyric_active: IDWriteTextFormat,
    pub ar_hero: IDWriteTextFormat,
    pub ar_title: IDWriteTextFormat,
    pub ar_body: IDWriteTextFormat,
    pub ar_caption: IDWriteTextFormat,
}

pub struct GpuRenderer {
    _dq_controller: windows::System::DispatcherQueueController,
    _compositor: Compositor,
    _desktop_target: DesktopWindowTarget,
    _root_visual: ContainerVisual,
    content_visual: SpriteVisual,

    _d3d_device: ID3D11Device,
    swap_chain: IDXGISwapChain1,
    pub d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    pub dc: ID2D1DeviceContext,
    pub target_bitmap: Option<ID2D1Bitmap1>,
    pub dwrite: IDWriteFactory,
    pub styles: TextStyles,
    pub tnum_typography: Option<IDWriteTypography>,
    pub dashed_stroke: Option<ID2D1StrokeStyle>,
    pub round_stroke: Option<ID2D1StrokeStyle>,

    pub width_px: u32,
    pub height_px: u32,
    pub dpi_scale: f32,
    pub font_scale: f32,
    pub lyrics_font_scale: f32,
    pub font_preset: crate::config::FontPreset,
    logged_present_err: bool,

    // GPU Bitmap caches
    media_art_rev: u64,
    pub media_art_bmp: Option<ID2D1Bitmap>,
    pub prev_media_art_bmp: Option<ID2D1Bitmap>,
    pub media_art_just_changed: bool,
    pub media_ambient_rgb: Option<(u8, u8, u8)>,
    pub media_palette: Option<[(u8, u8, u8); 4]>,
    pub pill_curr_bmp: Option<ID2D1Bitmap1>,
    pub pill_prev_bmp: Option<ID2D1Bitmap1>,
    pill_bmp_size: (u32, u32),
    ai_img_rev: u64,
    pub ai_img_bmp: Option<ID2D1Bitmap>,
    shelf_icons: HashMap<PathBuf, Option<ID2D1Bitmap>>,
    shelf_thumbs: HashMap<PathBuf, Option<ID2D1Bitmap>>,
    shelf_thumb_pending: HashSet<PathBuf>,
    shelf_thumb_hwnd: usize,
    clipboard_thumbs: HashMap<u64, Option<ID2D1Bitmap>>,
    phone_gallery_thumbs: HashMap<u64, Option<ID2D1Bitmap>>,
    phone_clip_thumbs: HashMap<u64, Option<ID2D1Bitmap>>,
    attachment_thumbs: HashMap<u64, Option<ID2D1Bitmap>>,
    animated_images: HashMap<PathBuf, Option<CachedAnimatedImage>>,
    lightbox_file_cache: Option<(PathBuf, Option<ID2D1Bitmap>)>,
    webcam_rev: u64,
    webcam_size: (u32, u32),
    pub webcam_bmp: Option<ID2D1Bitmap>,
    live_preview_rev: u64,
    live_preview_size: (u32, u32),
    pub live_preview_bmp: Option<ID2D1Bitmap>,
}

impl GpuRenderer {
    pub fn new(hwnd: HWND, logical_w: f32, logical_h: f32, dpi_scale: f32) -> Result<Self, String> {
        let scale = dpi_scale.clamp(1.0, 3.5);
        let width_px = ((logical_w * scale).ceil() as u32).max(16);
        let height_px = ((logical_h * scale).ceil() as u32).max(16);

        logger::info(&format!(
            "GPU init start: hwnd=0x{:X} logical={}x{} physical={}x{} dpi_scale={:.2}",
            hwnd.0 as usize, logical_w, logical_h, width_px, height_px, scale
        ));

        let dq_controller = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })
            .map_err(|e| format!("CreateDispatcherQueueController failed: {e}"))?
        };
        logger::info("WinRT DispatcherQueueController initialized");

        let compositor = Compositor::new().map_err(|e| format!("Compositor::new failed: {e}"))?;
        let desktop_interop: ICompositorDesktopInterop = compositor
            .cast()
            .map_err(|e| format!("ICompositorDesktopInterop cast failed: {e}"))?;
        let desktop_target = unsafe {
            desktop_interop
                .CreateDesktopWindowTarget(hwnd, true)
                .map_err(|e| format!("CreateDesktopWindowTarget failed: {e}"))?
        };
        logger::info("DesktopWindowTarget bound to NotchWindow HWND");

        let (d3d_device, driver_kind) = create_d3d11_device()?;
        logger::info(&format!("D3D11 device created ({driver_kind})"));

        let dxgi_device: IDXGIDevice = d3d_device
            .cast()
            .map_err(|e| format!("IDXGIDevice cast failed: {e}"))?;
        let adapter = unsafe { dxgi_device.GetAdapter() }
            .map_err(|e| format!("GetAdapter failed: {e}"))?;
        if let Ok(desc) = unsafe { adapter.GetDesc() } {
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end])
                .trim()
                .to_string();
            let vram_mb = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
            let formatted = if name.is_empty() {
                format!("{driver_kind} ({vram_mb} MB VRAM)")
            } else {
                format!("{name} ({vram_mb} MB VRAM, {driver_kind})")
            };
            let _ = GPU_ADAPTER_DESC.set(formatted);
        }
        let dxgi_factory: IDXGIFactory2 = unsafe { adapter.GetParent() }
            .map_err(|e| format!("IDXGIFactory2 GetParent failed: {e}"))?;

        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width_px,
            Height: height_px,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: windows::Win32::Graphics::Dxgi::DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };

        let swap_chain = unsafe {
            dxgi_factory
                .CreateSwapChainForComposition(&d3d_device, &swap_desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?
        };
        logger::info("DXGI composition SwapChain1 created (PREMULTIPLIED BGRA8)");

        let d2d_factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            )
            .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?
        };
        let d2d_device = unsafe {
            d2d_factory
                .CreateDevice(&dxgi_device)
                .map_err(|e| format!("D2D CreateDevice failed: {e}"))?
        };
        let dc = unsafe {
            d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("D2D CreateDeviceContext failed: {e}"))?
        };
        let target_bitmap = create_target_bitmap(&dc, &swap_chain, scale)?;
        unsafe {
            dc.SetTarget(&target_bitmap);
            dc.SetDpi(96.0 * scale, 96.0 * scale);
        }
        logger::info("Direct2D DeviceContext + DXGI target bitmap configured");

        let dwrite: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?
        };
        let styles = create_text_styles(&dwrite, 1.0, 1.0, crate::config::FontPreset::GeometricModern)?;
        let tnum_typography = unsafe {
            dwrite.CreateTypography().ok().and_then(|typo| {
                let feat = DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                };
                if typo.AddFontFeature(feat).is_ok() {
                    Some(typo)
                } else {
                    None
                }
            })
        };
        logger::info("DirectWrite TextStyles + Tabular Numerals initialized");

        let root_visual = compositor
            .CreateContainerVisual()
            .map_err(|e| format!("CreateContainerVisual failed: {e}"))?;
        root_visual
            .SetSize(Vector2::new(width_px as f32, height_px as f32))
            .map_err(|e| format!("root SetSize failed: {e}"))?;
        desktop_target
            .SetRoot(&root_visual)
            .map_err(|e| format!("desktop_target SetRoot failed: {e}"))?;

        let comp_interop: ICompositorInterop = compositor
            .cast()
            .map_err(|e| format!("ICompositorInterop cast failed: {e}"))?;
        let surface = unsafe {
            comp_interop
                .CreateCompositionSurfaceForSwapChain(&swap_chain)
                .map_err(|e| format!("CreateCompositionSurfaceForSwapChain failed: {e}"))?
        };
        let surface_brush = compositor
            .CreateSurfaceBrushWithSurface(&surface)
            .map_err(|e| format!("CreateSurfaceBrushWithSurface failed: {e}"))?;

        let content_visual = compositor
            .CreateSpriteVisual()
            .map_err(|e| format!("CreateSpriteVisual content failed: {e}"))?;
        content_visual
            .SetSize(Vector2::new(width_px as f32, height_px as f32))
            .map_err(|e| format!("content SetSize failed: {e}"))?;
        let _ = content_visual.SetOffset(Vector3::new(0.0, 0.0, 0.0));
        content_visual
            .SetBrush(&surface_brush)
            .map_err(|e| format!("content SetBrush failed: {e}"))?;

        let children = root_visual
            .Children()
            .map_err(|e| format!("Children failed: {e}"))?;
        let _ = children.InsertAtTop(&content_visual);
        logger::info("Composition visual tree assembled cleanly (swapchain surface)");

        let dashed_stroke = unsafe {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 2.0,
                dashStyle: D2D1_DASH_STYLE_DASH,
                dashOffset: 0.0,
            };
            ID2D1Factory::CreateStrokeStyle(&d2d_factory, &props, None).ok()
        };

        let round_stroke = unsafe {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 2.0,
                dashStyle: windows::Win32::Graphics::Direct2D::D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            ID2D1Factory::CreateStrokeStyle(&d2d_factory, &props, None).ok()
        };

        let gpu = Self {
            _dq_controller: dq_controller,
            _compositor: compositor,
            _desktop_target: desktop_target,
            _root_visual: root_visual,
            content_visual,
            _d3d_device: d3d_device,
            swap_chain,
            d2d_factory,
            _d2d_device: d2d_device,
            dc,
            target_bitmap: Some(target_bitmap),
            dwrite,
            styles,
            tnum_typography,
            dashed_stroke,
            round_stroke,
            width_px,
            height_px,
            dpi_scale: scale,
            font_scale: 1.0,
            lyrics_font_scale: 1.0,
            font_preset: crate::config::FontPreset::GeometricModern,
            logged_present_err: false,
            media_art_rev: 0,
            media_art_bmp: None,
            prev_media_art_bmp: None,
            media_art_just_changed: false,
            media_ambient_rgb: None,
            media_palette: None,
            pill_curr_bmp: None,
            pill_prev_bmp: None,
            pill_bmp_size: (0, 0),
            ai_img_rev: 0,
            ai_img_bmp: None,
            shelf_icons: HashMap::new(),
            shelf_thumbs: HashMap::new(),
            shelf_thumb_pending: HashSet::new(),
            shelf_thumb_hwnd: hwnd.0 as usize,
            clipboard_thumbs: HashMap::new(),
            phone_gallery_thumbs: HashMap::new(),
            phone_clip_thumbs: HashMap::new(),
            attachment_thumbs: HashMap::new(),
            animated_images: HashMap::new(),
            lightbox_file_cache: None,
            webcam_rev: 0,
            webcam_size: (0, 0),
            webcam_bmp: None,
            live_preview_rev: 0,
            live_preview_size: (0, 0),
            live_preview_bmp: None,
        };
        gpu.prewarm_text_caches();
        Ok(gpu)
    }

    /// Full DirectWrite + Direct2D GPU glyph atlas & shader warmup during startup so the
    /// very first tab expand/switch incurs zero cold shader compilation or glyph raster stalls.
    pub fn prewarm_text_caches(&self) {
        let latin_w: Vec<u16> =
            "Nens 0123456789:.-+ AM PM % °C Ask Gemini Media Focus Shelf Widgets Calendar Record"
                .encode_utf16()
                .collect();
        let arabic_w: Vec<u16> = "الفجر الشروق الظهر العصر المغرب العشاء ٠١٢٣٤٥٦٧٨٩ ص م"
            .encode_utf16()
            .collect();
        let latin_formats = [
            &self.styles.title,
            &self.styles.body,
            &self.styles.bold,
            &self.styles.small,
            &self.styles.caption,
            &self.styles.mono,
            &self.styles.pixel,
            &self.styles.hero,
            &self.styles.display,
            &self.styles.lyric_active,
        ];
        let arabic_formats = [
            &self.styles.ar_hero,
            &self.styles.ar_title,
            &self.styles.ar_body,
            &self.styles.ar_caption,
        ];
        unsafe {
            for fmt in latin_formats {
                if let Ok(layout) = self.dwrite.CreateTextLayout(&latin_w, fmt, 420.0, 64.0) {
                    if let Some(ref typo) = self.tnum_typography {
                        let range = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: latin_w.len() as u32,
                        };
                        let _ = layout.SetTypography(typo, range);
                    }
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut m);
                }
            }
            for fmt in arabic_formats {
                if let Ok(layout) = self.dwrite.CreateTextLayout(&arabic_w, fmt, 420.0, 64.0) {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut m);
                }
            }

            // One-shot tiny 64x64 offscreen D2D pass to warm GPU glyph atlas + rounded/path/gradient shaders.
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                ..Default::default()
            };
            let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 64,
                height: 64,
            };
            if let (Ok(scratch), Some(main_target)) = (
                self.dc.CreateBitmap(sz, None, 0, &props),
                self.target_bitmap.as_ref(),
            ) {
                self.dc.SetTarget(&scratch);
                self.dc.BeginDraw();
                let col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                };
                if let Ok(br) = self.dc.CreateSolidColorBrush(&col, None) {
                    let rr = windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                        rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                            left: 2.0,
                            top: 2.0,
                            right: 60.0,
                            bottom: 60.0,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    self.dc.FillRoundedRectangle(&rr, &br);
                    self.dc.DrawRoundedRectangle(&rr, &br, 1.0, self.round_stroke.as_ref());
                    for fmt in [&self.styles.body, &self.styles.bold, &self.styles.small, &self.styles.mono] {
                        if let Ok(layout) = self.dwrite.CreateTextLayout(&latin_w[..24], fmt, 60.0, 24.0) {
                            self.dc.DrawTextLayout(
                                Vector2::new(2.0, 2.0),
                                &layout,
                                &br,
                                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                    if let Ok(ar_layout) =
                        self.dwrite.CreateTextLayout(&arabic_w[..18], &self.styles.ar_body, 60.0, 28.0)
                    {
                        self.dc.DrawTextLayout(
                            Vector2::new(2.0, 20.0),
                            &ar_layout,
                            &br,
                            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
                let _ = self.dc.EndDraw(None, None);
                self.dc.SetTarget(main_target);
            }
        }
    }

    /// Pre-queues the first several Shelf items on the background thumbnail worker at startup
    /// so switching to the Shelf tab for the first time never stalls on disk/WIC/COM decoding.
    pub fn prewarm_shelf_items(&mut self, items: &[crate::widgets::shelf::ShelfEntry]) {
        for item in items.iter().take(8) {
            self.enqueue_shelf_thumb(&item.path, &item.ext);
        }
    }

    fn enqueue_shelf_thumb(&mut self, path: &PathBuf, ext_upper: &str) {
        if self.shelf_thumb_pending.contains(path)
            || self.animated_images.contains_key(path)
            || self.shelf_thumbs.contains_key(path)
            || self.shelf_icons.contains_key(path)
        {
            return;
        }
        let worker = shelf_thumb_worker();
        if worker
            .tx
            .try_send(ShelfThumbJob {
                path: path.clone(),
                ext_upper: ext_upper.to_string(),
                hwnd_raw: self.shelf_thumb_hwnd,
            })
            .is_ok()
        {
            self.shelf_thumb_pending.insert(path.clone());
        }
    }

    /// Non-blocking UI-thread lookup for Shelf card visuals (animated GIF/WebP, static thumbnail,
    /// or Windows shell icon). Never performs disk I/O, WIC decode, or COM shell calls on the UI
    /// thread; uncached paths are queued onto `NensShelfThumbs` and uploaded when ready.
    pub fn request_or_get_shelf_visual(
        &mut self,
        path: &PathBuf,
        ext_upper: &str,
        now_ms: u64,
    ) -> ShelfVisual {
        if let Some(Some(cached)) = self.animated_images.get(path) {
            let elapsed = now_ms.saturating_sub(cached.started_ms);
            let idx = select_animated_frame_index(&cached.delays_ms, elapsed);
            let is_multi = cached.frames.len() > 1;
            if let Some(bmp) = cached.frames.get(idx).cloned() {
                return ShelfVisual::Animated(bmp, is_multi);
            }
        }
        if let Some(Some(bmp)) = self.shelf_thumbs.get(path) {
            return ShelfVisual::Thumb(bmp.clone());
        }
        if let Some(Some(bmp)) = self.shelf_icons.get(path) {
            return ShelfVisual::Icon(bmp.clone());
        }
        if !self.animated_images.contains_key(path)
            && !self.shelf_thumbs.contains_key(path)
            && !self.shelf_icons.contains_key(path)
        {
            self.enqueue_shelf_thumb(path, ext_upper);
        }
        ShelfVisual::None
    }

    /// Drains decoded BGRA thumbnails/icons from the background worker and uploads them to GPU
    /// `ID2D1Bitmap`s (sub-millisecond pure memory upload). Returns `true` if any item arrived.
    pub fn drain_shelf_thumb_results(&mut self) -> bool {
        let Some(worker) = SHELF_THUMB_WORKER.get() else {
            return false;
        };
        let batch: Vec<(PathBuf, ShelfThumbDecoded)> = worker
            .results
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        if batch.is_empty() {
            return false;
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let now_ms = crate::app::get_tick_ms();
        for (path, decoded) in batch {
            self.shelf_thumb_pending.remove(&path);
            match decoded {
                ShelfThumbDecoded::Animated(frames) => {
                    if self.animated_images.len() >= 12 {
                        self.animated_images.clear();
                    }
                    let mut bitmaps = Vec::with_capacity(frames.len());
                    let mut delays_ms = Vec::with_capacity(frames.len());
                    for fr in frames {
                        let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                            width: fr.width,
                            height: fr.height,
                        };
                        let bmp = unsafe {
                            ID2D1RenderTarget::CreateBitmap(
                                &rt,
                                sz,
                                Some(fr.bgra.as_ptr() as *const _),
                                fr.width * 4,
                                &props,
                            )
                            .ok()
                        };
                        if let Some(b) = bmp {
                            bitmaps.push(b);
                            delays_ms.push(fr.delay_ms);
                        }
                    }
                    let entry = if bitmaps.is_empty() {
                        None
                    } else {
                        Some(CachedAnimatedImage {
                            frames: bitmaps,
                            delays_ms,
                            started_ms: now_ms,
                        })
                    };
                    self.animated_images.insert(path, entry);
                }
                ShelfThumbDecoded::Thumb(img) => {
                    if self.shelf_thumbs.len() > 48 {
                        self.shelf_thumbs.clear();
                    }
                    let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: img.width,
                        height: img.height,
                    };
                    let bmp = unsafe {
                        ID2D1RenderTarget::CreateBitmap(
                            &rt,
                            sz,
                            Some(img.bgra.as_ptr() as *const _),
                            img.width * 4,
                            &props,
                        )
                        .ok()
                    };
                    self.shelf_thumbs.insert(path, bmp);
                }
                ShelfThumbDecoded::Icon(img) => {
                    if self.shelf_icons.len() > 64 {
                        self.shelf_icons.clear();
                    }
                    let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: img.width,
                        height: img.height,
                    };
                    let bmp = unsafe {
                        ID2D1RenderTarget::CreateBitmap(
                            &rt,
                            sz,
                            Some(img.bgra.as_ptr() as *const _),
                            img.width * 4,
                            &props,
                        )
                        .ok()
                    };
                    self.shelf_icons.insert(path, bmp);
                }
                ShelfThumbDecoded::Empty => {
                    self.shelf_icons.insert(path, None);
                }
            }
        }
        true
    }

    pub fn set_font_scale(&mut self, new_scale: f32) {
        let clamped = new_scale.clamp(0.85, 1.25);
        if (clamped - self.font_scale).abs() < 0.015 {
            return;
        }
        if let Ok(styles) = create_text_styles(&self.dwrite, clamped, self.lyrics_font_scale, self.font_preset) {
            self.styles = styles;
            self.font_scale = clamped;
        }
    }

    pub fn set_lyrics_font_scale(&mut self, new_scale: f32) {
        let clamped = new_scale.clamp(0.75, 1.50);
        if (clamped - self.lyrics_font_scale).abs() < 0.015 {
            return;
        }
        if let Ok(styles) = create_text_styles(&self.dwrite, self.font_scale, clamped, self.font_preset) {
            self.styles = styles;
            self.lyrics_font_scale = clamped;
        }
    }

    pub fn set_font_preset(&mut self, preset: crate::config::FontPreset) {
        if preset == self.font_preset {
            return;
        }
        if let Ok(styles) = create_text_styles(&self.dwrite, self.font_scale, self.lyrics_font_scale, preset) {
            self.styles = styles;
            self.font_preset = preset;
        }
    }

    pub fn resize_if_needed(&mut self, logical_w: f32, logical_h: f32, dpi_scale: f32) {
        let scale = dpi_scale.clamp(1.0, 3.5);
        let new_w = ((logical_w * scale).ceil() as u32).max(16);
        let new_h = ((logical_h * scale).ceil() as u32).max(16);
        if new_w == self.width_px && new_h == self.height_px && (scale - self.dpi_scale).abs() < 0.01
        {
            return;
        }
        logger::info(&format!(
            "Resizing SwapChain/Visuals: {}x{} -> {}x{} (scale={:.2})",
            self.width_px, self.height_px, new_w, new_h, scale
        ));
        unsafe {
            self.dc.SetTarget(None);
            self.target_bitmap = None;
            self.pill_curr_bmp = None;
            self.pill_prev_bmp = None;
            self.pill_bmp_size = (0, 0);
            if let Err(e) =
                self.swap_chain
                    .ResizeBuffers(2, new_w, new_h, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())
            {
                logger::error(&format!("SwapChain ResizeBuffers failed: {e}"));
            }
            match create_target_bitmap(&self.dc, &self.swap_chain, scale) {
                Ok(bmp) => {
                    self.dc.SetTarget(&bmp);
                    self.target_bitmap = Some(bmp);
                    self.dc.SetDpi(96.0 * scale, 96.0 * scale);
                }
                Err(e) => logger::error(&format!("Recreate target_bitmap failed: {e}")),
            }
        }
        self.width_px = new_w;
        self.height_px = new_h;
        self.dpi_scale = scale;
        let sz = Vector2::new(new_w as f32, new_h as f32);
        let _ = self._root_visual.SetSize(sz);
        let _ = self.content_visual.SetSize(sz);
    }

    #[inline]
    pub fn needs_media_art_sync(&self, media_rev: u64) -> bool {
        self.media_art_rev != media_rev
    }

    pub fn sync_cached_bitmaps(
        &mut self,
        media_rev: u64,
        media_bytes: &[u8],
        ai_rev: u64,
        ai_bytes: Option<&[u8]>,
    ) {
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        if self.media_art_rev != media_rev {
            self.media_art_rev = media_rev;
            self.prev_media_art_bmp = self.media_art_bmp.clone();
            self.media_art_just_changed = self.prev_media_art_bmp.is_some();
            if media_bytes.is_empty() {
                self.media_art_bmp = None;
                self.media_ambient_rgb = None;
                self.media_palette = None;
            } else {
                let bmp = decode_bitmap_from_bytes(&rt, media_bytes);
                if bmp.is_none() {
                    logger::warn(&format!("Failed decoding SMTC album art ({} bytes)", media_bytes.len()));
                }
                self.media_art_bmp = bmp;
                self.media_ambient_rgb = extract_dominant_ambient_color(media_bytes);
                self.media_palette = extract_album_palette(media_bytes);
                if let Some((r, g, b)) = self.media_ambient_rgb {
                    logger::info(&format!("[media] extracted album art ambient glow rgb({r}, {g}, {b})"));
                }
            }
        }
        if self.ai_img_rev != ai_rev {
            self.ai_img_rev = ai_rev;
            self.ai_img_bmp = ai_bytes.and_then(|b| {
                let bmp = decode_bitmap_from_bytes(&rt, b);
                if bmp.is_none() {
                    logger::warn(&format!("Failed decoding AI preview image ({} bytes)", b.len()));
                }
                bmp
            });
        }
    }

    pub fn get_or_load_file_icon(&mut self, path: &PathBuf) -> Option<ID2D1Bitmap> {
        if let Some(entry) = self.shelf_icons.get(path) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = load_shell_icon_bitmap(&rt, path);
        if self.shelf_icons.len() > 64 {
            self.shelf_icons.clear();
        }
        self.shelf_icons.insert(path.clone(), bmp.clone());
        bmp
    }

    pub fn get_or_load_shelf_thumb(
        &mut self,
        path: &PathBuf,
        ext_upper: &str,
    ) -> Option<ID2D1Bitmap> {
        if let Some(entry) = self.shelf_thumbs.get(path) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = if is_image_extension(ext_upper) {
            decode_scaled_thumbnail_file(&rt, path, 96)
        } else {
            let ext_low = ext_upper.trim().trim_start_matches('.').to_ascii_lowercase();
            let is_vid_or_pdf = ext_low == "pdf"
                || matches!(
                    ext_low.as_str(),
                    "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "3gp" | "flv"
                );
            if is_vid_or_pdf {
                crate::widgets::phone_drop::extract_file_thumbnail_jpeg(path, 128)
                    .ok()
                    .and_then(|bytes| decode_bitmap_from_bytes(&rt, &bytes))
            } else {
                None
            }
        };
        if self.shelf_thumbs.len() > 48 {
            self.shelf_thumbs.clear();
        }
        self.shelf_thumbs.insert(path.clone(), bmp.clone());
        bmp
    }

    pub fn get_or_load_clipboard_thumb(&mut self, id: u64, bytes: &[u8]) -> Option<ID2D1Bitmap> {
        if let Some(entry) = self.clipboard_thumbs.get(&id) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = decode_bitmap_from_bytes(&rt, bytes);
        if self.clipboard_thumbs.len() > 24 {
            self.clipboard_thumbs.clear();
        }
        self.clipboard_thumbs.insert(id, bmp.clone());
        bmp
    }

    #[allow(dead_code)]
    pub fn get_or_load_phone_gallery_thumb(&mut self, id: u64, bytes: &[u8]) -> Option<ID2D1Bitmap> {
        if bytes.is_empty() {
            return None;
        }
        if let Some(entry) = self.phone_gallery_thumbs.get(&id) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = decode_bitmap_from_bytes(&rt, bytes);
        if self.phone_gallery_thumbs.len() > 24 {
            self.phone_gallery_thumbs.clear();
        }
        self.phone_gallery_thumbs.insert(id, bmp.clone());
        bmp
    }

    pub fn get_or_load_phone_clip_thumb(&mut self, id: u64, bytes: &[u8]) -> Option<ID2D1Bitmap> {
        if bytes.is_empty() {
            return None;
        }
        if let Some(entry) = self.phone_clip_thumbs.get(&id) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = decode_bitmap_from_bytes(&rt, bytes);
        if self.phone_clip_thumbs.len() > 8 {
            self.phone_clip_thumbs.clear();
        }
        self.phone_clip_thumbs.insert(id, bmp.clone());
        bmp
    }

    pub fn ensure_pill_snapshot_bitmaps(&mut self, logical_w: f32, logical_h: f32) -> bool {
        let scale = self.dpi_scale.clamp(1.0, 3.5);
        let w_px = ((logical_w * scale).ceil() as u32).max(16);
        let h_px = ((logical_h * scale).ceil() as u32).max(16);
        if self.pill_curr_bmp.is_some()
            && self.pill_prev_bmp.is_some()
            && self.pill_bmp_size == (w_px, h_px)
        {
            return true;
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
            width: w_px,
            height: h_px,
        };
        unsafe {
            let b1 = self.dc.CreateBitmap(sz, None, 0, &props).ok();
            let b2 = self.dc.CreateBitmap(sz, None, 0, &props).ok();
            if b1.is_some() && b2.is_some() {
                self.pill_curr_bmp = b1;
                self.pill_prev_bmp = b2;
                self.pill_bmp_size = (w_px, h_px);
                return true;
            }
        }
        false
    }

    pub fn swap_pill_snapshots(&mut self) {
        std::mem::swap(&mut self.pill_curr_bmp, &mut self.pill_prev_bmp);
    }

    pub fn get_or_load_attachment_thumb(&mut self, id: u64, bytes: &[u8]) -> Option<ID2D1Bitmap> {
        if bytes.is_empty() {
            return None;
        }
        if let Some(entry) = self.attachment_thumbs.get(&id) {
            return entry.clone();
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = decode_bitmap_from_bytes(&rt, bytes);
        if self.attachment_thumbs.len() > 24 {
            self.attachment_thumbs.clear();
        }
        self.attachment_thumbs.insert(id, bmp.clone());
        bmp
    }

    pub fn get_or_load_animated_frame(&mut self, path: &PathBuf, now_ms: u64) -> Option<(ID2D1Bitmap, bool)> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let mut maybe_anim = is_animated_image_extension(ext);
        if !maybe_anim {
            if let Ok(mut f) = std::fs::File::open(path) {
                use std::io::Read;
                let mut hdr = [0u8; 12];
                if f.read_exact(&mut hdr).is_ok() {
                    maybe_anim = hdr.starts_with(b"GIF8")
                        || (&hdr[..4] == b"RIFF" && &hdr[8..12] == b"WEBP");
                }
            }
        }
        if !maybe_anim {
            return None;
        }
        if !self.animated_images.contains_key(path) {
            if self.animated_images.len() >= 8 {
                self.animated_images.clear();
            }
            let decoded = decode_animated_image_file(path, 160, 48).and_then(|frames| {
                let props = windows::Win32::Graphics::Direct2D::D2D1_BITMAP_PROPERTIES {
                    pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
                let mut bitmaps: Vec<ID2D1Bitmap> = Vec::with_capacity(frames.len());
                let mut delays_ms = Vec::with_capacity(frames.len());
                for fr in frames {
                    let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: fr.width,
                        height: fr.height,
                    };
                    let bmp = unsafe {
                        ID2D1RenderTarget::CreateBitmap(
                            &rt,
                            sz,
                            Some(fr.bgra.as_ptr() as *const _),
                            fr.width * 4,
                            &props,
                        )
                        .ok()
                    };
                    if let Some(b) = bmp {
                        bitmaps.push(b);
                        delays_ms.push(fr.delay_ms);
                    }
                }
                if bitmaps.is_empty() {
                    None
                } else {
                    Some(CachedAnimatedImage {
                        frames: bitmaps,
                        delays_ms,
                        started_ms: now_ms,
                    })
                }
            });
            self.animated_images.insert(path.clone(), decoded);
        }
        if let Some(Some(cached)) = self.animated_images.get(path) {
            let elapsed = now_ms.saturating_sub(cached.started_ms);
            let idx = select_animated_frame_index(&cached.delays_ms, elapsed);
            let is_multi = cached.frames.len() > 1;
            return cached.frames.get(idx).cloned().map(|b| (b, is_multi));
        }
        None
    }

    pub fn get_or_load_lightbox_file_image(&mut self, path: &PathBuf) -> Option<ID2D1Bitmap> {
        if let Some((cached_p, cached_b)) = &self.lightbox_file_cache {
            if cached_p == path {
                return cached_b.clone();
            }
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        let bmp = decode_scaled_thumbnail_file(&rt, path, 960);
        self.lightbox_file_cache = Some((path.clone(), bmp.clone()));
        bmp
    }

    pub fn decode_png_bitmap(&self, bytes: &[u8]) -> Option<ID2D1Bitmap> {
        if bytes.is_empty() {
            return None;
        }
        let rt: ID2D1RenderTarget = self.dc.cast().unwrap();
        decode_bitmap_from_bytes(&rt, bytes)
    }

    pub fn trim_caches(&mut self, keep_webcam: bool, keep_lightbox: bool) {
        self.shelf_icons.clear();
        self.shelf_icons.shrink_to_fit();
        self.shelf_thumbs.clear();
        self.shelf_thumbs.shrink_to_fit();
        self.shelf_thumb_pending.clear();
        self.shelf_thumb_pending.shrink_to_fit();
        self.clipboard_thumbs.clear();
        self.clipboard_thumbs.shrink_to_fit();
        self.phone_gallery_thumbs.clear();
        self.phone_gallery_thumbs.shrink_to_fit();
        self.phone_clip_thumbs.clear();
        self.phone_clip_thumbs.shrink_to_fit();
        self.attachment_thumbs.clear();
        self.attachment_thumbs.shrink_to_fit();
        self.animated_images.clear();
        self.animated_images.shrink_to_fit();
        self.ai_img_bmp = None;
        if !keep_lightbox {
            self.lightbox_file_cache = None;
        }
        if !keep_webcam {
            self.webcam_bmp = None;
            self.webcam_rev = 0;
        }
    }

    /// Periodic strict memory cap enforcement on in-memory thumbnail & icon caches.
    pub fn enforce_thumb_cache_caps(&mut self) {
        if self.shelf_icons.len() > 64 {
            self.shelf_icons.clear();
        }
        if self.shelf_thumbs.len() > 48 {
            self.shelf_thumbs.clear();
        }
        if self.clipboard_thumbs.len() > 24 {
            self.clipboard_thumbs.clear();
        }
        if self.phone_gallery_thumbs.len() > 24 {
            self.phone_gallery_thumbs.clear();
        }
        if self.phone_clip_thumbs.len() > 24 {
            self.phone_clip_thumbs.clear();
        }
        if self.attachment_thumbs.len() > 32 {
            self.attachment_thumbs.clear();
        }
        if self.animated_images.len() > 12 {
            self.animated_images.clear();
        }
    }

    pub fn sync_webcam_bitmap(&mut self, active: bool, rev: u64, w: u32, h: u32, bgra: &[u8]) {
        sync_dynamic_bgra_bitmap(
            &self.dc,
            &mut self.webcam_bmp,
            &mut self.webcam_rev,
            &mut self.webcam_size,
            active,
            rev,
            w,
            h,
            bgra,
        );
    }

    pub fn sync_webcam_jpeg(&mut self, active: bool, seq: u64, jpeg: &[u8]) {
        if !active || jpeg.is_empty() {
            return;
        }
        if self.webcam_rev == seq && self.webcam_bmp.is_some() {
            return;
        }
        if let Some(bmp) = self.decode_png_bitmap(jpeg) {
            let sz = unsafe { bmp.GetSize() };
            self.webcam_size = (sz.width.round() as u32, sz.height.round() as u32);
            self.webcam_bmp = Some(bmp);
            self.webcam_rev = seq;
        }
    }

    pub fn sync_live_preview_bitmap(&mut self, active: bool, rev: u64, w: u32, h: u32, bgra: &[u8]) {
        sync_dynamic_bgra_bitmap(
            &self.dc,
            &mut self.live_preview_bmp,
            &mut self.live_preview_rev,
            &mut self.live_preview_size,
            active,
            rev,
            w,
            h,
            bgra,
        );
    }

    pub fn render_target(&self) -> ID2D1RenderTarget {
        self.dc.cast().unwrap()
    }

    pub fn present(&mut self) {
        unsafe {
            let hr = self.swap_chain.Present(0, Default::default());
            if hr.is_err() && !self.logged_present_err {
                self.logged_present_err = true;
                logger::error(&format!("SwapChain Present failed: HRESULT 0x{:08X}", hr.0));
            }
        }
    }

    #[allow(dead_code)]
    pub fn notch_path_dip(
        &self,
        center_x: f32,
        w: f32,
        h: f32,
        ear_r: f32,
        bottom_r: f32,
    ) -> Option<ID2D1PathGeometry> {
        create_notch_path(&self.d2d_factory, center_x, w, h, ear_r, bottom_r).ok()
    }

    pub fn elastic_notch_path_dip(
        &self,
        center_x: f32,
        w: f32,
        h: f32,
        ear_r: f32,
        bottom_r: f32,
        deform: ElasticNotchDeform,
        closed: bool,
    ) -> Option<ID2D1PathGeometry> {
        create_elastic_notch_path(
            &self.d2d_factory,
            center_x,
            w,
            h,
            ear_r,
            bottom_r,
            deform,
            closed,
        )
        .ok()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn floating_island_path_dip(
        &self,
        center_x: f32,
        top_y: f32,
        w: f32,
        h: f32,
        corner_r: f32,
        deform: ElasticNotchDeform,
        closed: bool,
    ) -> Option<ID2D1PathGeometry> {
        create_floating_island_path(
            &self.d2d_factory,
            center_x,
            top_y,
            w,
            h,
            corner_r,
            deform,
            closed,
        )
        .ok()
    }

    #[allow(dead_code)]
    pub fn squircle_rect_path_dip(
        &self,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        radius: f32,
    ) -> Option<ID2D1PathGeometry> {
        create_squircle_rect_path(&self.d2d_factory, left, top, right, bottom, radius).ok()
    }
}

fn create_d3d11_device() -> Result<(ID3D11Device, &'static str), String> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    unsafe {
        let mut device = None;
        if D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
        .is_ok()
        {
            if let Some(d) = device {
                return Ok((d, "Hardware"));
            }
        }
        logger::warn("Hardware D3D11CreateDevice failed, trying WARP software adapter");
        let mut warp_dev = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut warp_dev),
            None,
            None,
        )
        .map_err(|e| format!("D3D11CreateDevice (WARP) failed: {e}"))?;
        let dev = warp_dev.ok_or_else(|| "D3D11CreateDevice returned null".to_string())?;
        Ok((dev, "WARP"))
    }
}

fn create_target_bitmap(
    dc: &ID2D1DeviceContext,
    swap_chain: &IDXGISwapChain1,
    scale: f32,
) -> Result<ID2D1Bitmap1, String> {
    unsafe {
        let surface: IDXGISurface = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))
            .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))
    }
}

fn dwrite_has_font_family(dwrite: &IDWriteFactory, family: &str) -> bool {
    let mut coll: Option<IDWriteFontCollection> = None;
    let fam_w: Vec<u16> = family.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if dwrite.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        if let Some(col) = coll {
            let mut idx = 0u32;
            let mut exists = windows::core::BOOL(0);
            if col.FindFamilyName(PCWSTR(fam_w.as_ptr()), &mut idx, &mut exists).is_ok() {
                return exists.as_bool();
            }
        }
    }
    false
}

fn create_text_styles(
    dwrite: &IDWriteFactory,
    font_scale: f32,
    lyrics_font_scale: f32,
    preset: crate::config::FontPreset,
) -> Result<TextStyles, String> {
    let fs = font_scale.clamp(0.85, 1.25);
    let lfs = lyrics_font_scale.clamp(0.75, 1.50);
    let make = |family: &str, locale: &str, weight, size: f32| -> Result<IDWriteTextFormat, String> {
        let fam_w: Vec<u16> = family.encode_utf16().chain(std::iter::once(0)).collect();
        let loc_w: Vec<u16> = locale.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let fmt = dwrite
                .CreateTextFormat(
                    PCWSTR(fam_w.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * fs,
                    PCWSTR(loc_w.as_ptr()),
                )
                .map_err(|e| format!("CreateTextFormat({family}, {size}) failed: {e}"))?;
            if let Ok(ellipsis) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
            Ok(fmt)
        }
    };
    let mono_family = if dwrite_has_font_family(dwrite, "Cascadia Mono") {
        "Cascadia Mono"
    } else {
        "Consolas"
    };
    let (hdr_fam, body_fam, lyric_fam) = match preset {
        crate::config::FontPreset::GeometricModern => ("Segoe UI", "Segoe UI", "Segoe UI"),
        crate::config::FontPreset::TechMono => (mono_family, "Segoe UI", mono_family),
        crate::config::FontPreset::EditorialClean => ("Georgia", "Segoe UI", "Georgia"),
    };
    Ok(TextStyles {
        title: make(hdr_fam, "en-us", DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.5)?,
        body: make(body_fam, "en-us", DWRITE_FONT_WEIGHT_REGULAR, 12.0)?,
        bold: make(hdr_fam, "en-us", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0)?,
        small: make(body_fam, "en-us", DWRITE_FONT_WEIGHT_MEDIUM, 10.5)?,
        caption: make(body_fam, "en-us", DWRITE_FONT_WEIGHT_REGULAR, 9.8)?,
        mono: make(mono_family, "en-us", DWRITE_FONT_WEIGHT_REGULAR, 11.5)?,
        pixel: make(mono_family, "en-us", DWRITE_FONT_WEIGHT_BOLD, 12.8 * lfs)?,
        hero: make(hdr_fam, "en-us", DWRITE_FONT_WEIGHT_BOLD, 22.0)?,
        display: make(hdr_fam, "en-us", DWRITE_FONT_WEIGHT_BOLD, 25.0)?,
        lyric_active: make(lyric_fam, "en-us", DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.5 * lfs)?,
        ar_hero: make("Sakkal Majalla", "ar-eg", DWRITE_FONT_WEIGHT_BOLD, 34.0)?,
        ar_title: make("Sakkal Majalla", "ar-eg", DWRITE_FONT_WEIGHT_BOLD, 21.0)?,
        ar_body: make("Sakkal Majalla", "ar-eg", DWRITE_FONT_WEIGHT_SEMI_BOLD, 18.5)?,
        ar_caption: make("Sakkal Majalla", "ar-eg", DWRITE_FONT_WEIGHT_REGULAR, 15.5)?,
    })
}

fn sync_dynamic_bgra_bitmap(
    dc: &ID2D1DeviceContext,
    slot: &mut Option<ID2D1Bitmap>,
    rev_slot: &mut u64,
    size_slot: &mut (u32, u32),
    active: bool,
    rev: u64,
    w: u32,
    h: u32,
    bgra: &[u8],
) {
    if !active {
        if slot.is_some() {
            *slot = None;
            *rev_slot = 0;
            *size_slot = (0, 0);
        }
        return;
    }
    if rev == *rev_slot || w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize {
        return;
    }
    *rev_slot = rev;
    unsafe {
        if *size_slot != (w, h) || slot.is_none() {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let sz = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: w,
                height: h,
            };
            if let Ok(bmp) =
                ID2D1RenderTarget::CreateBitmap(dc, sz, Some(bgra.as_ptr() as *const _), w * 4, &props)
            {
                *slot = Some(bmp);
                *size_slot = (w, h);
            }
        } else if let Some(bmp) = slot {
            let _ = bmp.CopyFromMemory(None, bgra.as_ptr() as *const _, w * 4);
        }
    }
}
