//! La finestra: controlli, misure ed eventi. I controlli sono quelli nativi di Windows, così tastiera
//! e lettori di schermo funzionano, ma li disegna `draw.rs`.

use std::cell::{Cell, OnceCell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::rc::Rc;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, NIM_ADD, NIM_DELETE, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::PCWSTR;
use windows_sys::w;

use crate::draw;
use crate::language::tr;
use crate::nvidia::wide;
use crate::paint::{self, *};
use crate::profiles::{self, Config, RANGES};
use crate::scene::Scene;
use crate::shell;
use crate::ui::{App, client, set_text};

pub const NAME: PCWSTR = w!("NvidiaColorProfile");

// Id dei controlli. I cursori e i loro valori occupano 4 id consecutivi.
pub const LIST: i32 = 100;
pub const CREATE: i32 = 101;
pub const CYCLE: i32 = 102;
pub const NAME_EDIT: i32 = 103;
pub const DELETE: i32 = 104;
pub const KEY: i32 = 105;
pub const SAVE: i32 = 106;
pub const TOGGLE: i32 = 107;
pub const MESSAGE: i32 = 108;
pub const SLIDER: i32 = 110;
pub const MONITOR: i32 = 120;
pub const STARTUP: i32 = 121;
pub const LANGUAGE: i32 = 122;
const LABEL: i32 = 130;
pub const SECTION: i32 = 131;

// Mancano in windows-sys.
pub const TBM_GETPOS: u32 = WM_USER;

// Misure a 96 DPI.
pub const SIZE: [i32; 2] = [760, 440];
pub const PANELS: [[i32; 4]; 3] = [[0, 0, 56, 440], [58, 0, 240, 440], [300, 0, 460, 440]];
pub const NAME_FRAME: [i32; 4] = [320, 38, 322, 28];
pub const SLIDER_HANDLE: i32 = 4;
/// Nella lista, il quadratino a sinistra accende e spegne il profilo.
const CHECK_WIDTH: i32 = 28;
const ITEM_HEIGHT: i32 = 28;

pub const FRAME_TIMER: usize = 1;
pub const FRAME_MS: u32 = 31; // 32 al secondo: bastano per un movimento lento e costano metà di 64

// Posizioni in App::fonts.
pub const BODY: usize = 0;
pub const SMALL: usize = 1;

pub struct Child {
    pub window: HWND,
    /// Il testo nella lingua scelta; None se dipende da altro e lo scrive `ui.rs`.
    text: Option<fn() -> String>,
    place: [i32; 4],
    font: usize,
    /// Lascia vedere lo sfondo, quindi va ridisegnato quando si muove.
    pub see_through: bool,
}

thread_local! {
    static APP: OnceCell<Rc<App>> = const { OnceCell::new() };
}

/// None finché la finestra non è pronta.
fn app() -> Option<Rc<App>> {
    APP.with(|app| app.get().cloned())
}

/// `background`: parte con Windows, nascosta vicino all'orologio.
pub fn run(config: Config, background: bool) {
    unsafe {
        paint::start();
        shell::dark_menus();
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hIcon: LoadIconW(instance, 1 as PCWSTR),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: NAME,
            ..zeroed()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let window = CreateWindowExW(0, NAME, NAME, style, CW_USEDEFAULT, CW_USEDEFAULT, 0, 0, null_mut(), null_mut(), instance, null());
        let look = [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32),
            (DWMWA_CAPTION_COLOR, colorref(PANEL)),
            (DWMWA_BORDER_COLOR, colorref(GLOW_BOTTOM)),
        ];
        for (attribute, value) in look {
            DwmSetWindowAttribute(window, attribute as u32, (&raw const value).cast(), 4);
        }

        let scale = GetDpiForWindow(window) as f32 / 96.0;
        let app = Rc::new(App {
            window,
            children: create_children(window),
            config: RefCell::new(config),
            selected: Cell::new(0),
            active: RefCell::new(profiles::active_name()),
            chosen_key: Cell::new(0),
            capturing: Cell::new(0),
            confirming_delete: Cell::new(false),
            message_is_error: Cell::new(false),
            hot: Cell::new((0, 0)),
            registered: Cell::new(0),
            scale: Cell::new(scale),
            fonts: Cell::new([null_mut(); 2]),
            scene: RefCell::new(Scene::new(scale)),
            field: CreateSolidBrush(colorref(SURFACE)),
            focus: Cell::new(null_mut()),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        });
        APP.with(|cell| cell.set(app.clone()).ok());

        app.layout();
        app.place_window(style);
        app.fill_list();
        let active = app.config.borrow().profiles.iter().position(|p| Some(&p.name) == app.active.borrow().as_ref());
        app.select(active.unwrap_or(0));
        app.show_monitor();
        app.show_startup();
        app.focus.set(app.item(LIST));
        shell::tray_icon(window, NIM_ADD);
        app.perform(|app| {
            let keys = app.register_keys();
            if let (true, Some(index)) = (background, active) {
                // Il PC è appena partito: rimette i colori del profilo rimasto attivo.
                let profile = app.config.borrow().profiles[index].clone();
                app.apply(&profile)?;
            }
            keys
        });
        if !background {
            app.open();
        }

        let mut message = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

fn create_children(parent: HWND) -> Vec<Child> {
    let mut children = Vec::new();
    let mut add = |class: PCWSTR, text: Option<fn() -> String>, style: u32, id: i32, place: [i32; 4], font: usize| unsafe {
        let style = WS_CHILD | WS_VISIBLE | style;
        let name = wide(&text.map_or(String::new(), |text| text()));
        let window = CreateWindowExW(0, class, name.as_ptr(), style, 0, 0, 0, 0, parent, id as HMENU, null_mut(), null());
        if class != WC_EDITW {
            SetWindowSubclass(window, Some(control_proc), 0, 0);
        }
        let see_through = class == WC_STATICW || matches!(id, LIST | STARTUP);
        children.push(Child { window, text, place, font, see_through });
        window
    };
    // L'ordine è quello del tasto Tab; ogni etichetta precede il controllo che descrive.
    let button = WS_TABSTOP | BS_OWNERDRAW as u32;
    let list = WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32;
    add(WC_STATICW, Some(|| tr!("Profili", "Profiles", "Perfiles")), 0, SECTION, [76, 14, 204, 18], BODY);
    let list = add(WC_LISTBOXW, None, list, LIST, [70, 38, 216, 6 * ITEM_HEIGHT], BODY);
    add(WC_BUTTONW, Some(|| tr!("Nuovo profilo", "New profile", "Nuevo perfil")), button, CREATE, [76, 214, 204, 28], BODY);
    add(WC_STATICW, Some(|| tr!("Impostazioni", "Settings", "Ajustes")), 0, SECTION, [76, 262, 204, 18], BODY);
    add(WC_STATICW, Some(|| "Monitor".into()), 0, LABEL, [76, 284, 204, 18], BODY);
    add(WC_BUTTONW, None, button, MONITOR, [76, 304, 204, 28], BODY);
    add(WC_STATICW, Some(|| tr!("Tasto profilo successivo", "Next profile key", "Tecla de perfil siguiente")), 0, LABEL, [76, 340, 204, 18], BODY);
    add(WC_BUTTONW, None, button, CYCLE, [76, 360, 204, 28], BODY);
    let check = WS_TABSTOP | BS_CHECKBOX as u32;
    add(WC_BUTTONW, Some(|| tr!("Apri all'avvio di Windows", "Start with Windows", "Iniciar con Windows")), check, STARTUP, [76, 400, 204, 20], BODY);
    add(WC_BUTTONW, Some(|| tr!("IT", "EN", "ES")), button, LANGUAGE, [8, 396, 40, 28], BODY);

    add(WC_STATICW, Some(|| tr!("Nome", "Name", "Nombre")), 0, SECTION, [320, 14, 200, 18], BODY);
    let name = add(WC_EDITW, None, WS_TABSTOP | ES_AUTOHSCROLL as u32, NAME_EDIT, [328, 43, 306, 18], BODY);
    add(WC_BUTTONW, None, button, DELETE, [650, 38, 90, 28], BODY);
    add(WC_STATICW, Some(|| tr!("Colori", "Colors", "Colores")), 0, SECTION, [320, 82, 200, 18], BODY);
    let sliders: [fn() -> String; 4] = [
        || tr!("Luminosità", "Brightness", "Brillo"),
        || tr!("Contrasto", "Contrast", "Contraste"),
        || "Gamma".into(),
        || tr!("Vividezza digitale", "Digital vibrance", "Digital Vibrance"),
    ];
    for (i, label) in sliders.into_iter().enumerate() {
        let (id, y) = (i as i32, 104 + 50 * i as i32);
        add(WC_STATICW, Some(label), 0, LABEL, [320, y, 250, 18], BODY);
        let slider = add(TRACKBAR_CLASSW, Some(label), WS_TABSTOP | (TBS_HORZ | TBS_NOTICKS) as u32, SLIDER + id, [320, y + 20, 420, 20], BODY);
        let (min, max) = RANGES[i];
        unsafe {
            SendMessageW(slider, TBM_SETRANGEMIN, 0, min as LPARAM);
            SendMessageW(slider, TBM_SETRANGEMAX, 0, max as LPARAM);
            SendMessageW(slider, TBM_SETPAGESIZE, 0, ((max - min) / 10) as LPARAM);
        }
    }
    add(WC_STATICW, Some(|| tr!("Tasto rapido", "Hotkey", "Tecla rápida")), 0, LABEL, [320, 321, 200, 18], BODY);
    add(WC_BUTTONW, None, button, KEY, [600, 316, 140, 28], BODY);
    add(WC_STATICW, None, 0, MESSAGE, [320, 358, 420, 18], SMALL);
    add(WC_BUTTONW, Some(|| tr!("Salva", "Save", "Guardar")), button, SAVE, [320, 386, 110, 34], BODY);
    add(WC_BUTTONW, None, button, TOGGLE, [438, 386, 302, 34], BODY);
    unsafe {
        SetWindowTheme(list, w!("DarkMode_Explorer"), null());
        SendMessageW(name, EM_SETLIMITTEXT, 40, 0);
    }
    children
}

impl App {
    fn layout(&self) {
        let fonts = [(13, FW_BOLD), (12, FW_NORMAL)].map(|(size, weight)| paint::font(self.px(size), weight));
        for old in self.fonts.replace(fonts) {
            unsafe { DeleteObject(old) };
        }
        for Child { window, place, font, .. } in &self.children {
            let [x, y, w, h] = place.map(|v| self.px(v));
            unsafe {
                SetWindowPos(*window, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                SendMessageW(*window, WM_SETFONT, fonts[*font] as usize, 1);
            }
        }
        self.send(LIST, LB_SETITEMHEIGHT, 0, self.px(ITEM_HEIGHT) as isize);
        self.show_scene();
    }

    /// Riscrive tutto nella lingua appena scelta, tranne quello che aggiorna già `refresh`.
    pub fn translate(&self) {
        for child in &self.children {
            if let Some(text) = child.text {
                set_text(child.window, &text());
            }
        }
        self.show_monitor();
        self.show_scene();
    }

    /// Dimensione giusta per i DPI del monitor, al centro dell'area di lavoro.
    fn place_window(&self, style: u32) {
        unsafe {
            let mut frame = RECT { left: 0, top: 0, right: self.px(SIZE[0]), bottom: self.px(SIZE[1]) };
            AdjustWindowRectExForDpi(&mut frame, style, FALSE, 0, GetDpiForWindow(self.window));
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..zeroed() };
            GetMonitorInfoW(MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST), &mut monitor);
            let area = monitor.rcWork;
            let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
            SetWindowPos(self.window, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Compone lo sfondo e fa ridisegnare chi lo lascia vedere.
    pub fn show_scene(&self) {
        let scene = self.scene.borrow();
        scene.compose();
        draw::name_frame(self, &scene.frame);
        repaint(self.window);
        for child in self.children.iter().filter(|child| child.see_through) {
            unsafe {
                if GetDlgCtrlID(child.window) != LIST {
                    draw::label(self, child.window, &scene.frame);
                }
                InvalidateRect(child.window, null(), TRUE);
            }
        }
    }

    /// Un fotogramma. Si ferma da sola appena la finestra non è in primo piano: mentre si gioca non costa niente.
    pub fn animate(&self) {
        let mut cursor = POINT::default();
        unsafe {
            if GetForegroundWindow() != self.window || IsWindowVisible(self.window) == 0 || IsIconic(self.window) != 0 {
                KillTimer(self.window, FRAME_TIMER);
                return;
            }
            GetCursorPos(&mut cursor);
            ScreenToClient(self.window, &mut cursor);
            let inside = PtInRect(&client(self.window), cursor) != 0;
            self.scene.borrow_mut().advance(inside.then_some([cursor.x, cursor.y]));
        }
        self.show_scene();
    }

    pub fn start_animation(&self) {
        unsafe { SetTimer(self.window, FRAME_TIMER, FRAME_MS, None) };
    }

    pub fn open(&self) {
        unsafe {
            ShowWindow(self.window, SW_RESTORE);
            SetForegroundWindow(self.window);
        }
        self.start_animation();
    }

    /// Clic sull'icona vicino all'orologio.
    pub fn tray(&self, event: u32) {
        match event {
            WM_LBUTTONUP => self.open(),
            WM_RBUTTONUP => unsafe {
                let mut cursor = POINT::default();
                GetCursorPos(&mut cursor);
                SetForegroundWindow(self.window); // altrimenti il menu non si chiude cliccando altrove
                let entries = [tr!("Apri", "Open", "Abrir"), tr!("Esci", "Exit", "Salir")].map(|text| (text, false));
                match shell::menu(self.window, &entries, cursor) {
                    Some(0) => self.open(),
                    Some(_) => {
                        DestroyWindow(self.window);
                    }
                    None => {}
                }
            },
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let Some(app) = app() else { return DefWindowProcW(window, message, wparam, lparam) };
        match message {
            WM_COMMAND => app.command((wparam & 0xFFFF) as i32, (wparam >> 16) as u32),
            WM_HSCROLL => {
                repaint(lparam as HWND);
                app.refresh();
            }
            WM_HOTKEY => app.hotkey(wparam as i32),
            WM_DRAWITEM => draw::item(&app, &*(lparam as *const DRAWITEMSTRUCT)),
            WM_NOTIFY => {
                let slider = &*(lparam as *const NMCUSTOMDRAW);
                if slider.hdr.code == NM_CUSTOMDRAW && slider.dwDrawStage == CDDS_PREPAINT {
                    draw::slider(&app, slider.hdr.hwndFrom, slider.hdc);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }
            }
            WM_CTLCOLOREDIT => {
                SetTextColor(wparam as HDC, colorref(TEXT));
                SetBkColor(wparam as HDC, colorref(SURFACE));
                return app.field as LRESULT;
            }
            WM_CTLCOLORLISTBOX => return GetStockObject(NULL_BRUSH) as LRESULT, // la dipinge draw::below_rows
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut paint = zeroed();
                let hdc = BeginPaint(window, &mut paint);
                app.scene.borrow().frame.copy_to(hdc, &paint.rcPaint, [paint.rcPaint.left, paint.rcPaint.top]);
                EndPaint(window, &paint);
            }
            WM_TIMER => app.animate(),
            WM_ACTIVATE if wparam & 0xFFFF == WA_INACTIVE as usize => {
                if IsChild(window, GetFocus()) != 0 {
                    app.focus.set(GetFocus());
                }
            }
            WM_ACTIVATE => {
                SetFocus(app.focus.get());
                app.start_animation();
            }
            WM_SIZE if wparam == SIZE_MINIMIZED as usize => {
                ShowWindow(window, SW_HIDE); // resta solo l'icona vicino all'orologio
            }
            shell::TRAY => app.tray(lparam as u32 & 0xFFFF),
            WM_DISPLAYCHANGE => app.show_monitor(),
            WM_DPICHANGED => {
                let area = &*(lparam as *const RECT);
                let scale = (wparam & 0xFFFF) as f32 / 96.0;
                app.scale.set(scale);
                app.scene.replace(Scene::new(scale));
                SetWindowPos(window, null_mut(), area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE);
                app.layout();
            }
            WM_DESTROY => {
                shell::tray_icon(window, NIM_DELETE);
                PostQuitMessage(0);
            }
            _ if message == app.taskbar_created => shell::tray_icon(window, NIM_ADD),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
        0
    }
}

/// Aggiunge ai controlli l'aspetto, il passaggio del mouse, il trascinamento e la scelta dei tasti.
unsafe extern "system" fn control_proc(control: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let Some(app) = app() else { return DefSubclassProc(control, message, wparam, lparam) };
        let id = GetDlgCtrlID(control);
        let is_slider = (SLIDER..SLIDER + 4).contains(&id);
        let capturing = app.capturing.get() == id;
        let is_label = matches!(id, LABEL | SECTION | MESSAGE);
        match message {
            WM_PAINT if is_label || id == STARTUP => {
                let mut paint = zeroed();
                let hdc = BeginPaint(control, &mut paint);
                app.scene.borrow().frame.copy_to(hdc, &client(control), app.origin(control));
                EndPaint(control, &paint);
                return 0;
            }
            // Il controllo ridisegnerebbe subito il testo a modo suo.
            WM_SETTEXT if is_label || id == STARTUP => {
                let result = DefWindowProcW(control, message, wparam, lparam);
                app.show_scene();
                return result;
            }
            WM_MOUSEMOVE => {
                app.hover(control, lparam);
                if is_slider {
                    if GetCapture() == control {
                        app.drag(control, lparam);
                    }
                    return 0;
                }
            }
            WM_MOUSELEAVE => {
                app.hot.set((0, 0));
                repaint(control);
            }
            WM_LBUTTONDOWN if is_slider => {
                SetFocus(control);
                SetCapture(control);
                app.drag(control, lparam);
                return 0;
            }
            WM_LBUTTONUP if is_slider => {
                ReleaseCapture();
                return 0;
            }
            WM_LBUTTONUP if id == LIST => {
                let result = DefSubclassProc(control, message, wparam, lparam);
                if lparam as i16 as i32 <= app.px(CHECK_WIDTH) && app.row_at(lparam) == Some(app.selected.get()) {
                    app.perform(App::toggle);
                }
                return result;
            }
            // Scorrendo, Windows sposta i pixel già disegnati e lo sfondo non combacerebbe più.
            WM_VSCROLL | WM_MOUSEWHEEL | WM_KEYDOWN if id == LIST => {
                let result = DefSubclassProc(control, message, wparam, lparam);
                repaint(control);
                return result;
            }
            WM_ERASEBKGND => {
                if id == LIST {
                    draw::below_rows(&app, wparam as HDC);
                }
                return 1;
            }
            WM_GETDLGCODE if capturing => return DLGC_WANTALLKEYS as LRESULT,
            WM_KEYDOWN | WM_SYSKEYDOWN if capturing => {
                app.captured(wparam as u32);
                return 0;
            }
            WM_KILLFOCUS if capturing || id == DELETE && app.confirming_delete.get() => {
                app.capturing.set(0);
                app.confirming_delete.set(false);
                app.show_message("", false);
                app.refresh();
            }
            _ => {}
        }
        DefSubclassProc(control, message, wparam, lparam)
    }
}

