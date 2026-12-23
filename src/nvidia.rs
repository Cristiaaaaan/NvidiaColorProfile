//! Legge e scrive "Regola impostazioni colore desktop" del pannello di controllo NVIDIA.

use std::ffi::c_void;
use std::mem::{size_of, transmute, zeroed};
use std::ptr::null_mut;
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;
use windows_sys::{s, w};

use crate::language::tr;

/// Luminosità RGB, contrasto RGB, gamma RGB (100 = neutro) e vividezza (0-100).
pub type Colors = [i32; 10];

const RAMP_SIZE: usize = 1024;

#[repr(C)]
struct GammaCorrection {
    version: u32,
    ramp: [[f32; 3]; RAMP_SIZE],
    unknown: u32, // il driver accetta solo 1
}

#[repr(C)]
struct Vibrance {
    version: u32,
    current: i32,
    min: i32,
    max: i32,
    default: i32,
}

type QueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
type VibranceCall = unsafe extern "C" fn(*mut c_void, u32, *mut Vibrance) -> i32;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

fn load() -> Option<QueryInterface> {
    unsafe {
        let library = LoadLibraryExW(w!("nvapi64.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if library.is_null() {
            return None;
        }
        let query: QueryInterface = transmute(GetProcAddress(library, s!("nvapi_QueryInterface"))?);
        let initialize = query(0x0150E828);
        if initialize.is_null() {
            return None;
        }
        let initialize: unsafe extern "C" fn() -> i32 = transmute(initialize);
        (initialize() == 0).then_some(query)
    }
}

fn function(id: u32) -> Result<*const c_void, String> {
    static QUERY: LazyLock<Option<QueryInterface>> = LazyLock::new(load);
    let query = QUERY.ok_or_else(|| tr!("Driver NVIDIA non trovato.", "NVIDIA driver not found.", "No se encuentra el controlador de NVIDIA."))?;
    let function = unsafe { query(id) };
    if function.is_null() {
        return Err(tr!(
            "Funzione NVAPI {id:#010X} assente in questo driver.",
            "NVAPI function {id:#010X} is missing in this driver.",
            "Falta la función NVAPI {id:#010X} en este controlador."
        ));
    }
    Ok(function)
}

fn check(status: i32) -> Result<(), String> {
    if status == 0 {
        return Ok(());
    }
    let mut text = [0u8; 64];
    let message: unsafe extern "C" fn(i32, *mut u8) -> i32 = unsafe { transmute(function(0x6C2D048C)?) };
    unsafe { message(status, text.as_mut_ptr()) };
    let text = String::from_utf8_lossy(&text);
    let text = text.trim_end_matches('\0');
    Err(tr!("Il driver NVIDIA ha risposto: {text}", "The NVIDIA driver replied: {text}", "El controlador de NVIDIA respondió: {text}"))
}

pub struct Monitor {
    pub id: u32,
    pub name: String,
    pub primary: bool,
}

/// I monitor accesi e collegati alla scheda NVIDIA.
pub fn monitors() -> Result<Vec<Monitor>, String> {
    unsafe {
        let find: unsafe extern "C" fn(*const u8, *mut u32) -> i32 = transmute(function(0xAE457190)?);
        let (mut path_count, mut mode_count) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count);
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let status = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), null_mut());
        if status != ERROR_SUCCESS {
            return Err(tr!(
                "Windows non elenca i monitor (errore {status}).",
                "Windows does not list the monitors (error {status}).",
                "Windows no muestra la lista de monitores (error {status})."
            ));
        }
        let mut monitors = Vec::new();
        for path in &paths[..path_count as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of_val(&source) as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            DisplayConfigGetDeviceInfo(&mut source.header);
            let device = source.viewGdiDeviceName.map(|c| c as u8); // "\\.\DISPLAY1", solo ASCII
            let mut id = 0;
            if find(device.as_ptr(), &mut id) != 0 {
                continue; // è di un'altra scheda video
            }
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of_val(&target) as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            DisplayConfigGetDeviceInfo(&mut target.header);
            let name = String::from_utf16_lossy(&target.monitorFriendlyDeviceName);
            let position = modes.get(path.sourceInfo.Anonymous.modeInfoIdx as usize).map(|mode| mode.Anonymous.sourceMode.position);
            monitors.push(Monitor {
                id,
                name: match name.trim_end_matches('\0') {
                    "" => String::from_utf8_lossy(&device).trim_matches(['\0', '\\', '.']).into(),
                    name => name.into(),
                },
                primary: position.is_some_and(|p| (p.x, p.y) == (0, 0)),
            });
        }
        Ok(monitors)
    }
}

/// Il monitor con questo id; 0 è quello principale.
pub fn monitor(id: u32) -> Result<Monitor, String> {
    let wanted = |m: &Monitor| if id == 0 { m.primary } else { m.id == id };
    monitors()?.into_iter().find(wanted).ok_or_else(|| {
        tr!(
            "Il monitor scelto non è collegato alla scheda NVIDIA.",
            "The chosen monitor is not connected to the NVIDIA card.",
            "El monitor elegido no está conectado a la tarjeta NVIDIA."
        )
    })
}

fn vibrance(display: u32) -> Result<(*mut c_void, Vibrance), String> {
    unsafe {
        let find: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32 = transmute(function(0x96437923)?);
        let mut handle = null_mut();
        check(find(display, &mut handle))?;
        let get: VibranceCall = transmute(function(0x0E45002D)?);
        let mut vibrance = Vibrance { version: version::<Vibrance>(), ..zeroed() };
        check(get(handle, 0, &mut vibrance))?;
        Ok((handle, vibrance))
    }
}

fn registry_path(display: u32) -> Result<Vec<u16>, String> {
    let get: unsafe extern "C" fn(u32, u32, *mut [u32; 4]) -> i32 = unsafe { transmute(function(0xD4A859F2)?) };
    let mut guid = [0; 4];
    check(unsafe { get(display, 1, &mut guid) })?;
    let device = guid[1] ^ 0xF0000000;
    Ok(wide(&format!(r"Software\NVIDIA Corporation\Global\NVTweak\Devices\{device}-0\Color")))
}

/// Luminosità, contrasto e gamma RGB stanno in 9 valori consecutivi.
fn registry_name(index: usize) -> Vec<u16> {
    wide(&(3538946 + index).to_string())
}

pub fn read(display: u32) -> Result<Colors, String> {
    let path = registry_path(display)?;
    let mut colors = [100; 10];
    for (i, color) in colors[..9].iter_mut().enumerate() {
        let mut size = 4;
        let name = registry_name(i);
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut *color).cast(), &mut size)
        };
        // Se non c'è, il pannello usa il valore neutro.
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(tr!(
                "Non riesco a leggere le impostazioni NVIDIA (errore {status}).",
                "Cannot read the NVIDIA settings (error {status}).",
                "No se puede leer la configuración de NVIDIA (error {status})."
            ));
        }
    }
    colors[9] = vibrance(display)?.1.current;
    Ok(colors)
}

pub fn write(display: u32, colors: &Colors) -> Result<(), String> {
    let path = registry_path(display)?;
    let (handle, mut vibrance) = vibrance(display)?;
    vibrance.current = colors[9];
    let set_vibrance: VibranceCall = unsafe { transmute(function(0x4A82C2B1)?) };
    check(unsafe { set_vibrance(handle, 0, &mut vibrance) })?;

    let mut gamma = GammaCorrection { version: version::<GammaCorrection>(), ramp: [[0.0; 3]; RAMP_SIZE], unknown: 1 };
    for (i, rgb) in gamma.ramp.iter_mut().enumerate() {
        *rgb = std::array::from_fn(|c| curve(i, colors[c], colors[3 + c], colors[6 + c]));
    }
    let set_gamma: unsafe extern "C" fn(u32, *mut GammaCorrection) -> i32 = unsafe { transmute(function(0x7082A053)?) };
    check(unsafe { set_gamma(display, &mut gamma) })?;

    // Da qui il pannello legge i cursori, e il driver li riapplica al riavvio.
    let values = (0..9).map(|i| (registry_name(i), colors[i])).chain([(wide("NvCplGammaSet"), 1)]);
    for (name, value) in values {
        let status = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, path.as_ptr(), name.as_ptr(), REG_DWORD, (&raw const value).cast(), 4) };
        if status != ERROR_SUCCESS {
            return Err(tr!(
                "Non riesco a scrivere le impostazioni NVIDIA (errore {status}).",
                "Cannot write the NVIDIA settings (error {status}).",
                "No se puede escribir la configuración de NVIDIA (error {status})."
            ));
        }
    }
    thread::spawn(reload_open_panel);
    Ok(())
}

/// La curva del pannello NVIDIA, con i valori come li salva lui (100 = neutro).
fn curve(index: usize, brightness: i32, contrast: i32, gamma: i32) -> f32 {
    let x = index as f64 / (RAMP_SIZE - 1) as f64 - 0.5;
    let c = (contrast - 100) as f64 / 100.0;
    let x = if c <= 0.0 { x * (1.0 + c) } else { x / (1.0 - c) };
    let x = (x + 0.5 + (brightness - 100) as f64 / 100.0).clamp(0.0, 1.0);
    x.powf(100.0 / gamma as f64) as f32
}

/// Il pannello legge i valori solo quando entra nella pagina colori: se è già lì, esce e rientra.
fn reload_open_panel() {
    // Comandi interni di nvcplui.exe, uguali in ogni lingua.
    const HOME: usize = 0xA7F8;
    const BACK: usize = 0xA723;
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock();
    unsafe {
        let mut panel: HWND = null_mut();
        EnumWindows(Some(find_panel), &raw mut panel as LPARAM);
        if panel.is_null() || !color_page_visible(panel) {
            return;
        }
        PostMessageW(panel, WM_COMMAND, HOME, 0);
        // Se non esce, per esempio, il pannello sta chiedendo di salvare modifiche in sospeso.
        if wait_color_page(panel, false) {
            PostMessageW(panel, WM_COMMAND, BACK, 0);
            wait_color_page(panel, true);
        }
    }
}

unsafe extern "system" fn find_panel(window: HWND, found: LPARAM) -> BOOL {
    unsafe {
        if IsWindowVisible(window) == 0 {
            return TRUE;
        }
        let mut id = 0;
        GetWindowThreadProcessId(window, &mut id);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, id);
        if process.is_null() {
            return TRUE;
        }
        let (mut path, mut length) = ([0u16; 1024], 1024);
        QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if !String::from_utf16_lossy(&path[..length as usize]).ends_with(r"\nvcplui.exe") {
            return TRUE;
        }
        *(found as *mut HWND) = window;
        FALSE
    }
}

fn wait_color_page(panel: HWND, visible: bool) -> bool {
    (0..40).any(|_| {
        let done = color_page_visible(panel) == visible;
        if !done {
            thread::sleep(Duration::from_millis(50));
        }
        done
    })
}

fn color_page_visible(panel: HWND) -> bool {
    unsafe extern "system" fn is_vibrance_slider(child: HWND, found: LPARAM) -> BOOL {
        unsafe {
            let slider = GetDlgCtrlID(child) == 561 && IsWindowVisible(child) != 0;
            *(found as *mut bool) = slider;
            !slider as BOOL
        }
    }
    let mut found = false;
    unsafe { EnumChildWindows(panel, Some(is_vibrance_slider), &raw mut found as LPARAM) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_curve_changes_nothing() {
        for i in 0..RAMP_SIZE {
            assert!((curve(i, 100, 100, 100) - i as f32 / 1023.0).abs() < 1e-6);
        }
    }

    /// Prova sul driver vero, lo schermo cambia per un attimo: cargo test -- --ignored
    #[test]
    #[ignore]
    fn driver_keeps_every_channel() {
        let display = monitor(0).unwrap().id;
        let before = read(display).unwrap();
        // Valori tutti diversi: un canale o un cursore scambiato si vede.
        let custom = [101, 102, 103, 104, 105, 106, 110, 120, 130, 65];
        write(display, &custom).unwrap();
        let after = read(display);
        write(display, &before).unwrap();
        assert_eq!(after.unwrap(), custom);
        assert_eq!(read(display).unwrap(), before);
    }
}
