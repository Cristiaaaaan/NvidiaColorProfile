//! La lingua dell'interfaccia. Ogni testo sta dove serve, scritto nelle tre lingue: `tr!("Salva", "Save", "Guardar")`.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

use crate::profiles::{file, save};

/// Codice e nome, nell'ordine dei testi di `tr!`.
pub const LANGUAGES: [(&str, &str); 3] = [("it", "Italiano"), ("en", "English"), ("es", "Español")];

/// Fuori da profili.txt, così i profili si possono dare a chi usa un'altra lingua.
const FILE: &str = "lingua.txt";

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Posizione in LANGUAGES.
pub fn current() -> usize {
    CURRENT.load(Relaxed)
}

/// La lingua scelta l'ultima volta, altrimenti quella di Windows.
pub fn load() {
    let saved = fs::read_to_string(file(FILE)).unwrap_or_default();
    CURRENT.store(pick(&saved, unsafe { GetUserDefaultUILanguage() }), Relaxed);
}

pub fn choose(index: usize) -> Result<(), String> {
    save(FILE, LANGUAGES[index].0)?;
    CURRENT.store(index, Relaxed);
    Ok(())
}

fn pick(saved: &str, windows: u16) -> usize {
    LANGUAGES.iter().position(|(code, _)| *code == saved).unwrap_or(match windows & 0x3FF {
        0x10 => 0,
        0x0A => 2,
        _ => 1,
    })
}

/// Come `format!`, con il testo in italiano, inglese e spagnolo.
macro_rules! tr {
    ($it:literal, $en:literal, $es:literal $(, $value:expr)*) => {
        match crate::language::current() {
            0 => format!($it $(, $value)*),
            1 => format!($en $(, $value)*),
            _ => format!($es $(, $value)*),
        }
    };
}
pub(crate) use tr;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choice_wins_over_windows() {
        assert_eq!(["it", "en", "es"].map(|saved| pick(saved, 0x0407)), [0, 1, 2]);
    }

    #[test]
    fn first_start_follows_windows() {
        // Italiano (Svizzera), spagnolo (Messico), tedesco: chi non è tra le tre lingue parte in inglese.
        assert_eq!([0x0810, 0x080A, 0x0407].map(|windows| pick("", windows)), [0, 2, 1]);
    }
}
