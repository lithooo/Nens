use super::*;

impl StudioRenderer {
    pub(super) fn new(hwnd: HWND, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<Self, String> {
        unsafe {
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            let mut dev = None;
            if D3D11CreateDevice(
                None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
            ).is_err() {
                D3D11CreateDevice(
                    None, D3D_DRIVER_TYPE_WARP, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, None,
                ).map_err(|e| format!("D3D11CreateDevice: {e}"))?;
            }
            let d3d = dev.ok_or("null d3d")?;
            let dxgi_dev: IDXGIDevice = d3d.cast().map_err(|e| e.to_string())?;
            let adapter = dxgi_dev.GetAdapter().map_err(|e| e.to_string())?;
            let factory: IDXGIFactory2 = adapter.GetParent().map_err(|e| e.to_string())?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w_px,
                Height: h_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_UNSPECIFIED,
                Flags: 0,
            };
            let swap_chain = factory
                .CreateSwapChainForHwnd(&d3d, hwnd, &desc, None, None)
                .map_err(|e| e.to_string())?;
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                Some(&D2D1_FACTORY_OPTIONS::default()),
            ).map_err(|e| e.to_string())?;
            let d2d_dev = d2d_factory.CreateDevice(&dxgi_dev).map_err(|e| e.to_string())?;
            let dc = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).map_err(|e| e.to_string())?;
            let back: IDXGISurface = swap_chain.GetBuffer(0).map_err(|e| e.to_string())?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target_bmp = dc.CreateBitmapFromDxgiSurface(&back, Some(&props)).map_err(|e| e.to_string())?;
            dc.SetTarget(&target_bmp);
            dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);

            let dwrite: IDWriteFactory = DWriteCreateFactory(windows::Win32::Graphics::DirectWrite::DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?;
            let mk = |fam: &str, wt, sz: f32| -> Result<IDWriteTextFormat, String> {
                let fw = w(fam);
                let lw = w("en-us");
                let fmt = dwrite.CreateTextFormat(PCWSTR(fw.as_ptr()), None, wt, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, sz, PCWSTR(lw.as_ptr())).map_err(|e| e.to_string())?;
                if let Ok(el) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &el);
                }
                Ok(fmt)
            };

            let round_stroke = ID2D1Factory::CreateStrokeStyle(
                &d2d_factory,
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.0,
                    ..Default::default()
                },
                None,
            ).ok();
            let br_fill = dc.CreateSolidColorBrush(&rgba(18, 18, 22, 1.0), None).map_err(|e| e.to_string())?;
            let br_text = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None).map_err(|e| e.to_string())?;
            let br_rim = dc.CreateSolidColorBrush(&rgba(255, 255, 255, 0.1), None).map_err(|e| e.to_string())?;

            let f_h1 = mk("Segoe UI", DWRITE_FONT_WEIGHT_BOLD, 17.0)?;
            let f_bold = mk("Segoe UI", DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0)?;
            let f_small = mk("Segoe UI", DWRITE_FONT_WEIGHT_MEDIUM, 11.0)?;
            let f_mono = mk("Consolas", DWRITE_FONT_WEIGHT_REGULAR, 11.4)?;

            Ok(Self {
                _d3d: d3d,
                swap_chain,
                d2d_factory,
                dc,
                _target_bmp: Some(target_bmp),
                _dwrite: dwrite,
                f_h1,
                f_bold,
                f_small,
                f_mono,
                round_stroke,
                br_fill,
                br_text,
                br_rim,
                orig_bmp: None,
                after_bmp: None,
                w_px,
                h_px,
                dpi_scale,
            })
        }
    }

    pub(super) fn resize(&mut self, w_px: u32, h_px: u32, dpi_scale: f32) -> Result<(), String> {
        unsafe {
            let nw = w_px.max(100);
            let nh = h_px.max(100);
            self._target_bmp = None;
            self.dc.SetTarget(None);
            self.swap_chain
                .ResizeBuffers(0, nw, nh, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
                .map_err(|e| e.to_string())?;
            let back: IDXGISurface = self.swap_chain.GetBuffer(0).map_err(|e| e.to_string())?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target_bmp = self
                .dc
                .CreateBitmapFromDxgiSurface(&back, Some(&props))
                .map_err(|e| e.to_string())?;
            self.dc.SetTarget(&target_bmp);
            self.dc.SetDpi(96.0 * dpi_scale, 96.0 * dpi_scale);
            self._target_bmp = Some(target_bmp);
            self.w_px = nw;
            self.h_px = nh;
            self.dpi_scale = dpi_scale;
            Ok(())
        }
    }
}

pub(super) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

pub(super) fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F { left, top, right, bottom }
}

pub(super) fn hit(pt: (f32, f32), r: D2D_RECT_F) -> bool {
    pt.0 >= r.left && pt.0 <= r.right && pt.1 >= r.top && pt.1 <= r.bottom
}

pub(super) unsafe fn fill_squircle_brush(
    dc: &ID2D1DeviceContext,
    _fac: &ID2D1Factory1,
    br: &ID2D1SolidColorBrush,
    r: D2D_RECT_F,
    radius: f32,
    col: D2D1_COLOR_F,
) {
    br.SetColor(&col);
    dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, br);
}

pub(super) unsafe fn stroke_squircle_brush(
    dc: &ID2D1DeviceContext,
    _fac: &ID2D1Factory1,
    br: &ID2D1SolidColorBrush,
    r: D2D_RECT_F,
    radius: f32,
    col: D2D1_COLOR_F,
    width: f32,
) {
    br.SetColor(&col);
    dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, br, width, None);
}

pub(super) unsafe fn draw_text_brush(
    dc: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    txt: &str,
    r: D2D_RECT_F,
    br: &ID2D1SolidColorBrush,
    align: DWRITE_TEXT_ALIGNMENT,
) {
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let tw: Vec<u16> = txt.encode_utf16().collect();
    dc.DrawText(&tw, fmt, &r, br, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
}

