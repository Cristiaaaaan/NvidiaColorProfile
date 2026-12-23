//! Cosa succede quando si usa la finestra: selezione, modifica, salvataggio, tasti rapidi.

use std::cell::{Cell, RefCell};
use std::mem::size_of;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::language::{self, LANGUAGES, tr};
use crate::nvidia::{self, Monitor, wide};
use crate::paint::*;
use crate::profiles::{self, Config, Profile, RANGES};
use crate::scene::Scene;
use crate::shell;
use crate::window::*;

/// Id del tasto "profilo successivo", l'ultimo ammesso: gli altri sono le posizioni dei profili.
const CYCLE_HOTKEY: i32 = 0xBFFF;

pub struct App {
    pub window: HWND,
    pub children: Vec<Child>,
    pub config: RefCell<Config>,
    pub selected: Cell<usize>,
    pub active: RefCell<Option<String>>,
    /// Il tasto mostrato nella scheda, non ancora salvato.
    pub chosen_key: Cell<u32>,
    /// KEY o CYCLE mentre aspetta un tasto, altrimenti 0.
    pub capturing: Cell<i32>,
    pub confirming_delete: Cell<bool>,
    pub message_is_error: Cell<bool>,
    /// Controllo sotto il mouse; per la lista anche la riga.
    pub hot: Cell<(i32, usize)>,
    pub registered: Cell<usize>,
    pub scale: Cell<f32>,
    pub fonts: Cell<[HFONT; 2]>,
    pub scene: RefCell<Scene>,
    pub field: HBRUSH,
    /// Il controllo che aveva la tastiera quando la finestra è passata dietro.
    pub focus: Cell<HWND>,
    /// Il messaggio con cui Windows avvisa che la barra delle applicazioni è (ri)partita.
    pub taskbar_created: u32,
}

impl App {
    pub fn item(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(self.window, id) }
    }

    pub fn px(&self, value: i32) -> i32 {
        (value as f32 * self.scale.get()).round() as i32
    }

    pub fn font(&self, index: usize) -> HFONT {
        self.fonts.get()[index]
    }

    /// Dove si trova un controllo nella finestra.
    pub fn origin(&self, control: HWND) -> [i32; 2] {
        let mut point = POINT { x: 0, y: 0 };
        unsafe { MapWindowPoints(control, self.window, &mut point, 1) };
        [point.x, point.y]
    }

    /// La riga della lista sotto il punto, se c'è.
    pub fn row_at(&self, point: LPARAM) -> Option<usize> {
        let found = self.send(LIST, LB_ITEMFROMPOINT, 0, point) as usize;
        (found >> 16 == 0 && found < self.config.borrow().profiles.len()).then_some(found)
    }

    /// Nome, tasto e stato di un profilo della lista.
    pub fn row(&self, index: usize) -> Option<(String, u32, bool)> {
        let config = self.config.borrow();
        let profile = config.profiles.get(index)?;
        Some((profile.name.clone(), profile.key, self.active.borrow().as_ref() == Some(&profile.name)))
    }

    pub fn selected_is_active(&self) -> bool {
        self.row(self.selected.get()).is_some_and(|(_, _, active)| active)
    }

    pub fn send(&self, id: i32, message: u32, wparam: usize, lparam: isize) -> isize {
        unsafe { SendMessageW(self.item(id), message, wparam, lparam) }
    }

    pub fn fill_list(&self) {
        self.send(LIST, WM_SETREDRAW, 0, 0);
        self.send(LIST, LB_RESETCONTENT, 0, 0);
        for profile in &self.config.borrow().profiles {
            self.send(LIST, LB_ADDSTRING, 0, wide(&profile.name).as_ptr() as isize);
        }
        self.send(LIST, WM_SETREDRAW, 1, 0);
    }

    pub fn select(&self, index: usize) {
        let profile = self.config.borrow().profiles[index].clone();
        self.selected.set(index);
        self.chosen_key.set(profile.key);
        self.send(LIST, LB_SETCURSEL, index, 0);
        for (i, value) in profile.values.into_iter().enumerate() {
            self.send(SLIDER + i as i32, TBM_SETPOS, 1, value as isize);
            repaint(self.item(SLIDER + i as i32));
        }
        set_text(self.item(NAME_EDIT), &profile.name);
        repaint(self.item(LIST));
        self.refresh();
    }

    /// Quello che si vede nella scheda, salvato o no.
    fn form(&self) -> Profile {
        Profile {
            name: get_text(self.item(NAME_EDIT)).replace('\t', " ").trim().into(),
            values: std::array::from_fn(|i| self.send(SLIDER + i as i32, TBM_GETPOS, 0, 0) as i32),
            key: self.chosen_key.get(),
        }
    }

    /// Allinea testi e pulsanti a quello che si vede nella scheda.
    pub fn refresh(&self) {
        let form = self.form();
        let (changed, count, cycle_key) = {
            let config = self.config.borrow();
            (form != config.profiles[self.selected.get()], config.profiles.len(), config.cycle_key)
        };
        for (id, key) in [(KEY, form.key), (CYCLE, cycle_key)] {
            let text = match key {
                _ if self.capturing.get() == id => tr!("Premi un tasto…", "Press a key…", "Pulsa una tecla…"),
                0 => tr!("Imposta tasto", "Set key", "Asignar tecla"),
                _ => key_name(key),
            };
            set_text(self.item(id), &text);
        }
        let delete = if self.confirming_delete.get() { tr!("Confermi?", "Confirm?", "¿Seguro?") } else { tr!("Elimina", "Delete", "Eliminar") };
        set_text(self.item(DELETE), &delete);
        let toggle = if self.selected_is_active() { tr!("Rimuovi", "Remove", "Quitar") } else { tr!("Avvia", "Apply", "Aplicar") };
        set_text(self.item(TOGGLE), &toggle);
        self.enable(SAVE, changed);
        self.enable(DELETE, count > 1);
    }

    fn enable(&self, id: i32, enabled: bool) {
        unsafe {
            let window = self.item(id);
            if !enabled && GetFocus() == window {
                SetFocus(self.item(LIST)); // un controllo spento non deve tenersi la tastiera
            }
            if (IsWindowEnabled(window) != 0) != enabled {
                EnableWindow(window, enabled as i32);
            }
        }
    }

    pub fn show_message(&self, text: &str, error: bool) {
        self.message_is_error.set(error);
        set_text(self.item(MESSAGE), text);
    }

    pub fn report(&self, result: Result<(), String>) {
        self.show_message(result.as_ref().err().map_or("", |e| e), result.is_err());
    }

    /// Esegue un'azione e mostra come è finita.
    pub fn perform(&self, action: impl FnOnce(&App) -> Result<(), String>) {
        self.confirming_delete.set(false);
        self.capturing.set(0);
        self.report(action(self));
        self.active.replace(profiles::active_name());
        repaint(self.item(LIST));
        self.refresh();
    }

    /// Prima su disco, poi in memoria: se il salvataggio fallisce non cambia niente.
    fn change(&self, edit: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut config = self.config.borrow().clone();
        edit(&mut config);
        config.save()?;
        self.config.replace(config);
        Ok(())
    }

    fn create(&self) -> Result<(), String> {
        let mut profile = self.form();
        profile.key = 0;
        let last = self.config.borrow().profiles.len();
        let taken = |name: &String| self.config.borrow().profiles.iter().any(|p| p.name == *name);
        profile.name = (last + 1..).map(|n| tr!("Profilo {n}", "Profile {n}", "Perfil {n}")).find(|name| !taken(name)).unwrap_or_default();
        self.change(|config| config.profiles.push(profile))?;
        self.fill_list();
        self.select(last);
        unsafe { SetFocus(self.item(NAME_EDIT)) };
        self.send(NAME_EDIT, EM_SETSEL, 0, -1);
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        if self.selected_is_active() {
            profiles::remove()?;
        }
        let index = self.selected.get();
        self.change(|config| {
            config.profiles.remove(index);
        })?;
        self.fill_list();
        self.select(index.saturating_sub(1));
        self.register_keys()
    }

    fn save(&self) -> Result<(), String> {
        let (index, form) = (self.selected.get(), self.form());
        {
            let config = self.config.borrow();
            let others = || config.profiles.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, p)| p);
            if form == config.profiles[index] {
                return Ok(());
            }
            if form.name.is_empty() {
                return Err(tr!("Dai un nome al profilo.", "Give the profile a name.", "Ponle un nombre al perfil."));
            }
            if others().any(|p| p.name == form.name) {
                return Err(tr!("Esiste già un profilo \"{}\".", "A profile \"{}\" already exists.", "Ya existe un perfil \"{}\".", form.name));
            }
            if form.key != 0 {
                if let Some(owner) = others().find(|p| p.key == form.key) {
                    return Err(key_taken(form.key, owner));
                }
                if form.key == config.cycle_key {
                    return Err(tr!(
                        "{} è già il tasto del profilo successivo.",
                        "{} is already the next profile key.",
                        "{} ya es la tecla del perfil siguiente.",
                        key_name(form.key)
                    ));
                }
            }
        }
        let was_active = self.selected_is_active();
        self.change(|config| config.profiles[index] = form.clone())?;
        self.fill_list();
        self.select(index);
        if was_active {
            self.apply(&form)?;
        }
        self.register_keys()
    }

    /// "Avvia" salva anche la scheda, così applica sempre i numeri che si vedono.
    pub fn toggle(&self) -> Result<(), String> {
        if self.selected_is_active() {
            return profiles::remove();
        }
        self.save()?;
        let profile = self.config.borrow().profiles[self.selected.get()].clone();
        self.apply(&profile)
    }

    pub fn apply(&self, profile: &Profile) -> Result<(), String> {
        let monitor = self.config.borrow().monitor;
        profiles::apply(profile, monitor)
    }

    pub fn show_monitor(&self) {
        let chosen = self.config.borrow().monitor;
        let missing = |_| tr!("Non collegato", "Not connected", "No conectado");
        set_text(self.item(MONITOR), &nvidia::monitor(chosen).map_or_else(missing, |m| label(&m)));
    }

    /// Il menu a tendina di un pulsante.
    fn drop_down(&self, id: i32, entries: &[(String, bool)]) -> Option<usize> {
        let button = self.item(id);
        let mut corner = POINT { x: 0, y: client(button).bottom };
        unsafe { ClientToScreen(button, &mut corner) };
        shell::menu(self.window, entries, corner)
    }

    fn choose_language(&self) -> Result<(), String> {
        let entries: Vec<_> = LANGUAGES.iter().enumerate().map(|(i, (_, name))| (name.to_string(), i == language::current())).collect();
        let Some(index) = self.drop_down(LANGUAGE, &entries) else { return Ok(()) };
        language::choose(index)?;
        self.translate();
        Ok(())
    }

    fn choose_monitor(&self) -> Result<(), String> {
        let monitors = nvidia::monitors()?;
        let chosen = self.config.borrow().monitor;
        let entries: Vec<_> = monitors.iter().map(|m| (label(m), if chosen == 0 { m.primary } else { m.id == chosen })).collect();
        let Some(index) = self.drop_down(MONITOR, &entries) else { return Ok(()) };

        // Il monitor lasciato torna ai suoi colori, il profilo passa su quello nuovo.
        let active = profiles::active_name();
        profiles::remove()?;
        self.change(|config| config.monitor = monitors[index].id)?;
        self.show_monitor();
        let profile = self.config.borrow().profiles.iter().find(|p| Some(&p.name) == active.as_ref()).cloned();
        profile.map_or(Ok(()), |profile| self.apply(&profile))
    }

    fn toggle_startup(&self) -> Result<(), String> {
        let result = shell::set_start_with_windows(!shell::starts_with_windows());
        self.show_startup();
        result
    }

    pub fn show_startup(&self) {
        self.send(STARTUP, BM_SETCHECK, shell::starts_with_windows() as usize, 0);
        self.show_scene();
    }

    /// Vale per tutti i profili, quindi si salva subito.
    fn set_cycle_key(&self, key: u32) -> Result<(), String> {
        if let Some(owner) = self.config.borrow().profiles.iter().find(|p| key != 0 && p.key == key) {
            return Err(key_taken(key, owner));
        }
        self.change(|config| config.cycle_key = key)?;
        self.register_keys()
    }

    pub fn register_keys(&self) -> Result<(), String> {
        let config = self.config.borrow();
        let keys = config.profiles.iter().enumerate().map(|(i, p)| (i as i32, p.key)).chain([(CYCLE_HOTKEY, config.cycle_key)]);
        let mut busy = Vec::new();
        unsafe {
            for id in (0..self.registered.replace(config.profiles.len()) as i32).chain([CYCLE_HOTKEY]) {
                UnregisterHotKey(self.window, id);
            }
            for (id, key) in keys.filter(|(_, key)| *key != 0) {
                // NOREPEAT: tenere premuto conta una volta sola.
                if RegisterHotKey(self.window, id, key >> 16 | MOD_NOREPEAT, key & 0xFFFF) == 0 {
                    busy.push(key_name(key));
                }
            }
        }
        if busy.is_empty() {
            return Ok(());
        }
        Err(tr!("Già usati da un altro programma: {}", "Already used by another program: {}", "Ya en uso por otro programa: {}", busy.join(", ")))
    }

    pub fn hotkey(&self, id: i32) {
        let key = {
            let config = self.config.borrow();
            if id == CYCLE_HOTKEY { config.cycle_key } else { config.profiles[id as usize].key }
        };
        if self.capturing.get() != 0 {
            return self.choose_key(key); // sta scegliendo un tasto, non cambiando profilo
        }
        self.perform(|app| {
            let index = match id {
                CYCLE_HOTKEY => app.config.borrow().next(profiles::active_name().as_deref()),
                _ => id as usize,
            };
            let profile = app.config.borrow().profiles[index].clone();
            let result = match profiles::active_name() {
                Some(active) if id != CYCLE_HOTKEY && active == profile.name => profiles::remove(),
                _ => app.apply(&profile),
            };
            app.select(index);
            result
        });
    }

    fn choose_key(&self, key: u32) {
        if self.capturing.get() == CYCLE {
            return self.perform(|app| app.set_cycle_key(key));
        }
        self.chosen_key.set(key);
        self.perform(|_| Ok(()));
    }

    fn start_capture(&self, id: i32) {
        self.perform(|_| Ok(()));
        self.capturing.set(id);
        self.show_message(&tr!("Esc annulla, Canc toglie il tasto.", "Esc cancels, Del clears the key.", "Esc cancela, Supr quita la tecla."), false);
        self.refresh();
    }

    pub fn command(&self, id: i32, code: u32) {
        let clicked = code == BN_CLICKED as u32 || code == BN_DOUBLECLICKED as u32;
        match id {
            LIST if code == LBN_SELCHANGE as u32 => {
                self.select(self.send(LIST, LB_GETCURSEL, 0, 0).max(0) as usize);
                self.perform(|_| Ok(()));
            }
            NAME_EDIT if code == EN_CHANGE as u32 => self.refresh(),
            NAME_EDIT if code == EN_SETFOCUS as u32 || code == EN_KILLFOCUS as u32 => self.show_scene(),
            MONITOR if clicked => self.perform(App::choose_monitor),
            LANGUAGE if clicked => self.perform(App::choose_language),
            STARTUP if clicked => self.perform(App::toggle_startup),
            CREATE if clicked => self.perform(App::create),
            DELETE if clicked && self.confirming_delete.get() => self.perform(App::delete),
            DELETE if clicked => {
                self.confirming_delete.set(true);
                self.refresh();
            }
            KEY | CYCLE if clicked => self.start_capture(id),
            TOGGLE if clicked => self.perform(App::toggle),
            SAVE if clicked => self.perform(App::save),
            IDOK => self.perform(App::save), // Invio
            _ => {}
        }
    }

    /// Porta il cursore dove si trova il mouse.
    pub fn drag(&self, slider: HWND, lparam: LPARAM) {
        let (min, max) = RANGES[unsafe { GetDlgCtrlID(slider) - SLIDER } as usize];
        let (handle, width) = (self.px(SLIDER_HANDLE), client(slider).right);
        let position = ((lparam as i16 as i32 - handle / 2) as f32 / (width - handle) as f32).clamp(0.0, 1.0);
        let value = min + (position * (max - min) as f32).round() as i32;
        unsafe { SendMessageW(slider, TBM_SETPOS, 1, value as isize) };
        repaint(slider);
        self.refresh();
    }

    pub fn hover(&self, control: HWND, lparam: LPARAM) {
        unsafe {
            let id = GetDlgCtrlID(control);
            let row = if id == LIST { self.row_at(lparam).unwrap_or(usize::MAX) } else { 0 };
            if self.hot.replace((id, row)) != (id, row) {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: control, dwHoverTime: 0 };
                TrackMouseEvent(&mut track);
                repaint(control);
            }
        }
    }

    /// Un tasto premuto mentre KEY o CYCLE aspetta.
    pub fn captured(&self, key: u32) {
        let held = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
        let modifiers = [(VK_MENU, MOD_ALT), (VK_CONTROL, MOD_CONTROL), (VK_SHIFT, MOD_SHIFT)];
        let modifiers = modifiers.into_iter().filter(|(key, _)| held(*key)).fold(0, |all, (_, flag)| all | flag);
        match key as u16 {
            VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN => {}
            VK_ESCAPE if modifiers == 0 => self.perform(|_| Ok(())),
            VK_DELETE | VK_BACK if modifiers == 0 => self.choose_key(0),
            _ => self.choose_key(modifiers << 16 | key),
        }
    }
}

fn label(monitor: &Monitor) -> String {
    if monitor.primary { tr!("{} (principale)", "{} (primary)", "{} (principal)", monitor.name) } else { monitor.name.clone() }
}

fn key_taken(key: u32, owner: &Profile) -> String {
    tr!("{} è già il tasto di \"{}\".", "{} is already the key of \"{}\".", "{} ya es la tecla de \"{}\".", key_name(key), owner.name)
}

pub fn client(window: HWND) -> RECT {
    let mut area = RECT::default();
    unsafe { GetClientRect(window, &mut area) };
    area
}

pub fn get_text(window: HWND) -> String {
    let mut buffer = [0u16; 128];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

pub fn set_text(window: HWND, text: &str) {
    if get_text(window) != text {
        unsafe { SetWindowTextW(window, wide(text).as_ptr()) };
    }
}

pub fn key_name(key: u32) -> String {
    let mut name = String::new();
    for (flag, label) in [(MOD_CONTROL, "Ctrl+".into()), (MOD_ALT, "Alt+".into()), (MOD_SHIFT, tr!("Maiusc+", "Shift+", "Mayús+"))] {
        if key >> 16 & flag != 0 {
            name += &label;
        }
    }
    let mut buffer = [0u16; 32];
    let length = unsafe {
        let scan = MapVirtualKeyW(key & 0xFFFF, MAPVK_VK_TO_VSC_EX);
        let extended = (scan >> 8 == 0xE0) as u32;
        GetKeyNameTextW(((scan & 0xFF) << 16 | extended << 24) as i32, buffer.as_mut_ptr(), buffer.len() as i32)
    };
    match length {
        0 => name + &tr!("Tasto {}", "Key {}", "Tecla {}", key & 0xFFFF),
        _ => name + &String::from_utf16_lossy(&buffer[..length as usize]),
    }
}
