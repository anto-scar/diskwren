//! Riordino di Desktop, Download, Documenti, Immagini e Video: propone dove mettere ogni cosa e dice perché.
//! Qui non si sposta nulla: le proposte passano a `cestino::riordina`, dopo la conferma.
//!
//! Regole: `criteri-riordino-ed-eliminazione.md`, sezioni 2, 4 e 5. Le proposte partono
//! dal criterio scelto; per ogni elemento c'è una lista di mete in ordine di preferenza e
//! si scende alla successiva quando una non rispetta i limiti (cartella nuova per meno di
//! 3 file, zona protetta). Finite le mete, l'elemento resta dov'è, in "Da decidere".
use crate::gruppi::{Gruppo, Luoghi, e_progetto, per_tipo};
use crate::indice::*;
use crate::libera::{Categoria, GIORNO, Livello, EST_INTERROTTI, SALVATAGGI, contenuto, sotto_o_uguale, vietato};
use crate::ricerca::{adesso, estensione};
use crate::sistema;
use std::collections::HashMap;

/// Resta dov'è ciò che è arrivato o è stato modificato da meno di questi giorni.
pub const GIORNI_RECENTI: u64 = 14;
/// Fermo da tanto così = archivio.
pub const GIORNI_ARCHIVIO: u64 = 365;
/// Una cartella nuova si crea solo per almeno tanti elementi.
pub const MINIMO_CARTELLA: usize = 3;
/// Livelli di sottocartelle nuove al massimo.
pub const LIVELLI_NUOVI: usize = 3;
/// Quante icone dovrebbero restare sul Desktop.
pub const ICONE: usize = 20;
const MB: u64 = 1 << 20;

/// La cartella da riordinare: una alla volta, ognuna con il suo criterio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Luogo {
    Desktop,
    Download,
    Documenti,
    Immagini,
    Video,
}
impl Luogo {
    pub const TUTTI: [Luogo; 5] = [Luogo::Desktop, Luogo::Download, Luogo::Documenti, Luogo::Immagini, Luogo::Video];
    pub fn titolo(self) -> &'static str {
        match self {
            Luogo::Desktop => "Desktop",
            Luogo::Download => "Downloads",
            Luogo::Documenti => "Documents",
            Luogo::Immagini => "Pictures",
            Luogo::Video => "Videos",
        }
    }
    /// "on the Desktop", "in Download"...
    pub fn dove(self) -> String {
        if self == Luogo::Desktop { "on the Desktop".into() } else { format!("in {}", self.titolo()) }
    }
    /// Qui si sistemano solo i file sciolti: le cartelle le ha già ordinate l'utente.
    pub fn solo_file(self) -> bool {
        matches!(self, Luogo::Documenti | Luogo::Immagini | Luogo::Video)
    }
    /// Nome vero sul disco: Esplora file ne mostra uno tradotto.
    fn cartella(self) -> &'static str {
        match self {
            Luogo::Desktop => "Desktop",
            Luogo::Download => "Downloads",
            Luogo::Documenti => "Documents",
            Luogo::Immagini => "Pictures",
            Luogo::Video => "Videos",
        }
    }
    /// Il luogo a cui appartiene un percorso, per lo storico.
    pub fn di(percorso: &str) -> Option<Luogo> {
        let c = percorso.split('\\').nth(3)?;
        Luogo::TUTTI.into_iter().find(|l| l.cartella().eq_ignore_ascii_case(c))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Criterio {
    Consigliato,
    Argomento,
    Tipo,
    Data,
    Dimensione,
    Uso,
}
impl Criterio {
    pub const TUTTI: [Criterio; 6] = [Criterio::Consigliato, Criterio::Argomento, Criterio::Tipo, Criterio::Data, Criterio::Dimensione, Criterio::Uso];
    /// Quelli che si possono combinare fra loro.
    pub const SEMPLICI: [Criterio; 5] = [Criterio::Argomento, Criterio::Tipo, Criterio::Data, Criterio::Dimensione, Criterio::Uso];
    pub fn titolo(self) -> &'static str {
        match self {
            Criterio::Consigliato => "Recommended",
            Criterio::Argomento => "By topic",
            Criterio::Tipo => "By type",
            Criterio::Data => "By date",
            Criterio::Dimensione => "By size",
            Criterio::Uso => "By use",
        }
    }
    pub fn spiega(self) -> &'static str {
        match self {
            Criterio::Consigliato => "Topic first, then type. Photos and screenshots by month, documents unused for a year in the archive",
            Criterio::Argomento => "School, invoices, games... taken from the words in the name",
            Criterio::Tipo => "Images, videos, music, documents, compressed files",
            Criterio::Data => "One folder per year, or per month",
            Criterio::Dimensione => "Large (from 100 MB), medium (from 10 MB), small",
            Criterio::Uso => "Recent files, with anything unused for a year in the archive",
        }
    }
}

/// Risposta alla domanda iniziale. `poi` = criterio combinato.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Scelta {
    pub per: Criterio,
    pub poi: Option<Criterio>,
    /// Nel criterio per data: una cartella per mese invece che per anno.
    pub mesi: bool,
}

#[derive(Clone, Debug)]
pub struct Spostamento {
    pub percorso: String,
    /// Percorso completo dopo lo spostamento; il nome non cambia mai.
    pub destinazione: String,
    pub dir: bool,
    pub size: u64,
    /// Per ricontrollare prima di agire. Cartelle: numero di file e data più recente.
    pub file: u64,
    pub mtime: u64,
    pub motivo: String,
    /// Verde = già selezionato, giallo = decide l'utente.
    pub livello: Livello,
}
impl Spostamento {
    pub fn cartella(&self) -> &str {
        self.destinazione.rsplit_once('\\').map_or("", |x| x.0)
    }
    pub fn nome(&self) -> &str {
        self.percorso.rsplit('\\').next().unwrap_or("")
    }
}

/// Un elemento che non si muove, e perché.
#[derive(Clone, Debug)]
pub struct Fermo {
    pub percorso: String,
    pub dir: bool,
    pub motivo: String,
}

#[derive(Clone, Default, Debug)]
pub struct Piano {
    pub sposta: Vec<Spostamento>,
    pub decidi: Vec<Fermo>,
    pub restano: Vec<Fermo>,
}
impl Piano {
    /// Elementi nella cartella prima del riordino.
    pub fn icone(&self) -> usize {
        self.sposta.len() + self.decidi.len() + self.restano.len()
    }
}

/// (nome della cartella, parole, altri nomi con cui potrebbe già esistere). `*` = inizio di parola.
/// Solo parole chiare: quelle con più significati ("storia", "nota") restano fuori.
const ARGOMENTI: &[(&str, &[&str], &[&str])] = &[
    (
        "School",
        &["scuola", "scolastic*", "compito", "compiti", "verifica", "verifiche", "appunti", "tesina", "tesi", "lezione", "lezioni", "esame", "esami", "universit*", "liceo", "maturità", "matematica", "chimica", "biologia", "filosofia", "geografia", "latino"],
        &["scuola", "università", "studio"],
    ),
    ("Invoices", &["fattura", "fatture", "bolletta", "bollette", "ricevuta", "ricevute", "scontrin*", "invoice*", "receipt*", "bonifico", "bonifici", "f24"], &["fatture", "bollette", "fatture e bollette", "ricevute", "bills"]),
    ("Work", &["curriculum", "cv", "stipendio", "stipendi", "lavoro", "colloquio", "contratto", "contratti"], &["lavoro"]),
    ("Health", &["referto", "referti", "vaccin*", "medico", "medica", "medici", "sanitari*"], &["salute", "medico", "sanità"]),
    ("Travel", &["volo", "voli", "hotel", "viaggio", "viaggi", "itinerario", "prenotazione", "prenotazioni"], &["viaggi", "vacanze"]),
    ("Recipes", &["ricetta", "ricette"], &["ricette", "cucina"]),
    ("Home", &["affitto", "condominio", "condominial*", "mutuo", "catastal*"], &["casa"]),
    ("Games", &["gioco", "giochi", "minecraft", "modpack*", "nintendo", "pokemon", "pokémon", "zelda", "roblox", "fortnite"], &["giochi"]),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tipo {
    Immagini,
    Video,
    Musica,
    Documenti,
    Archivi,
}
impl Tipo {
    fn titolo(self) -> &'static str {
        match self {
            Tipo::Immagini => "Images",
            Tipo::Video => "Videos",
            Tipo::Musica => "Music",
            Tipo::Documenti => "Documents",
            Tipo::Archivi => "Compressed files",
        }
    }
}
fn tipo(est: &str) -> Option<Tipo> {
    match per_tipo(est.as_bytes()) {
        (Gruppo::Media, "Images") => Some(Tipo::Immagini),
        (Gruppo::Media, "Videos") => Some(Tipo::Video),
        (Gruppo::Media, _) => Some(Tipo::Musica),
        (Gruppo::Documenti, _) => Some(Tipo::Documenti),
        _ if ["zip", "rar", "7z", "tar", "gz", "xz", "bz2", "iso"].contains(&est) => Some(Tipo::Archivi),
        _ => None,
    }
}
fn di_console(est: &str) -> bool {
    est == "nro" || per_tipo(est.as_bytes()).0 == Gruppo::Giochi
}
/// Spostarli potrebbe rompere un programma che si usa da lì.
const EST_PROGRAMMI: &[&str] = &["exe", "msi", "dll", "bat", "cmd", "ps1", "vbs", "jar", "com", "scr", "sys", "appx", "msix", "appxbundle", "msixbundle", "ahk"];
const EST_INSTALLER: &[&str] = &["exe", "msi", "appx", "msix", "appxbundle", "msixbundle"];
const EST_COLLEGAMENTI: &[&str] = &["lnk", "url", "appref-ms", "website"];

/// "AppuntiChimica_v2.pdf" -> appunti, chimica, v, 2, pdf
fn parole(nome: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut prima = ' ';
    for c in nome.chars() {
        let stacca = !c.is_alphanumeric() || prima.is_lowercase() && c.is_uppercase() || prima.is_alphabetic() && c.is_ascii_digit() && !"fF".contains(prima) || prima.is_ascii_digit() && c.is_alphabetic();
        if stacca {
            out.push(String::new());
        }
        if c.is_alphanumeric() {
            out.last_mut().unwrap().extend(c.to_lowercase());
        }
        prima = c;
    }
    out.retain(|s| !s.is_empty());
    out
}
/// Argomento più citato nel nome; a pari merito non è chiaro e non si sceglie.
fn argomento(nome: &str) -> Option<usize> {
    let p = parole(nome);
    let mut voti: Vec<(usize, usize)> = ARGOMENTI
        .iter()
        .enumerate()
        .map(|(k, a)| (p.iter().filter(|w| a.1.iter().any(|c| c.strip_suffix('*').map_or(*w == c, |i| w.starts_with(i)))).count(), k))
        .filter(|v| v.0 > 0)
        .collect();
    voti.sort_by(|a, b| b.cmp(a));
    match voti[..] {
        [] => None,
        [a, b, ..] if a.0 == b.0 => None,
        [a, ..] => Some(a.1),
    }
}

/// (anno, mese) nell'ora locale.
fn anno_mese(ft: u64) -> (u64, u64) {
    let s = sistema::data_locale(ft);
    let v: Vec<u64> = s.split([' ', '/']).take(3).filter_map(|x| x.parse().ok()).collect();
    if let [_, m @ 1..=12, a] = v[..] {
        return (a, m);
    }
    // senza Windows: calendario calcolato dai giorni, ora universale
    let z = ft / GIORNO + 584_694; // giorni dal 1° marzo dell'anno 0
    let era = z / 146_097;
    let g = z % 146_097;
    let a = (g - g / 1460 + g / 36_524 - g / 146_096) / 365;
    let mp = (5 * (g - (365 * a + a / 4 - a / 100)) + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (a + era * 400 + (m <= 2) as u64, m)
}

/// "foto (2)" -> "foto"
pub(crate) fn senza_numero(n: &str) -> &str {
    match n.strip_suffix(')').and_then(|x| x.rsplit_once(" (")) {
        Some((a, k)) if !a.is_empty() && !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) => a,
        _ => n,
    }
}
/// (anno, mese) scritti nel nome: "IMG_20260512", "WhatsApp Image 2026-12-08".
/// Più affidabile della data del file, che per uno scaricato è quella di arrivo.
fn data_nel_nome(nome: &str) -> Option<(u64, u64)> {
    let gruppi: Vec<&str> = nome.split(|c: char| !c.is_ascii_digit()).collect();
    let valida = |a: &str, m: &str, g: &str| -> Option<(u64, u64)> {
        let (a, m, g): (u64, u64, u64) = (a.parse().ok()?, m.parse().ok()?, g.parse().ok()?);
        ((2000..2100).contains(&a) && (1..=12).contains(&m) && (1..=31).contains(&g)).then_some((a, m))
    };
    gruppi.iter().filter(|g| g.len() == 8).find_map(|g| valida(&g[..4], &g[4..6], &g[6..])).or_else(|| {
        gruppi.windows(3).filter(|w| w[0].len() == 4 && w[1].len() == 2 && w[2].len() == 2).find_map(|w| valida(w[0], w[1], w[2]))
    })
}

struct Elemento {
    i: u32,
    dir: bool,
    nome: String,
    tipo: Option<Tipo>,
    console: bool,
    size: u64,
    file: u64,
    /// File: modifica. Cartelle: la data più recente di tutto il contenuto.
    mtime: u64,
}

/// Una destinazione possibile: `base` esiste già, `sotto` può essere da creare.
#[derive(Clone, Debug)]
struct Meta {
    base: String,
    sotto: Vec<String>,
    /// Con meno sottocartelle di così la meta non avrebbe più senso.
    minimo: usize,
    motivo: String,
}
impl Meta {
    fn cartella(&self) -> String {
        std::iter::once(self.base.as_str()).chain(self.sotto.iter().map(String::as_str)).collect::<Vec<_>>().join("\\")
    }
}

struct Zone<'a> {
    ix: &'a Indice,
    casa: &'a str,
    l: &'a Luoghi,
    protette: &'a [String],
    ora: u64,
    mesi: bool,
    luogo: Luogo,
}
impl Zone<'_> {
    fn cart(&self, n: &str) -> String {
        format!("{}\\{n}", self.casa)
    }
    fn esiste(&self, p: &str) -> bool {
        self.ix.trova(p).is_some_and(|i| self.ix.voci[i as usize].dir() && self.ix.voci[i as usize].flag & F_RIMANDO == 0)
    }
    /// R2: una cartella dell'utente che ha già uno di questi nomi, la meno profonda.
    /// Con `solo_qui` si cerca solo dentro la cartella che si sta riordinando.
    fn adatta(&self, nomi: &[&str], solo_qui: bool) -> Option<String> {
        let ix = self.ix;
        let mut radici = vec![("Documents", 2), ("Pictures", 2), ("Videos", 2), ("Music", 2)];
        if self.luogo.solo_file() {
            // prima la cartella che si sta riordinando; e da qui non si torna sul Desktop
            radici.sort_by_key(|r| r.0 != self.luogo.cartella());
        } else {
            radici.push(("Desktop", 1));
        }
        // Download è un posto di passaggio: vale solo per ciò che è già lì
        if self.luogo == Luogo::Download {
            radici.push(("Downloads", 1));
        }
        if solo_qui {
            radici.retain(|r| r.0 == self.luogo.cartella());
        }
        for (radice, livelli) in radici {

            let mut livello: Vec<u32> = ix.trova(&self.cart(radice)).into_iter().collect();
            for _ in 0..livelli {
                let mut sotto = vec![];
                for &d in &livello {
                    for &c in ix.figli(d) {
                        let v = &ix.voci[c as usize];
                        if !v.dir() || v.flag & F_RIMANDO != 0 || e_progetto(ix, c) {
                            continue;
                        }
                        let n = ix.nome(c).to_lowercase();
                        if nomi.iter().any(|x| x.to_lowercase() == n) && vietato(&ix.percorso(c), Categoria::Scelti, self.l, self.protette).is_none() {
                            return Some(ix.percorso(c));
                        }
                        sotto.push(c);
                    }
                }
                livello = sotto;
            }
        }
        None
    }
    fn data(&self, ft: u64) -> String {
        let (a, m) = anno_mese(ft);
        if self.mesi { format!("{a}-{m:02}") } else { a.to_string() }
    }
    /// Una foto in Immagini o un video in Video: si ordina lì dentro, senza uscirne.
    fn a_casa(&self, e: &Elemento) -> bool {
        matches!((self.luogo, e.tipo), (Luogo::Immagini, Some(Tipo::Immagini)) | (Luogo::Video, Some(Tipo::Video)))
    }
    /// Per foto e video la data scritta nel nome vale più di quella del file.
    fn data_di(&self, e: &Elemento) -> (String, &'static str) {
        let nel_nome = matches!(e.tipo, Some(Tipo::Immagini | Tipo::Video)).then(|| data_nel_nome(&e.nome)).flatten();
        match nel_nome {
            Some((a, m)) => (if self.mesi { format!("{a}-{m:02}") } else { a.to_string() }, "Date in the name:"),
            None => (self.data(e.mtime), "Modified in"),
        }
    }
    fn fermo(&self, e: &Elemento) -> bool {
        e.mtime + GIORNI_ARCHIVIO * GIORNO < self.ora
    }

    fn per_argomento(&self, e: &Elemento) -> Option<Meta> {
        let k = argomento(&e.nome).or_else(|| e.console.then(|| ARGOMENTI.iter().position(|a| a.0 == "Games")).flatten())?;
        let (nome, _, altri) = ARGOMENTI[k];
        let nomi: Vec<&str> = std::iter::once(nome).chain(altri.iter().copied()).collect();
        Some(match self.adatta(&nomi, self.a_casa(e)) {
            Some(base) => Meta { base, sotto: vec![], minimo: 0, motivo: format!("Topic {nome}: you already have this folder") },
            None => {
                let base = self.cart(if self.a_casa(e) { self.luogo.cartella() } else { "Documents" });
                Meta { base, sotto: vec![nome.into()], minimo: 1, motivo: format!("Topic {nome}, from the name") }
            }
        })
    }
    fn per_tipo(&self, e: &Elemento) -> Option<Meta> {
        let t = e.tipo?;
        let motivo = if e.dir { format!("Contains almost only: {}", t.titolo().to_lowercase()) } else { format!("Type: {}", t.titolo().to_lowercase()) };
        let base = match t {
            Tipo::Immagini => "Pictures",
            Tipo::Video => "Videos",
            Tipo::Musica => "Music",
            Tipo::Documenti => "Documents",
            Tipo::Archivi => {
                return Some(match self.adatta(&["Compressed files", "Compressed", "Archivi", "Archivi compressi", "Zip"], false) {
                    Some(base) => Meta { base, sotto: vec![], minimo: 0, motivo },
                    None => Meta { base: self.cart("Documents"), sotto: vec!["Compressed files".into()], minimo: 1, motivo },
                });
            }
        };
        Some(Meta { base: self.cart(base), sotto: vec![], minimo: 0, motivo })
    }
    /// R5: foto, schermate e registrazioni, divise per mese.
    fn scatti(&self, e: &Elemento) -> Option<Meta> {
        if e.dir {
            return None;
        }
        let n = e.nome.to_lowercase();
        let inizia = |v: &[&str]| v.iter().any(|x| n.starts_with(x));
        let est = n.rsplit('.').next().unwrap_or("");
        let schermata = ["screenshot", "schermata", "cattura", "istantanea"].iter().any(|x| n.contains(x));
        let (radice, nome, altri, cosa): (_, _, &[&str], _) = match e.tipo? {
            Tipo::Immagini if schermata => ("Pictures", "Screenshots", &["Screenshots", "Screenshot", "Schermate"], "Screenshot"),
            Tipo::Immagini if inizia(&["img_", "img-", "dsc", "pxl_", "whatsapp image", "photo_", "foto"]) || ["heic", "raw", "cr2", "cr3", "nef", "arw", "dng"].contains(&est) => ("Pictures", "Photos", &["Photos", "Foto", "Fotografie"], "Photo"),
            Tipo::Video if schermata || ["registrazione", "recording"].iter().any(|x| n.contains(x)) => ("Videos", "Recordings", &["Recordings", "Registrazioni", "Captures", "Screen Recordings"], "Recording"),
            _ => return None,
        };
        let (a, m) = data_nel_nome(&e.nome).unwrap_or_else(|| anno_mese(e.mtime));
        let mese = format!("{a}-{m:02}");
        let motivo = format!("{cosa} from {m:02}/{a}");
        // qui conta solo una cartella dentro Immagini o Video, non altrove
        let gia = altri.iter().map(|x| format!("{}\\{x}", self.cart(radice))).find(|p| self.esiste(p));
        Some(match gia {
            Some(p) => Meta { base: self.ix.trova(&p).map_or(p, |i| self.ix.percorso(i)), sotto: vec![mese], minimo: 0, motivo },
            None => Meta { base: self.cart(radice), sotto: vec![nome.into(), mese], minimo: 0, motivo },
        })
    }
    /// R6: ciò che è fermo da un anno.
    fn archivio(&self, e: &Elemento) -> Option<Meta> {
        self.fermo(e).then(|| Meta { base: self.cart("Documents"), sotto: vec!["Archive".into(), anno_mese(e.mtime).0.to_string()], minimo: 1, motivo: "Unused for more than a year".into() })
    }

    fn semplice(&self, c: Criterio, e: &Elemento) -> Option<Meta> {
        let m = |sotto: Vec<String>, motivo: String| {
            if self.a_casa(e) {
                // Immagini\2026, come con "prima Tipo e poi Data" dalle altre cartelle
                return Some(Meta { base: self.cart(self.luogo.cartella()), sotto: vec![self.sotto(c, e)?], minimo: 1, motivo });
            }
            Some(Meta { base: self.cart("Documents"), minimo: sotto.len(), sotto, motivo })
        };
        match c {
            Criterio::Consigliato => None,
            Criterio::Argomento => self.per_argomento(e),
            Criterio::Tipo => self.per_tipo(e),
            Criterio::Data => {
                let (d, da) = self.data_di(e);
                m(vec!["By date".into(), d.clone()], format!("{da} {d}"))
            }
            Criterio::Dimensione => {
                let g = grandezza(e.size);
                m(vec!["By size".into(), g.into()], format!("Size: {}", g.to_lowercase()))
            }
            Criterio::Uso if self.fermo(e) && self.a_casa(e) => m(vec![], "Unused for more than a year".into()),
            Criterio::Uso => self.archivio(e).or_else(|| m(vec!["Recent".into()], "Used in the last year".into())),
        }
    }
    /// Nome della sottocartella quando il criterio è il secondo di una combinazione.
    fn sotto(&self, c: Criterio, e: &Elemento) -> Option<String> {
        Some(match c {
            Criterio::Consigliato => return None,
            Criterio::Argomento => ARGOMENTI[argomento(&e.nome)?].0.into(),
            Criterio::Tipo => e.tipo?.titolo().into(),
            Criterio::Data => self.data_di(e).0,
            Criterio::Dimensione => grandezza(e.size).into(),
            Criterio::Uso => if self.fermo(e) { format!("Archive {}", anno_mese(e.mtime).0) } else { "Recent".into() },
        })
    }
    /// Mete possibili, dalla preferita.
    fn mete(&self, s: &Scelta, e: &Elemento) -> Vec<Meta> {
        if s.per == Criterio::Consigliato {
            let archivio = matches!(e.tipo, Some(Tipo::Documenti | Tipo::Archivi)).then(|| self.archivio(e)).flatten();
            return [self.per_argomento(e), self.scatti(e), archivio, self.per_tipo(e)].into_iter().flatten().collect();
        }
        let Some(p) = s.poi.filter(|p| *p != s.per) else { return self.semplice(s.per, e).into_iter().collect() };
        match self.semplice(s.per, e) {
            Some(mut m) => {
                if let Some(x) = self.sotto(p, e) {
                    m.motivo = format!("{}; {x}", m.motivo);
                    m.sotto.push(x);
                }
                vec![m]
            }
            // il primo criterio non dice nulla: vale il secondo da solo
            None => self.semplice(p, e).into_iter().collect(),
        }
    }
}
fn grandezza(b: u64) -> &'static str {
    if b >= 100 * MB { "Large" } else if b >= 10 * MB { "Medium" } else { "Small" }
}

enum Esame {
    Muovi(Elemento),
    Resta(String),
    Decidi(String),
    Ignora,
}

fn esamina(z: &Zone, i: u32) -> Esame {
    let ix = z.ix;
    let v = &ix.voci[i as usize];
    let min = ix.nome(i).to_lowercase();
    let est = std::str::from_utf8(estensione(ix.minuscolo(i))).unwrap_or("");
    if ["desktop.ini", "thumbs.db", ".ds_store"].contains(&min.as_str()) {
        return Esame::Ignora;
    }
    if !v.dir() && EST_COLLEGAMENTI.contains(&est) {
        return Esame::Resta("Shortcut".into());
    }
    if v.flag & F_RIMANDO != 0 {
        return Esame::Resta("Is a link to another folder".into());
    }
    if v.dir() && z.luogo.solo_file() {
        return Esame::Resta("Your folder: only loose files are tidied here".into());
    }
    if let Some(m) = vietato(&ix.percorso(i), Categoria::Scelti, z.l, z.protette) {
        return Esame::Resta(format!("Protected: {m}"));
    }
    if min.starts_with("~$") {
        return Esame::Resta("Document open right now".into());
    }
    let c = contenuto(ix, i);
    if c.recente + GIORNI_RECENTI * GIORNO > z.ora {
        return Esame::Resta(format!("Used in the last {GIORNI_RECENTI} days"));
    }
    let nome = ix.nome(i).to_string();
    if !v.dir() {
        if z.luogo == Luogo::Download {
            // qui installer e archivi seguono i criteri E5 ed E6: forse vanno eliminati, non spostati
            if EST_INTERROTTI.contains(&est) {
                return Esame::Resta("Incomplete download: Free up space takes care of it".into());
            }
            if EST_INSTALLER.contains(&est) {
                return Esame::Decidi("Installer: if you already used it, you may not need it any more".into());
            }
            if tipo(est) == Some(Tipo::Archivi) {
                let base = min.strip_suffix(&format!(".{est}")).unwrap_or(&min);
                let base = base.strip_suffix(".tar").unwrap_or(base).trim_end();
                // "x (1).zip" scaricato due volte si estrae anche in "x"
                if [base, senza_numero(base)].iter().any(|b| ix.figlio(v.padre, b).is_some_and(|c| ix.voci[c as usize].dir())) {
                    return Esame::Decidi("There is a folder with the same name: it may already be extracted".into());
                }
            }
        }
        if EST_PROGRAMMI.contains(&est) {
            return Esame::Decidi("Program or installer: it might stop opening".into());
        }
        let e = Elemento { i, dir: false, nome, tipo: tipo(est), console: di_console(est), size: v.size, file: 1, mtime: v.mtime };
        return if e.tipo.is_none() && !e.console { Esame::Decidi("Unknown file type".into()) } else { Esame::Muovi(e) };
    }
    // una cartella si sposta intera oppure no: basta una cosa delicata al suo interno
    if c.file == 0 {
        return Esame::Decidi("Empty folder".into());
    }
    let mut tipi: HashMap<Option<Tipo>, u64> = HashMap::new();
    let mut console = 0;
    let mut pila = vec![i];
    while let Some(x) = pila.pop() {
        if ix.voci[x as usize].dir() {
            if e_progetto(ix, x) {
                return Esame::Resta("Is a project, or contains one: it stays whole where it is".into());
            }
            if SALVATAGGI.contains(&ix.nome(x).to_lowercase().as_str()) {
                return Esame::Resta("Protected: may contain game saves".into());
            }
            pila.extend(ix.figli(x));
            continue;
        }
        let e = std::str::from_utf8(estensione(ix.minuscolo(x))).unwrap_or("");
        if vietato(&ix.percorso(x), Categoria::Scelti, z.l, z.protette).is_some() {
            return Esame::Resta("Protected: contains files that must not be touched".into());
        }
        if EST_PROGRAMMI.contains(&e) {
            return Esame::Decidi("Contains a program: it might stop opening".into());
        }
        console += di_console(e) as u64;
        *tipi.entry(tipo(e)).or_default() += 1;
    }
    if c.delicato {
        return Esame::Resta("Protected: contains a link or files that may hold passwords".into());
    }
    // il tipo di una cartella vale solo se riguarda almeno 9 file su 10
    let tipo = tipi.into_iter().find(|(_, n)| n * 10 >= c.file * 9).and_then(|x| x.0);
    Esame::Muovi(Elemento { i, dir: true, nome, tipo, console: console * 10 >= c.file * 9, size: v.size, file: c.file, mtime: c.recente })
}

/// Proposta di riordino di una cartella dell'utente. Err = perché non si può fare.
pub fn proponi(ix: &Indice, l: &Luoghi, protette: &[String], luogo: Luogo, s: &Scelta) -> Result<Piano, String> {
    let nome = luogo.titolo();
    let d = ix
        .trova(&format!("{}\\{}", l.casa, luogo.cartella()))
        .ok_or_else(|| format!("The {nome} folder is not on the scanned drives, or it was moved (for example to OneDrive)."))?;
    if ix.voci[d as usize].flag & F_RIMANDO != 0 {
        return Err(format!("The {nome} folder is a link to another folder: it will not be tidied."));
    }
    let z = Zone { ix, casa: &l.casa, l, protette, ora: adesso(), mesi: s.mesi, luogo };
    let qui = ix.percorso(d);
    let mut piano = Piano::default();
    let fermo = |i: u32, motivo: String| Fermo { percorso: ix.percorso(i), dir: ix.voci[i as usize].dir(), motivo };
    // elemento, mete rimaste (l'ultima è quella in uso), ultimo motivo di rifiuto
    let mut att: Vec<(Elemento, Vec<Meta>, String)> = vec![];
    for &i in ix.figli(d) {
        match esamina(&z, i) {
            Esame::Ignora => {}
            Esame::Resta(m) => piano.restano.push(fermo(i, m)),
            Esame::Decidi(m) => piano.decidi.push(fermo(i, m)),
            Esame::Muovi(e) => {
                let mut m = z.mete(s, &e);
                m.reverse();
                att.push((e, m, "No criterion matches".into()));
            }
        }
    }
    // ogni giro toglie una sottocartella, una meta o un elemento: prima o poi si ferma
    loop {
        let mut cambiato = false;
        // mete impossibili
        for (_, mete, perche) in &mut att {
            while let Some(m) = mete.last_mut() {
                let nuovi = (0..=m.sotto.len()).filter(|&k| k > 0 && !z.esiste(&Meta { sotto: m.sotto[..k].to_vec(), ..m.clone() }.cartella())).count();
                if nuovi > LIVELLI_NUOVI {
                    m.sotto.truncate(m.sotto.len() - (nuovi - LIVELLI_NUOVI));
                }
                let no = if !z.esiste(&m.base) {
                    Some(format!("The folder {} does not exist", m.base))
                } else {
                    vietato(&format!("{}\\x", m.cartella()), Categoria::Scelti, l, protette).map(|v| format!("The destination {v}"))
                };
                let Some(no) = no else { break };
                *perche = no;
                mete.pop();
                cambiato = true;
            }
        }
        // chi non ha più mete, o troverebbe un omonimo, lo decide l'utente
        let mut k = 0;
        while k < att.len() {
            if att[k].1.last().is_some_and(|m| m.cartella().eq_ignore_ascii_case(&qui)) {
                piano.restano.push(fermo(att.remove(k).0.i, "Already in the right folder".into()));
                cambiato = true;
                continue;
            }
            let no = match att[k].1.last() {
                None => Some(att[k].2.clone()),
                Some(m) => {
                    let c = m.cartella();
                    ix.trova(&format!("{c}\\{}", att[k].0.nome)).map(|_| format!("{c} already has something with the same name"))
                }
            };
            if let Some(m) = no {
                piano.decidi.push(fermo(att.remove(k).0.i, m));
                cambiato = true;
            } else {
                k += 1;
            }
        }
        // una cartella dove vanno altri file è già al suo posto
        let mete: Vec<String> = att.iter().map(|a| a.1.last().unwrap().cartella().to_lowercase()).collect();
        if let Some(k) = att.iter().position(|a| a.0.dir && mete.iter().any(|m| sotto_o_uguale(m, &ix.percorso(a.0.i).to_lowercase()))) {
            piano.restano.push(fermo(att.remove(k).0.i, "Already the right folder: other similar files go here".into()));
            continue;
        }
        // nessuna cartella nuova per meno di 3 elementi. Le cartelle da confermare a mano
        // non bastano a giustificarne una per i file già selezionati.
        let quanti = |c: &str, solo_file: bool| att.iter().zip(&mete).filter(|(a, m)| sotto_o_uguale(m, c) && !(solo_file && a.0.dir)).count();
        let pochi: Vec<usize> = (0..att.len()).filter(|&k| !z.esiste(&mete[k]) && quanti(&mete[k], !att[k].0.dir) < MINIMO_CARTELLA).collect();
        for k in pochi {
            let (_, mete, perche) = &mut att[k];
            let m = mete.last_mut().unwrap();
            if m.sotto.len() > m.minimo {
                m.sotto.pop();
            } else {
                *perche = format!("\"{}\" would be a new folder with fewer than {MINIMO_CARTELLA} items", m.sotto.join("\\"));
                mete.pop();
            }
            cambiato = true;
        }
        if !cambiato {
            break;
        }
    }
    for (e, mete, _) in att {
        let m = mete.last().unwrap();
        piano.sposta.push(Spostamento {
            percorso: ix.percorso(e.i),
            destinazione: format!("{}\\{}", m.cartella(), e.nome),
            dir: e.dir,
            size: e.size,
            file: e.file,
            mtime: e.mtime,
            motivo: m.motivo.clone(),
            livello: if e.dir { Livello::Giallo } else { Livello::Verde },
        });
    }
    piano.sposta.sort_by_key(|s| (s.cartella().to_lowercase(), s.nome().to_lowercase()));
    for v in [&mut piano.decidi, &mut piano.restano] {
        v.sort_by_key(|f| (f.motivo.clone(), f.percorso.to_lowercase()));
    }
    Ok(piano)
}

/// Cartelle che il riordino creerebbe, in ordine.
pub fn cartelle_nuove<'a>(ix: &Indice, s: impl Iterator<Item = &'a Spostamento>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for x in s {
        let c = x.cartella();
        for (k, _) in c.match_indices('\\').skip(1).chain([(c.len(), "")]) {
            if ix.trova(&c[..k]).is_none() && !out.iter().any(|o| o.eq_ignore_ascii_case(&c[..k])) {
                out.push(c[..k].into());
            }
        }
    }
    out.sort_by_key(|c| c.to_lowercase());
    out
}

#[cfg(test)]
mod prove {
    use super::*;
    #[test]
    fn riconosce_argomenti() {
        let a = |n: &str| argomento(n).map(|k| ARGOMENTI[k].0);
        assert_eq!(a("AppuntiChimica_v2.pdf"), Some("School"));
        assert_eq!(a("fattura-luce 2025.pdf"), Some("Invoices"));
        assert_eq!(a("F24.pdf"), Some("Invoices"));
        assert_eq!(a("Tesina Minecraft.docx"), None, "a pari merito non si sceglie");
        // parti di altre parole non contano
        assert_eq!(a("cvs.txt"), None);
        assert_eq!(a("sintesi.txt"), None);
    }
    #[test]
    fn nomi_con_date_e_numeri() {
        assert_eq!(data_nel_nome("Screen_Recording_20260512_210437_Instagram.mp4"), Some((2026, 5)));
        assert_eq!(data_nel_nome("WhatsApp Image 2025-12-08 at 14.52.02.jpeg"), Some((2025, 12)));
        assert_eq!(data_nel_nome("IMG_99999999.jpg"), None);
        assert_eq!(data_nel_nome("foto 2026-13-01.jpg"), None);
        assert_eq!(data_nel_nome("foto è 1.jpg"), None);
        assert_eq!((senza_numero("a v0.3 (1)"), senza_numero("a (b)"), senza_numero("(1)")), ("a v0.3", "a (b)", "(1)"));
    }
    #[test]
    fn date() {
        // 25/12/2026 12:00 UTC e 29/02/2024 12:00 UTC
        for (unix, am) in [(1_798_200_000u64, (2026, 12)), (1_709_208_000, (2024, 2))] {
            assert_eq!(anno_mese((unix + 11_644_473_600) * 10_000_000), am);
        }
    }
}
