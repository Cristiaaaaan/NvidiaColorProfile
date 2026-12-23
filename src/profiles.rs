//! I profili, il file che li conserva e quale è attivo in questo momento.

use std::path::PathBuf;
use std::{env, fs};

use crate::language::tr;
use crate::nvidia::{self, Colors};

/// Minimo e massimo di luminosità, contrasto, gamma e vividezza: gli stessi dei cursori del pannello NVIDIA.
pub const RANGES: [(i32, i32); 4] = [(80, 120), (80, 120), (30, 280), (0, 100)];

#[derive(Clone, PartialEq, Debug)]
pub struct Profile {
    pub name: String,
    pub values: [i32; 4],
    /// Codice del tasto, con i modificatori di RegisterHotKey nei 16 bit alti. 0 = nessuno.
    pub key: u32,
}

impl Profile {
    fn colors(&self) -> Colors {
        let [b, c, g, v] = self.values;
        [b, b, b, c, c, c, g, g, g, v]
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub cycle_key: u32,
    /// Id del monitor da colorare, 0 = quello principale.
    pub monitor: u32,
    pub profiles: Vec<Profile>,
}

/// Il valore come lo scrive il pannello NVIDIA.
pub fn display_value(slider: usize, value: i32) -> String {
    match slider {
        0 | 1 => format!("{}%", (value - 80) * 5 / 2),
        2 => format!("{}.{:02}", value / 100, value % 100),
        _ => format!("{value}%"),
    }
}

pub fn file(name: &str) -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("NvidiaColorProfile").join(name)
}

/// Scrive accanto e poi rinomina: un'interruzione non lascia mai un file a metà.
pub fn save(name: &str, text: &str) -> Result<(), String> {
    let (path, temporary) = (file(name), file("salvataggio.tmp"));
    fs::create_dir_all(file(""))
        .and_then(|_| fs::write(&temporary, text))
        .and_then(|_| fs::rename(&temporary, &path))
        .map_err(|e| tr!("Non riesco a salvare {}: {e}", "Cannot save {}: {e}", "No se puede guardar {}: {e}", path.display()))
}

impl Config {
    pub fn load() -> Result<Config, String> {
        let path = file("profili.txt");
        if !path.exists() {
            let profile = Profile { name: "Tarkov".into(), values: [104, 104, 130, 100], key: 0 };
            return Ok(Config { cycle_key: 0, monitor: 0, profiles: vec![profile] });
        }
        fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| Config::parse(&text))
            .map_err(|e| tr!("Non riesco a leggere {}\n\n{e}", "Cannot read {}\n\n{e}", "No se puede leer {}\n\n{e}", path.display()))
    }

    pub fn save(&self) -> Result<(), String> {
        save("profili.txt", &self.to_text())
    }

    /// Prima riga: tasto del ciclo e monitor. Poi un profilo per riga: nome, 4 valori, tasto. Separati da tab.
    fn to_text(&self) -> String {
        let mut text = format!("{}\t{}\n", self.cycle_key, self.monitor);
        for Profile { name, values: [b, c, g, v], key } in &self.profiles {
            text += &format!("{name}\t{b}\t{c}\t{g}\t{v}\t{key}\n");
        }
        text
    }

    fn parse(text: &str) -> Result<Config, String> {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let (cycle_key, monitor) = first.split_once('\t').unwrap_or((first, "0")); // la 1.0 non salvava il monitor
        let (Ok(cycle_key), Ok(monitor)) = (cycle_key.parse(), monitor.parse()) else {
            return Err(tr!("La prima riga non è valida.", "The first line is not valid.", "La primera línea no es válida."));
        };
        let profiles = lines
            .enumerate()
            .map(|(i, line)| parse_profile(line).ok_or_else(|| tr!("La riga {} non è valida.", "Line {} is not valid.", "La línea {} no es válida.", i + 2)))
            .collect::<Result<Vec<_>, _>>()?;
        if profiles.is_empty() {
            return Err(tr!("Non contiene nessun profilo.", "It contains no profiles.", "No contiene ningún perfil."));
        }
        Ok(Config { cycle_key, monitor, profiles })
    }

    /// Dopo l'ultimo ricomincia dal primo; senza profilo attivo parte dal primo.
    pub fn next(&self, active: Option<&str>) -> usize {
        let current = self.profiles.iter().position(|p| Some(p.name.as_str()) == active);
        current.map_or(0, |i| (i + 1) % self.profiles.len())
    }
}

fn parse_profile(line: &str) -> Option<Profile> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [name, b, c, g, v, key] = fields[..] else { return None };
    let values = [b.parse().ok()?, c.parse().ok()?, g.parse().ok()?, v.parse().ok()?];
    let valid = values.iter().zip(RANGES).all(|(value, (min, max))| (min..=max).contains(value));
    valid.then_some(Profile { name: name.into(), values, key: key.parse().ok()? })
}

/// Esiste solo mentre un profilo è attivo. Riga 1: monitor e colori di prima. Riga 2: nome del profilo.
const ACTIVE: &str = "attivo.txt";

fn active() -> Option<(String, String)> {
    let text = fs::read_to_string(file(ACTIVE)).ok()?;
    let (before, name) = text.split_once('\n')?;
    Some((before.into(), name.into()))
}

pub fn active_name() -> Option<String> {
    active().map(|(_, name)| name)
}

/// Se un profilo è già attivo resta sul suo monitor; `monitor` conta solo quando si parte da zero.
pub fn apply(profile: &Profile, monitor: u32) -> Result<(), String> {
    let before = match active() {
        Some((before, _)) => before, // cambio profilo: i colori originali restano quelli
        None => {
            let display = nvidia::monitor(monitor)?.id;
            let colors = nvidia::read(display)?.map(|c| c.to_string());
            format!("{display} {}", colors.join(" "))
        }
    };
    let (display, _) = parse_before(&before)?;
    // Salva prima di applicare: se qualcosa fallisce a metà, "Rimuovi" può ripristinare.
    save(ACTIVE, &format!("{before}\n{}", profile.name))?;
    nvidia::write(display, &profile.colors())
}

// shortcut: se il monitor cambia porta video mentre un profilo è attivo, dà errore finché non torna
// sulla porta di prima; se capita davvero, cercarlo per EDID.
pub fn remove() -> Result<(), String> {
    let Some((before, _)) = active() else { return Ok(()) };
    let (display, colors) = parse_before(&before)?;
    nvidia::write(display, &colors)?;
    fs::remove_file(file(ACTIVE)).map_err(|e| tr!("Non riesco a eliminare {ACTIVE}: {e}", "Cannot delete {ACTIVE}: {e}", "No se puede eliminar {ACTIVE}: {e}"))
}

fn parse_before(text: &str) -> Result<(u32, Colors), String> {
    let (display, colors) = text.split_once(' ').unwrap_or_default();
    let colors: Vec<i32> = colors.split(' ').filter_map(|c| c.parse().ok()).collect();
    match (display.parse(), colors.try_into()) {
        (Ok(display), Ok(colors)) => Ok((display, colors)),
        _ => Err(tr!("{} non è valido.", "{} is not valid.", "{} no es válido.", file(ACTIVE).display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        let profile = |name: &str, key| Profile { name: name.into(), values: [110, 96, 185, 70], key };
        Config { cycle_key: 117, monitor: 0x80061083, profiles: vec![profile("Giorno", 0), profile("Notte è \"buia\" & <blu>", 2 << 16 | 120), profile("Interni", 0)] }
    }

    #[test]
    fn saved_text_reads_back_identical() {
        assert_eq!(Config::parse(&config().to_text()), Ok(config()));
    }

    #[test]
    fn files_from_1_0_still_load() {
        let config = Config::parse("120\nDefault\t100\t100\t100\t100\t0\nTarkov\t100\t100\t130\t100\t0\n").unwrap();
        assert_eq!((config.cycle_key, config.monitor, config.profiles.len()), (120, 0, 2));
    }

    #[test]
    fn broken_files_are_refused() {
        for text in ["", "abc\nA\t100\t100\t100\t50\t0", "0\tx\nA\t100\t100\t100\t50\t0", "0\n", "0\nA\t100\t100\t100\t50", "0\nA\t100\t100\t0\t50\t0", "0\nA\t100\t100\t100\t101\t0"] {
            assert!(Config::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn next_goes_around() {
        let next = |active| config().next(active);
        assert_eq!([next(None), next(Some("Giorno")), next(Some("Interni")), next(Some("eliminato"))], [0, 1, 0, 0]);
    }

    #[test]
    fn values_read_like_the_panel() {
        // Verificato sul pannello: 101 → 52%, 103 → 57%, 137 → 1.37, 53 → 53%.
        let shown: Vec<_> = [101, 103, 137, 53].into_iter().enumerate().map(|(i, v)| display_value(i, v)).collect();
        assert_eq!(shown, ["52%", "57%", "1.37", "53%"]);
    }
}
