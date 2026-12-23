//! L'aspetto: pannelli neri su fondo rosso, rete di punti, angoli netti, barre con il valore dentro.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::PCWSTR;

use crate::paint::*;
use crate::profiles::{RANGES, display_value};
use crate::ui::*;
use crate::window::*;

/// La parte ferma dello sfondo. Si disegna una volta sola.
pub fn still(scale: f32) -> Surface {
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let canvas = Surface::new(px(SIZE[0]), px(SIZE[1]));
    canvas.vertical_gradient(GLOW_TOP, GLOW_BOTTOM);
    for panel in PANELS {
        canvas.rect(panel.map(|v| px(v) as f32), PANEL, 244, None);
    }
    let size = px(32);
    unsafe {
        let icon = LoadImageW(GetModuleHandleW(null()), 1 as PCWSTR, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        DrawIconEx(canvas.hdc, px(12), px(14), icon, size, size, 0, null_mut(), DI_NORMAL);
        DestroyIcon(icon);
    }
    canvas
}

/// La cornice del nome, dietro al campo di testo.
pub fn name_frame(app: &App, canvas: &Surface) {
    let focused = unsafe { GetFocus() } == app.item(NAME_EDIT);
    canvas.rect(NAME_FRAME.map(|v| app.px(v) as f32), SURFACE, 255, focused.then_some(ACCENT));
}

/// Etichette e casella dell'avvio, disegnate dentro lo sfondo: il controllo poi ne copia il suo pezzo.
pub fn label(app: &App, window: HWND, canvas: &Surface) {
    let [x, y] = app.origin(window);
    let size = client(window);
    let mut area = RECT { left: x, top: y, right: x + size.right, bottom: y + size.bottom };
    let (font, ink) = match unsafe { GetDlgCtrlID(window) } {
        MESSAGE => (SMALL, if app.message_is_error.get() { DANGER } else { MUTED }),
        SECTION => (BODY, MUTED),
        STARTUP => {
            check(app, canvas, &area, unsafe { SendMessageW(window, BM_GETCHECK, 0, 0) } != 0);
            area.left += app.px(24);
            (BODY, if keyboard_focus(window) { ACCENT_HOT } else { TEXT })
        }
        _ => (BODY, TEXT),
    };
    canvas.text(&get_text(window), area, DT_LEFT, app.font(font), ink);
}

/// Quadratino a sinistra di `area`: rosso con la spunta se acceso, grigio se spento.
fn check(app: &App, canvas: &Surface, area: &RECT, on: bool) {
    let (left, side) = (area.left as f32, app.px(16) as f32);
    let top = ((area.top + area.bottom) as f32 / 2.0 - side / 2.0).round();
    canvas.rect([left, top, side, side], if on { ACCENT } else { SURFACE_HOT }, 255, None);
    if on {
        let at = |x: f32, y: f32| [left + side * x, top + side * y];
        canvas.line(at(0.24, 0.52), at(0.43, 0.70), app.px(2) as f32, TEXT);
        canvas.line(at(0.41, 0.70), at(0.77, 0.32), app.px(2) as f32, TEXT);
    }
}

pub fn item(app: &App, item: &DRAWITEMSTRUCT) {
    match item.CtlID as i32 {
        LIST => row(app, item),
        id => button(app, id, item),
    }
}

/// Il contorno del focus si vede solo se si sta usando la tastiera.
fn keyboard_focus(window: HWND) -> bool {
    unsafe { GetFocus() == window && SendMessageW(window, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0 }
}

fn button(app: &App, id: i32, item: &DRAWITEMSTRUCT) {
    let enabled = unsafe { IsWindowEnabled(item.hwndItem) } != 0;
    let lit = enabled && app.hot.get().0 == id && item.itemState & ODS_SELECTED == 0;
    let mut border = None;
    let mut face = if lit { SURFACE_HOT } else { SURFACE };
    let mut ink = if enabled { TEXT } else { DISABLED };
    match id {
        TOGGLE if app.selected_is_active() => (border, ink) = (Some(ACCENT), ACCENT_HOT),
        TOGGLE => face = if lit { ACCENT_HOT } else { ACCENT },
        DELETE if app.confirming_delete.get() => (border, ink) = (Some(DANGER), DANGER),
        KEY | CYCLE if app.capturing.get() == id => (border, ink) = (Some(ACCENT), ACCENT_HOT),
        _ => {}
    }
    if keyboard_focus(item.hwndItem) {
        border = Some(TEXT);
    }
    buffered(item.hDC, &item.rcItem, &app.scene.borrow().frame, app.origin(item.hwndItem), |canvas| {
        canvas.rect([0.0, 0.0, canvas.width as f32, canvas.height as f32], face, 255, border);
        let text = get_text(item.hwndItem);
        if id == MONITOR {
            // È un menu a tendina: testo a sinistra e freccia in giù a destra.
            canvas.text(&text, RECT { left: app.px(8), right: canvas.width - app.px(24), ..canvas.area() }, DT_LEFT, app.font(BODY), ink);
            let (x, y, side) = ((canvas.width - app.px(14)) as f32, canvas.height as f32 / 2.0, app.px(4) as f32);
            canvas.line([x - side, y - side / 2.0], [x, y + side / 2.0], app.px(2) as f32, MUTED);
            canvas.line([x, y + side / 2.0], [x + side, y - side / 2.0], app.px(2) as f32, MUTED);
        } else {
            canvas.text(&text, RECT { left: app.px(6), right: canvas.width - app.px(6), ..canvas.area() }, DT_CENTER, app.font(BODY), ink);
        }
    });
}

/// Lo sfondo della lista sotto l'ultima riga.
pub fn below_rows(app: &App, hdc: HDC) {
    let list = app.item(LIST);
    let shown = app.send(LIST, LB_GETCOUNT, 0, 0) - app.send(LIST, LB_GETTOPINDEX, 0, 0);
    let area = client(list);
    let top = (shown as i32 * app.send(LIST, LB_GETITEMHEIGHT, 0, 0) as i32).min(area.bottom);
    let [x, y] = app.origin(list);
    app.scene.borrow().frame.copy_to(hdc, &RECT { top, ..area }, [x, y + top]);
}

/// Riga della lista: il quadratino acceso è il profilo attivo.
fn row(app: &App, item: &DRAWITEMSTRUCT) {
    let index = item.itemID as usize;
    let Some((name, key, active)) = app.row(index) else { return };
    let selected = item.itemState & ODS_SELECTED != 0;
    let [x, y] = app.origin(item.hwndItem);
    buffered(item.hDC, &item.rcItem, &app.scene.borrow().frame, [x, y + item.rcItem.top], |canvas| {
        let (w, h) = (canvas.width as f32, canvas.height as f32);
        if selected || app.hot.get() == (LIST, index) {
            let border = (selected && keyboard_focus(item.hwndItem)).then_some(TEXT);
            canvas.rect([0.0, 1.0, w, h - 2.0], SURFACE, if selected { 255 } else { 120 }, border);
        }
        check(app, canvas, &RECT { left: app.px(6), ..canvas.area() }, active);
        let mut right = canvas.width - app.px(8);
        if key != 0 {
            let key = key_name(key);
            let width = canvas.text_width(&key, app.font(SMALL)).min(app.px(96));
            canvas.text(&key, RECT { left: right - width, right, ..canvas.area() }, DT_LEFT, app.font(SMALL), MUTED);
            right -= width + app.px(8);
        }
        canvas.text(&name, RECT { left: app.px(30), right, ..canvas.area() }, DT_LEFT, app.font(BODY), TEXT);
    });
}

pub fn slider(app: &App, window: HWND, hdc: HDC) {
    let id = unsafe { GetDlgCtrlID(window) };
    let index = (id - SLIDER) as usize;
    let (min, max) = RANGES[index];
    let value = unsafe { SendMessageW(window, TBM_GETPOS, 0, 0) } as i32;
    buffered(hdc, &client(window), &app.scene.borrow().frame, app.origin(window), |canvas| {
        let (w, h, handle) = (canvas.width as f32, canvas.height as f32, app.px(SLIDER_HANDLE) as f32);
        let x = ((w - handle) * (value - min) as f32 / (max - min) as f32).round();
        let hot = app.hot.get().0 == id;
        canvas.rect([0.0, 0.0, w, h], if hot { SURFACE_HOT } else { SURFACE }, 255, keyboard_focus(window).then_some(TEXT));
        canvas.rect([1.0, 1.0, x, h - 2.0], FILL, 255, None);
        canvas.rect([x, 0.0, handle, h], if hot { ACCENT_HOT } else { ACCENT }, 255, None);
        canvas.text(&display_value(index, value), RECT { left: app.px(10), ..canvas.area() }, DT_LEFT, app.font(BODY), TEXT);
    });
}
