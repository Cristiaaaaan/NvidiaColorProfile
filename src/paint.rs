//! Disegno: forme antialias con GDI+, testo con GDI, tutto fuori schermo per non sfarfallare.

use std::cell::OnceCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;

/// Colori come 0xRRGGBB.
pub const GLOW_TOP: u32 = 0x1C0305;
pub const GLOW_BOTTOM: u32 = 0x7A0A12;
pub const PANEL: u32 = 0x0D0D0F;
pub const SURFACE: u32 = 0x232326;
pub const SURFACE_HOT: u32 = 0x323237;
pub const FILL: u32 = 0x47474D;
pub const TEXT: u32 = 0xF4F4F5;
pub const MUTED: u32 = 0x909097;
pub const DISABLED: u32 = 0x5E5E65;
pub const ACCENT: u32 = 0xE8111B;
pub const ACCENT_HOT: u32 = 0xFF3A42;
pub const DANGER: u32 = 0xFF6B6B;

pub fn colorref(color: u32) -> COLORREF {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16
}

fn argb(color: u32, alpha: u8) -> u32 {
    (alpha as u32) << 24 | color
}

pub fn start() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
}

/// Un'immagine in memoria su cui disegnare.
pub struct Surface {
    pub hdc: HDC,
    bitmap: HBITMAP,
    pixels: *mut u32,
    /// Creato solo se serve: il testo non lo usa.
    graphics: OnceCell<*mut GpGraphics>,
    pub width: i32,
    pub height: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if let Some(graphics) = self.graphics.get() {
                GdipDeleteGraphics(*graphics);
            }
            DeleteDC(self.hdc);
            DeleteObject(self.bitmap);
        }
    }
}

/// Disegna `area` in memoria, sopra lo sfondo della finestra, e la copia in un colpo solo.
/// `origin` è dove si trova `area` nella finestra; dentro `draw` l'origine è l'angolo di `area`.
pub fn buffered(target: HDC, area: &RECT, backdrop: &Surface, origin: [i32; 2], draw: impl FnOnce(&Surface)) {
    let surface = Surface::new(area.right - area.left, area.bottom - area.top);
    backdrop.copy_to(surface.hdc, &surface.area(), origin);
    draw(&surface);
    surface.copy_to(target, area, [0, 0]);
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Surface {
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            // Altezza negativa: la prima riga in memoria è quella in alto.
            let header = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(hdc, &info, DIB_RGB_COLORS as _, &mut pixels, null_mut(), 0);
            SelectObject(hdc, bitmap);
            SetBkMode(hdc, TRANSPARENT as _);
            Surface { hdc, bitmap, pixels: pixels.cast(), graphics: OnceCell::new(), width, height }
        }
    }

    fn graphics(&self) -> *mut GpGraphics {
        *self.graphics.get_or_init(|| unsafe {
            let mut graphics = null_mut();
            GdipCreateFromHDC(self.hdc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            graphics
        })
    }

    /// Mescola un colore in un pixel; `alpha` va da 0 a 1.
    fn blend(&self, x: i32, y: i32, color: u32, alpha: f32) {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return;
        }
        unsafe {
            let pixel = self.pixels.add((y * self.width + x) as usize);
            let mix = |shift: u32| {
                let (under, over) = ((*pixel >> shift & 0xFF) as f32, (color >> shift & 0xFF) as f32);
                ((under + (over - under) * alpha) as u32) << shift
            };
            *pixel = mix(0) | mix(8) | mix(16);
        }
    }

    /// Linea sottile scritta direttamente nei pixel: decine di volte più veloce di GDI+.
    /// Segue l'asse più lungo e divide la luce tra i due pixel a cavallo della linea.
    pub fn thin_line(&self, a: [f32; 2], b: [f32; 2], color: u32, alpha: f32) {
        let steep = (b[1] - a[1]).abs() > (b[0] - a[0]).abs();
        let (along, across) = if steep { (1, 0) } else { (0, 1) };
        let (from, to) = if a[along] <= b[along] { (a, b) } else { (b, a) };
        let slope = (to[across] - from[across]) / (to[along] - from[along]).max(1.0);
        for step in from[along].round() as i32..=to[along].round() as i32 {
            let exact = from[across] + slope * (step as f32 - from[along]);
            let (first, share) = (exact.floor() as i32, exact - exact.floor());
            for (side, light) in [(first, 1.0 - share), (first + 1, share)] {
                let (x, y) = if steep { (side, step) } else { (step, side) };
                self.blend(x, y, color, alpha * light);
            }
        }
    }

    /// Punto rotondo scritto direttamente nei pixel.
    pub fn dot(&self, [x, y]: [f32; 2], radius: f32, color: u32, alpha: f32) {
        let reach = radius.ceil() as i32;
        for py in y as i32 - reach..=y as i32 + reach {
            for px in x as i32 - reach..=x as i32 + reach {
                let away = (px as f32 - x).hypot(py as f32 - y);
                self.blend(px, py, color, alpha * (radius + 0.5 - away).clamp(0.0, 1.0));
            }
        }
    }

    pub fn area(&self) -> RECT {
        RECT { left: 0, top: 0, right: self.width, bottom: self.height }
    }

    /// Riempie `area` di `target` con il pezzo che parte da `[x, y]`.
    pub fn copy_to(&self, target: HDC, area: &RECT, [x, y]: [i32; 2]) {
        unsafe {
            if let Some(graphics) = self.graphics.get() {
                GdipFlush(*graphics, FlushIntentionSync);
            }
            BitBlt(target, area.left, area.top, area.right - area.left, area.bottom - area.top, self.hdc, x, y, SRCCOPY);
        }
    }

    fn with_brush(&self, color: u32, alpha: u8, paint: impl FnOnce(*mut GpBrush)) {
        let mut brush = null_mut();
        unsafe {
            GdipCreateSolidFill(argb(color, alpha), &mut brush);
            paint(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }

    /// Rettangolo `[x, y, larghezza, altezza]`, con il bordo di 1 pixel disegnato all'interno.
    pub fn rect(&self, [x, y, w, h]: [f32; 4], color: u32, alpha: u8, border: Option<u32>) {
        let fill = |[x, y, w, h]: [f32; 4], color, alpha| {
            if alpha == 255 {
                let area = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
                unsafe {
                    SetDCBrushColor(self.hdc, colorref(color));
                    FillRect(self.hdc, &area, GetStockObject(DC_BRUSH));
                }
                return;
            }
            self.with_brush(color, alpha, |brush| unsafe {
                GdipFillRectangle(self.graphics(), brush, x, y, w, h);
            })
        };
        match border {
            None => fill([x, y, w, h], color, alpha),
            Some(border) => {
                fill([x, y, w, h], border, 255);
                fill([x + 1.0, y + 1.0, w - 2.0, h - 2.0], color, alpha);
            }
        }
    }

    pub fn vertical_gradient(&self, top: u32, bottom: u32) {
        let area = RectF { X: 0.0, Y: 0.0, Width: self.width as f32, Height: self.height as f32 };
        let mut brush = null_mut();
        unsafe {
            GdipCreateLineBrushFromRect(&area, argb(top, 255), argb(bottom, 255), LinearGradientModeVertical, WrapModeTileFlipXY, &mut brush);
            GdipFillRectangle(self.graphics(), brush.cast(), 0.0, 0.0, area.Width, area.Height);
            GdipDeleteBrush(brush.cast());
        }
    }

    pub fn line(&self, from: [f32; 2], to: [f32; 2], width: f32, color: u32) {
        let mut pen = null_mut();
        unsafe {
            GdipCreatePen1(argb(color, 255), width, UnitPixel, &mut pen);
            GdipDrawLine(self.graphics(), pen, from[0], from[1], to[0], to[1]);
            GdipDeletePen(pen);
        }
    }

    /// Testo su una riga centrata in verticale in `area`; `align` è DT_LEFT o DT_CENTER.
    pub fn text(&self, text: &str, mut area: RECT, align: u32, font: HFONT, color: u32) {
        if text.is_empty() {
            return; // DrawTextW legge il puntatore anche con lunghezza 0
        }
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            SelectObject(self.hdc, font);
            SetTextColor(self.hdc, colorref(color));
            DrawTextW(self.hdc, text.as_ptr(), text.len() as i32, &mut area, align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
        }
    }

    pub fn text_width(&self, text: &str, font: HFONT) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        unsafe {
            SelectObject(self.hdc, font);
            GetTextExtentPoint32W(self.hdc, text.as_ptr(), text.len() as i32, &mut size);
        }
        size.cx
    }
}

pub fn font(height: i32, weight: u32) -> HFONT {
    let face = windows_sys::w!("Segoe UI");
    unsafe { CreateFontW(-height, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, CLEARTYPE_QUALITY as _, 0, face) }
}

pub fn repaint(window: HWND) {
    unsafe { InvalidateRect(window, null(), FALSE) };
}
