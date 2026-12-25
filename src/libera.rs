//! "Libera spazio": trova ciò che si può eliminare e dice perché.
//! Qui non si elimina nulla: le proposte passano a `cestino`, dopo la conferma.
use crate::archivio;
use crate::gruppi::{Fonti, Luoghi};
use crate::indice::*;
use crate::ricerca::{adesso, estensione};
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const GIORNO: u64 = 864_000_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Categoria {
    Scelti,
    Temporanei,
    Cache,
    Doppioni,
    DownloadInterrotti,
    Installer,
    Estratti,
}
impl Categoria {
    pub const TUTTE: [Categoria; 7] = [
        Categoria::Scelti,
        Categoria::Temporanei,
        Categoria::Cache,
        Categoria::Doppioni,
        Categoria::DownloadInterrotti,
        Categoria::Installer,
        Categoria::Estratti,
    ];
    pub fn titolo(self) -> &'static str {
        match self {
            Categoria::Scelti => "Chosen by you",
            Categoria::Temporanei => "Temporary files",
            Categoria::Cache => "Cache",
            Categoria::Doppioni => "Identical duplicates",
            Categoria::DownloadInterrotti => "Interrupted downloads",
            Categoria::Installer => "Installers already used",
            Categoria::Estratti => "Archives already extracted",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Livello {
    Verde,
    Giallo,
}

#[derive(Clone, Debug)]
pub struct Proposta {
    pub percorso: String,
    pub dir: bool,
    /// Spazio occupato sul disco.
    pub peso: u64,
    pub file: u64,
    pub utente: String,
    pub cat: Categoria,
    pub livello: Livello,
    pub motivo: String,
    /// Per i doppioni la copia che resta, per gli archivi la cartella estratta.
    pub tieni: Option<String>,
    /// Per ricontrollare prima di agire che il file non sia cambiato.
    pub size: u64,
    pub mtime: u64,
}

pub const CONDIVISI: &str = "Condivisi";

/// Utente a cui appartiene un percorso, dalla cartella in C:\Users.
pub fn utente(p: &str) -> String {
    let mut c = p.split('\\').skip(1);
    match (c.next(), c.next()) {
        (Some(u), Some(n)) if u.eq_ignore_ascii_case("users") && !["public", "default", "all users", "default user"].contains(&n.to_lowercase().as_str()) => n.into(),
        _ => CONDIVISI.into(),
    }
}

const EST_SEGRETE: &[&str] = &["kdbx", "kdb", "pem", "key", "ppk", "pfx", "p12", "gpg", "asc", "jks", "keystore", "ovpn", "wallet"];
const EST_DISCHI: &[&str] = &["vhd", "vhdx", "vmdk", "vdi", "qcow2", "avhdx"];
pub(crate) const SALVATAGGI: &[&str] = &["saves", "saved games", "savegames", "savedgames", ".minecraft", "curseforge", "my games", "userdata"];

/// Cose che, perse, chiudono fuori da un account o da un portafoglio. Gli spazi valgono anche
/// per trattini e simili: "backup-codes", "recovery_phrase".
const FRASI_SEGRETE: &[&str] = &[
    "seed phrase", "recovery phrase", "recovery key", "recovery code", "backup code", "backup key", "private key", "frase di recupero", "frase seed", "codici di recupero", "codice di recupero",
    "codici di backup", "codice di backup", "codici di ripristino", "codice di ripristino", "chiave di recupero", "chiave di ripristino", "chiavi di recupero", "chiavi di ripristino", "chiave privata", "chiavi private",
];
fn frase_segreta(nome: &str) -> bool {
    // controllo veloce: questa funzione gira su ogni file del disco
    if !["seed", "recover", "backup", "privat", "recuper", "ripristin"].iter().any(|s| nome.contains(s)) {
        return false;
    }
    let n = nome.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
    FRASI_SEGRETE.iter().any(|f| n.contains(f) || n.contains(&f.replace(' ', "")))
}
/// Il nome (già minuscolo) fa pensare a password, chiavi o codici di recupero? Nel dubbio sì:
/// il file resta semplicemente dov'è.
fn segreto(nome: &str) -> bool {
    let e = std::str::from_utf8(estensione(nome.as_bytes())).unwrap_or("");
    EST_SEGRETE.contains(&e)
        || ["password", "passwort", "passphrase", "credenzial", "credential", "mnemonic", "bitlocker", "id_rsa", "id_ed25519"].iter().any(|s| nome.contains(s))
        || frase_segreta(nome)
        || [".ssh", ".gnupg", ".aws", ".kube"].contains(&nome)
}

/// Nomi di cache dei programmi basati su Chromium (browser, Discord, VS Code...).
const CHROMIUM: &[&str] =
    &["cache", "code cache", "gpucache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "grshadercache", "graphitedawncache", "shadercache", "cacheddata", "cachedextensionvsixs"];
/// Altre cache conosciute: (percorso sotto la cartella dell'utente, livello, spiegazione).
const NOTE: &[(&str, Livello, &str)] = &[
    ("appdata\\local\\d3dscache", Livello::Verde, "DirectX shaders: Windows rebuilds them"),
    ("appdata\\local\\nvidia\\dxcache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\nvidia\\glcache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\amd\\dxcache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\amd\\dxccache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\amd\\vkcache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\amd\\glcache", Livello::Verde, "Graphics card shaders: rebuilt automatically"),
    ("appdata\\local\\crashdumps", Livello::Verde, "Memory dumps of programs that crashed"),
    ("appdata\\local\\npm-cache", Livello::Giallo, "npm packages: downloaded again when needed"),
    ("appdata\\local\\pip\\cache", Livello::Giallo, "Python packages: downloaded again when needed"),
    ("appdata\\local\\yarn\\cache", Livello::Giallo, "Yarn packages: downloaded again when needed"),
    (".gradle\\caches", Livello::Giallo, "Gradle libraries: downloaded again at the next build"),
    (".bun\\install\\cache", Livello::Giallo, "Bun packages: downloaded again when needed"),
];

pub(crate) fn sotto_o_uguale(p: &str, base: &str) -> bool {
    let b = base.trim_end_matches('\\');
    !b.is_empty() && (p == b || p.strip_prefix(b).is_some_and(|r| r.starts_with('\\')))
}

/// Ultima parola su cosa non si tocca. Viene chiamata quando si crea la proposta
/// e di nuovo un attimo prima di spostare il file nel Cestino.
pub fn vietato(percorso: &str, cat: Categoria, l: &Luoghi, protette: &[String]) -> Option<String> {
    let p = percorso.to_lowercase().replace('/', "\\");
    let c: Vec<&str> = p.split('\\').collect();
    let b = p.as_bytes();
    // solo percorsi completi e semplici: niente "..", niente prefissi speciali
    if c.len() < 2 || b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || c[0].len() != 2 {
        return Some("is a whole drive or an invalid path".into());
    }
    if c[1..].iter().any(|x| x.is_empty() || *x == "." || *x == ".." || x.ends_with(' ') || x.ends_with('.') || x.contains([':', '*', '?', '"', '<', '>', '|'])) {
        return Some("has a name Windows may misread".into());
    }
    if let Some(x) = protette.iter().find(|x| {
        let x = x.to_lowercase();
        sotto_o_uguale(&p, &x) || sotto_o_uguale(&x, &p)
    }) {
        return Some(format!("is a folder you protected ({x})"));
    }
    if c[1] == "claude" {
        return Some("the Claude folder is protected".into());
    }
    let nome = *c.last().unwrap();
    if c[1..].iter().any(|x| segreto(x)) {
        return Some("may contain passwords or keys".into());
    }
    let utente = c[1] == "users" && c.len() > 3;
    let dopo = |n: usize| c.get(n..).map(|x| x.join("\\")).unwrap_or_default();

    // queste categorie sono ammesse solo in posti precisi
    match cat {
        Categoria::Temporanei => {
            let ok = utente && c.len() == 7 && dopo(3).starts_with("appdata\\local\\temp\\");
            return (!ok).then(|| "is not in the temporary files folder".into());
        }
        Categoria::Cache => {
            let casa = dopo(3);
            let steam = c.len() >= 5 && c[c.len() - 3] == "steamapps" && c[c.len() - 2] == "shadercache" && nome.bytes().all(|b| b.is_ascii_digit());
            let ok = steam
                || utente
                    && (NOTE.iter().any(|n| n.0 == casa)
                        || casa.starts_with("appdata\\local\\mozilla\\firefox\\profiles\\") && nome == "cache2"
                        || casa.starts_with("appdata\\") && c.len() >= 7 && CHROMIUM.contains(&nome));
            return (!ok).then(|| "is not a known cache".into());
        }
        Categoria::DownloadInterrotti => {
            let e = std::str::from_utf8(estensione(nome.as_bytes())).unwrap_or("");
            let ok = utente && c.len() > 4 && c[3] == "downloads" && EST_INTERROTTI.contains(&e);
            return (!ok).then(|| "is not an interrupted download".into());
        }
        // solo file sciolti: più in fondo potrebbero far parte di un programma
        Categoria::Installer => {
            let ok = utente && c.len() == 5 && c[3] == "downloads" && [".exe", ".msi"].iter().any(|e| nome.ends_with(e));
            return (!ok).then(|| "is not an installer in Downloads".into());
        }
        Categoria::Estratti => {
            let ok = utente && c.len() == 5 && ["downloads", "desktop"].contains(&c[3]) && nome.rsplit_once('.').is_some_and(|x| archivio::ESTENSIONI.contains(&x.1));
            return (!ok).then(|| "is not an archive in Downloads or on the Desktop".into());
        }
        Categoria::Doppioni | Categoria::Scelti => {}
    }

    for (b, perche) in [
        (&l.windows, "is part of Windows"),
        (&l.pf, "is a program: remove it with its uninstaller"),
        (&l.pf86, "is a program: remove it with its uninstaller"),
        (&l.programdata, "contains program data"),
    ] {
        let b = b.to_lowercase();
        if sotto_o_uguale(&p, &b) || !b.is_empty() && sotto_o_uguale(&b, &p) {
            return Some(perche.into());
        }
    }
    if c[1].starts_with('$') || ["windows", "program files", "program files (x86)", "programdata", "system volume information", "recovery", "boot", "perflogs", "windows.old", "pagefile.sys", "hiberfil.sys", "swapfile.sys", "bootmgr", "documents and settings"].contains(&c[1]) {
        return Some("is a system file or folder".into());
    }
    if c[1] == "users" {
        const BASE: &[&str] = &["desktop", "documents", "downloads", "pictures", "videos", "music", "appdata", "favorites", "links", "contacts", "searches", "3d objects"];
        if c.len() <= 3 || c.len() == 4 && BASE.contains(&nome) || nome.starts_with("ntuser") {
            return Some("is a main user folder".into());
        }
        if c[3] == "appdata" {
            return Some("contains program data and settings".into());
        }
        if c[3].starts_with("onedrive") {
            return Some("is in OneDrive: it would disappear from the cloud too".into());
        }
    }
    if c.contains(&"steamapps") {
        return Some("is a game: remove it from its launcher".into());
    }
    if c[1..].iter().any(|x| SALVATAGGI.contains(x)) {
        return Some("may contain game saves".into());
    }
    let e = std::str::from_utf8(estensione(nome.as_bytes())).unwrap_or("");
    if EST_DISCHI.contains(&e) {
        return Some("is a virtual disk".into());
    }
    None
}

pub(crate) const EST_INTERROTTI: &[&str] = &["crdownload", "part", "partial", "opdownload", "download", "tmp"];
/// Tipi per cui una copia identica è davvero superflua. Restano fuori librerie, mod e
/// file dei programmi: lì lo stesso file può servire in due posti.
const EST_DOPPIONI: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "tif", "tiff", "psd", "raw", "cr2", "nef", "arw", "dng", "mp4", "mkv", "avi", "mov",
    "wmv", "webm", "m4v", "mpg", "mpeg", "mp3", "flac", "wav", "ogg", "m4a", "aac", "wma", "opus", "pdf", "doc", "docx", "odt", "rtf", "xls",
    "xlsx", "ods", "ppt", "pptx", "odp", "epub", "zip", "rar", "7z", "tar", "gz", "xz", "bz2", "iso", "img", "exe", "msi", "apk", "gguf",
    "safetensors", "nsp", "xci",
];

pub struct Avanza {
    pub fatti: AtomicU64,
    pub totale: AtomicU64,
    pub stop: AtomicBool,
}
impl Default for Avanza {
    fn default() -> Self {
        Avanza { fatti: 0.into(), totale: 0.into(), stop: false.into() }
    }
}

pub(crate) struct Contenuto {
    pub(crate) file: u64,
    pub(crate) recente: u64,
    /// Rimandi, repository o file riservati: la cartella non si propone.
    pub(crate) delicato: bool,
}
pub(crate) fn contenuto(ix: &Indice, i: u32) -> Contenuto {
    let mut r = Contenuto { file: 0, recente: 0, delicato: false };
    let mut pila = vec![i];
    while let Some(x) = pila.pop() {
        let v = &ix.voci[x as usize];
        // un file appena estratto può avere una vecchia data di modifica: conta anche la creazione
        r.recente = r.recente.max(v.mtime).max(v.ctime);
        let n = std::str::from_utf8(ix.minuscolo(x)).unwrap_or("");
        r.delicato |= v.flag & F_RIMANDO != 0 || n == ".git" || segreto(n);
        if v.dir() {
            pila.extend(ix.figli(x));
        } else {
            r.file += 1;
        }
    }
    r
}

fn proposta(ix: &Indice, i: u32, file: u64, cat: Categoria, livello: Livello, motivo: String) -> Proposta {
    let v = &ix.voci[i as usize];
    let percorso = ix.percorso(i);
    Proposta { utente: utente(&percorso), percorso, dir: v.dir(), peso: v.alloc, file, cat, livello, motivo, tieni: None, size: v.size, mtime: v.mtime }
}

/// Un file o una cartella scelti a mano. Err = perché non si può.
pub fn scelto(ix: &Indice, i: u32, l: &Luoghi, protette: &[String]) -> Result<Proposta, String> {
    let v = &ix.voci[i as usize];
    if let Some(m) = vietato(&ix.percorso(i), Categoria::Scelti, l, protette) {
        return Err(m);
    }
    if v.flag & F_RIMANDO != 0 {
        return Err("is a link to another folder".into());
    }
    let c = contenuto(ix, i);
    if v.dir() && c.delicato {
        return Err("contains a project, a link or files that may hold passwords".into());
    }
    Ok(proposta(ix, i, c.file, Categoria::Scelti, Livello::Verde, "Added by you".into()))
}

pub fn cerca(ix: &Indice, f: &Fonti, protette: &[String], disco: &str, av: &Avanza) -> Vec<Proposta> {
    let ora = adesso();
    let l = &f.luoghi;
    let mut out: Vec<Proposta> = vec![];
    let aggiungi = |out: &mut Vec<Proposta>, p: Proposta| {
        if p.peso > 0 && vietato(&p.percorso, p.cat, l, protette).is_none() {
            out.push(p);
        }
    };
    let utenti: Vec<u32> = match ix.trova(&format!("{disco}\\Users")) {
        Some(u) => ix.figli(u).iter().copied().filter(|&c| ix.voci[c as usize].dir() && ix.voci[c as usize].flag & F_RIMANDO == 0 && utente(&ix.percorso(c)) != CONDIVISI).collect(),
        None => vec![],
    };
    for &u in &utenti {
        let casa = ix.percorso(u);
        // temporanei: ogni elemento di primo livello fermo da 7 giorni, contenuto compreso
        if let Some(t) = ix.trova(&format!("{casa}\\AppData\\Local\\Temp")) {
            for &c in ix.figli(t) {
                let k = contenuto(ix, c);
                if !k.delicato && k.recente + 7 * GIORNO < ora {
                    let g = (ora - k.recente) / GIORNO;
                    aggiungi(&mut out, proposta(ix, c, k.file, Categoria::Temporanei, Livello::Verde, format!("Temporary, unused for {g} days")));
                }
            }
        }
        for (p, liv, m) in NOTE {
            if let Some(v) = ix.trova(&format!("{casa}\\{p}")) {
                let k = contenuto(ix, v);
                if ix.voci[v as usize].dir() && !k.delicato {
                    aggiungi(&mut out, proposta(ix, v, k.file, Categoria::Cache, *liv, m.to_string()));
                }
            }
        }
        // cache di browser e programmi basati su Chromium, riconosciute dai vicini tipici
        if let Some(a) = ix.trova(&format!("{casa}\\AppData")) {
            let mut pila = vec![(a, 0)];
            while let Some((d, liv)) = pila.pop() {
                let ha = |n: &str| ix.figlio(d, n).is_some();
                let chromium = ha("local storage") || ha("preferences") || ha("local state") || ha("session storage");
                for &c in ix.figli(d) {
                    let v = &ix.voci[c as usize];
                    if !v.dir() || v.flag & F_RIMANDO != 0 {
                        continue;
                    }
                    let n = std::str::from_utf8(ix.minuscolo(c)).unwrap_or("");
                    if liv == 1 && n == "temp" {
                        continue;
                    }
                    if chromium && CHROMIUM.contains(&n) || n == "cache2" && ix.percorso(c).to_lowercase().contains("\\firefox\\profiles\\") {
                        let k = contenuto(ix, c);
                        if !k.delicato {
                            let app = ix.percorso(d);
                            let di = app.split('\\').skip(5).filter(|x| !["User Data", "Default", "Packages", "LocalCache", "Roaming", "Local", "EBWebView"].contains(x)).take(2).collect::<Vec<_>>().join(" ");
                            aggiungi(&mut out, proposta(ix, c, k.file, Categoria::Cache, Livello::Verde, format!("Cache of {di}: rebuilds itself")));
                        }
                    } else if liv < 10 {
                        pila.push((c, liv + 1));
                    }
                }
            }
        }
        // download interrotti
        if let Some(d) = ix.trova(&format!("{casa}\\Downloads")) {
            let mut pila = vec![d];
            while let Some(x) = pila.pop() {
                for &c in ix.figli(x) {
                    let v = &ix.voci[c as usize];
                    if v.flag & F_RIMANDO != 0 {
                        continue;
                    }
                    if v.dir() {
                        pila.push(c);
                        continue;
                    }
                    let e = std::str::from_utf8(estensione(ix.minuscolo(c))).unwrap_or("");
                    let r = v.mtime.max(v.ctime);
                    if EST_INTERROTTI.contains(&e) && r + 7 * GIORNO < ora {
                        aggiungi(&mut out, proposta(ix, c, 1, Categoria::DownloadInterrotti, Livello::Verde, format!("Incomplete download, unused for {} days", (ora - r) / GIORNO)));
                    }
                }
            }
        }
    }
    // shader dei giochi Steam
    let mut apps: Vec<&String> = f.steam.iter().map(|s| &s.0).collect();
    apps.sort();
    apps.dedup();
    for a in apps {
        let Some(s) = ix.trova(&format!("{a}\\shadercache")).filter(|_| a.to_lowercase().starts_with(&disco.to_lowercase())) else { continue };
        for &c in ix.figli(s) {
            let k = contenuto(ix, c);
            if !ix.voci[c as usize].dir() || k.delicato {
                continue;
            }
            let g = f.steam.iter().find(|x| x.1 == ix.nome(c)).map_or("a game no longer installed", |x| &x.2);
            aggiungi(&mut out, proposta(ix, c, k.file, Categoria::Cache, Livello::Verde, format!("Shaders of {g}: Steam rebuilds them")));
        }
    }
    for &u in &utenti {
        if av.stop.load(Ordering::Relaxed) {
            break;
        }
        for p in doppioni(ix, u, l, protette, av) {
            aggiungi(&mut out, p);
        }
    }
    // dopo i doppioni: se un file è in tutte e due le liste vince la prima proposta
    for &u in &utenti {
        installer(ix, u, f, ora, &mut |p| aggiungi(&mut out, p));
        estratti(ix, u, l, protette, ora, &mut |p| aggiungi(&mut out, p));
    }
    // niente doppi conteggi: una proposta dentro un'altra si scarta
    out.sort_by(|a, b| a.percorso.to_lowercase().cmp(&b.percorso.to_lowercase()));
    let mut r: Vec<Proposta> = vec![];
    for p in out {
        let q = p.percorso.to_lowercase();
        if !r.iter().rev().take(50).any(|x| sotto_o_uguale(&q, &x.percorso.to_lowercase())) {
            r.push(p);
        }
    }
    r.sort_by(|a, b| b.peso.cmp(&a.peso));
    r
}

/// "GitHubDesktopSetup-x64.exe" e "GitHub Desktop 3.4 (x64)" -> "githubdesktop"
fn nome_programma(n: &str) -> String {
    const RUMORE: &[&str] = &["setup", "installer", "install", "win", "win32", "win64", "windows", "x64", "x86", "amd64", "arm64", "bit", "portable", "user", "version", "versione", "release", "latest", "stable"];
    let n = n.to_lowercase();
    let mut out = String::new();
    for p in n.split(|c: char| !c.is_alphanumeric()) {
        let p = RUMORE[..3].iter().find_map(|r| p.strip_suffix(r)).unwrap_or(p);
        let v = p.strip_prefix('v').unwrap_or(p);
        // versioni ("v2", "6", "64bit") e parole generiche non fanno parte del nome
        if !v.starts_with(|c: char| c.is_ascii_digit()) && !RUMORE.contains(&p) {
            out += p;
        }
    }
    out
}

/// E5: installer sciolti in Download, fermi da 30 giorni, di un programma già installato.
fn installer(ix: &Indice, u: u32, f: &Fonti, ora: u64, aggiungi: &mut dyn FnMut(Proposta)) {
    let casa = ix.percorso(u);
    // l'elenco dei programmi è quello di chi usa l'app: per gli altri utenti non vale
    if !casa.eq_ignore_ascii_case(&f.luoghi.casa) {
        return;
    }
    let Some(d) = ix.trova(&format!("{casa}\\Downloads")) else { return };
    let noti: HashMap<String, &String> = f.nomi_installati.iter().map(|n| (nome_programma(n), n)).filter(|x| x.0.chars().count() >= 4).collect();
    for &c in ix.figli(d) {
        let v = &ix.voci[c as usize];
        let e = estensione(ix.minuscolo(c));
        let recente = v.mtime.max(v.ctime);
        if v.dir() || v.flag & F_RIMANDO != 0 || !matches!(e, b"exe" | b"msi") || recente + 30 * GIORNO > ora {
            continue;
        }
        let nome = ix.nome(c);
        let Some(app) = noti.get(&nome_programma(&nome[..nome.len() - 4])) else { continue };
        // se il programma risulta installato proprio qui, questo è il programma e non l'installer
        let p = ix.percorso(c).to_lowercase();
        if f.installati.iter().any(|i| sotto_o_uguale(&p, &i.cartella.to_lowercase())) {
            continue;
        }
        aggiungi(proposta(ix, c, 1, Categoria::Installer, Livello::Giallo, format!("{app} is already installed; unused for {} days", (ora - recente) / GIORNO)));
    }
}

/// E6: archivi in Download o sul Desktop con accanto una cartella che ha gli stessi file.
fn estratti(ix: &Indice, u: u32, l: &Luoghi, protette: &[String], ora: u64, aggiungi: &mut dyn FnMut(Proposta)) {
    let casa = ix.percorso(u);
    for base in ["Downloads", "Desktop"] {
        let Some(d) = ix.trova(&format!("{casa}\\{base}")) else { continue };
        for &c in ix.figli(d) {
            let v = &ix.voci[c as usize];
            let p = ix.percorso(c);
            if v.dir() || v.flag & F_RIMANDO != 0 || !archivio::ESTENSIONI.iter().any(|e| e.as_bytes() == estensione(ix.minuscolo(c))) || v.mtime.max(v.ctime) + 14 * GIORNO > ora || vietato(&p, Categoria::Estratti, l, protette).is_some() {
                continue;
            }
            let Some(z) = archivio::elenco(&p) else { continue };
            let nome = ix.nome(c).rsplit_once('.').map_or("", |x| x.0).trim_end();
            let c_e = |q: &str, x: &archivio::VoceArchivio| ix.trova(q).is_some_and(|i| !ix.voci[i as usize].dir() && ix.voci[i as usize].size == x.size);
            let cartella = [Some(nome), Some(crate::riordino::senza_numero(nome)), archivio::cima(&z)]
                .into_iter()
                .flatten()
                .filter_map(|n| ix.figlio(d, &n.to_lowercase()))
                .filter(|&k| ix.voci[k as usize].dir() && ix.voci[k as usize].flag & F_RIMANDO == 0)
                .map(|k| ix.percorso(k))
                .find(|k| archivio::estratto(&z, k, c_e));
            if let Some(k) = cartella {
                let mut q = proposta(ix, c, 1, Categoria::Estratti, Livello::Giallo, format!("Already extracted to {k}"));
                q.tieni = Some(k);
                aggiungi(q);
            }
        }
    }
}

/// Legge un file calcolandone l'impronta; `estremi` = solo i primi e gli ultimi 64 KB.
fn impronta(p: &str, size: u64, estremi: bool, av: &Avanza) -> Option<[u8; 32]> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(crate::sistema::reale(p)).ok()?;
    let mut h = blake3::Hasher::new();
    let mut b = vec![0u8; if estremi { 65536 } else { 1 << 20 }];
    if estremi {
        f.read_exact(&mut b).ok()?;
        h.update(&b);
        f.seek(SeekFrom::Start(size - 65536)).ok()?;
        f.read_exact(&mut b).ok()?;
        h.update(&b);
    } else {
        let mut letti = 0;
        loop {
            if av.stop.load(Ordering::Relaxed) {
                return None;
            }
            let n = f.read(&mut b).ok()?;
            if n == 0 {
                break;
            }
            h.update(&b[..n]);
            letti += n as u64;
            av.fatti.fetch_add(n as u64, Ordering::Relaxed);
        }
        if letti != size {
            return None; // cambiato durante la lettura
        }
    }
    Some(*h.finalize().as_bytes())
}

/// Confronto definitivo, byte per byte, subito prima di eliminare una copia.
pub fn identici(a: &str, b: &str) -> bool {
    let (Ok(mut x), Ok(mut y)) = (std::fs::File::open(crate::sistema::reale(a)), std::fs::File::open(crate::sistema::reale(b))) else { return false };
    let (Ok(m), Ok(n)) = (x.metadata(), y.metadata()) else { return false };
    if m.len() != n.len() || m.len() == 0 {
        return false;
    }
    let (mut p, mut q) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let mut resta = m.len();
    while resta > 0 {
        let k = resta.min(1 << 20) as usize;
        if x.read_exact(&mut p[..k]).is_err() || y.read_exact(&mut q[..k]).is_err() || p[..k] != q[..k] {
            return false;
        }
        resta -= k as u64;
    }
    true
}

/// "foto (1).jpg", "foto - Copia.jpg", "foto - Copy (2).jpg"
fn nome_da_copia(n: &str) -> bool {
    let s = n.rsplit_once('.').map_or(n, |x| x.0).trim_end();
    let s2 = match s.strip_suffix(')').and_then(|x| x.rsplit_once('(')) {
        Some((a, k)) if !k.is_empty() && k.len() < 4 && k.bytes().all(|b| b.is_ascii_digit()) => return !a.trim().is_empty(),
        _ => s,
    };
    s2.ends_with("- copia") || s2.ends_with("- copy")
}

fn doppioni(ix: &Indice, u: u32, l: &Luoghi, protette: &[String], av: &Avanza) -> Vec<Proposta> {
    let casa = ix.percorso(u);
    let mut per_dim: HashMap<u64, Vec<u32>> = HashMap::new();
    for base in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
        let Some(b) = ix.trova(&format!("{casa}\\{base}")) else { continue };
        let mut pila = vec![(b, 0)];
        while let Some((d, liv)) = pila.pop() {
            let salta = |n: &str| ["mods", "node_modules", "build", "target", "resourcepacks", "shaderpacks", "versions", "libraries", "plugins", "world"].contains(&n);
            if liv > 0 && (crate::gruppi::e_progetto(ix, d) || salta(std::str::from_utf8(ix.minuscolo(d)).unwrap_or(""))) {
                continue;
            }
            for &c in ix.figli(d) {
                let v = &ix.voci[c as usize];
                if v.flag & (F_RIMANDO | F_LINK | F_PIU_NOMI) != 0 {
                    continue;
                }
                if v.dir() {
                    pila.push((c, liv + 1));
                    continue;
                }
                let e = std::str::from_utf8(estensione(ix.minuscolo(c))).unwrap_or("");
                // gli eseguibili solo se sciolti in Download o Desktop: altrove fanno parte di un programma
                let prog = ["exe", "msi"].contains(&e) && (liv > 0 || !["Downloads", "Desktop"].contains(&base));
                // alloc 0 = file solo nel cloud: leggerlo lo scaricherebbe
                if v.size >= 1 << 20 && v.alloc > 0 && EST_DOPPIONI.contains(&e) && !prog && vietato(&ix.percorso(c), Categoria::Doppioni, l, protette).is_none() {
                    per_dim.entry(v.size).or_default().push(c);
                }
            }
        }
    }
    let gruppi: Vec<(u64, Vec<u32>)> = per_dim.into_iter().filter(|g| g.1.len() > 1).collect();
    // prima un controllo rapido sugli estremi, poi la lettura completa solo dei sospetti
    let sospetti: Vec<(u64, Vec<u32>)> = gruppi
        .par_iter()
        .flat_map_iter(|(s, g)| {
            let mut m: HashMap<[u8; 32], Vec<u32>> = HashMap::new();
            for &i in g {
                if let Some(h) = impronta(&ix.percorso(i), *s, true, av) {
                    m.entry(h).or_default().push(i);
                }
            }
            m.into_values().filter(|v| v.len() > 1).map(|v| (*s, v)).collect::<Vec<_>>()
        })
        .collect();
    av.totale.fetch_add(sospetti.iter().map(|(s, v)| s * v.len() as u64).sum(), Ordering::Relaxed);
    let dl = format!("{casa}\\Downloads\\").to_lowercase();
    let dt = format!("{casa}\\Desktop\\").to_lowercase();
    sospetti
        .par_iter()
        .flat_map_iter(|(s, g)| {
            let mut m: HashMap<[u8; 32], Vec<u32>> = HashMap::new();
            for &i in g {
                if let Some(h) = impronta(&ix.percorso(i), *s, false, av) {
                    m.entry(h).or_default().push(i);
                }
            }
            let mut out = vec![];
            for mut v in m.into_values().filter(|v| v.len() > 1) {
                // resta quello nella cartella migliore, col nome più pulito, il più vecchio
                v.sort_by_key(|&i| {
                    let p = ix.percorso(i).to_lowercase();
                    let x = &ix.voci[i as usize];
                    let zona = if p.starts_with(&dl) { 2 } else if p.starts_with(&dt) { 1 } else { 0 };
                    (zona, nome_da_copia(std::str::from_utf8(ix.minuscolo(i)).unwrap_or("")), x.ctime.min(x.mtime), p)
                });
                let tieni = ix.percorso(v[0]);
                for &i in &v[1..] {
                    let p = ix.percorso(i).to_lowercase();
                    let stessa = ix.voci[i as usize].padre == ix.voci[v[0] as usize].padre;
                    let copia = nome_da_copia(std::str::from_utf8(ix.minuscolo(i)).unwrap_or(""));
                    let liv = if p.starts_with(&dl) || stessa && copia { Livello::Verde } else { Livello::Giallo };
                    let mut q = proposta(ix, i, 1, Categoria::Doppioni, liv, format!("Identical to {tieni}"));
                    q.tieni = Some(tieni.clone());
                    out.push(q);
                }
            }
            out
        })
        .collect()
}

/// Indici delle proposte da selezionare: solo verdi, solo dell'utente, le più grandi
/// per prime, fino all'obiettivo (None = più possibile).
pub fn preseleziona(p: &[Proposta], io: &str, obiettivo: Option<u64>, anche_gialli: bool) -> Vec<bool> {
    let mut s = vec![false; p.len()];
    let mut tot = 0;
    for liv in [Livello::Verde, Livello::Giallo] {
        if liv == Livello::Giallo && !anche_gialli {
            break;
        }
        for (k, x) in p.iter().enumerate() {
            if obiettivo.is_some_and(|o| tot >= o) {
                return s;
            }
            if x.livello == liv && x.utente.eq_ignore_ascii_case(io) {
                s[k] = true;
                tot += x.peso;
            }
        }
    }
    s
}

#[cfg(test)]
mod prove {
    use super::nome_programma as n;
    #[test]
    fn nomi_segreti() {
        for s in ["ledger recovery phrase.txt", "backup-codes.txt", "github_recovery_codes.txt", "recoverykey.txt", "codici di recupero google.pdf", "frase-di-recupero.txt", "chiave privata.txt", "id_rsa", "bitlocker 1.txt"] {
            assert!(super::segreto(s), "{s}");
        }
        for s in ["backup foto.zip", "backup codice sorgente.zip", "recovery.img", "privato.jpg", "seeds.txt", "ricetta.docx"] {
            assert!(!super::segreto(s), "{s}");
        }
    }
    #[test]
    fn nomi_dei_programmi() {
        assert_eq!(n("GitHubDesktopSetup-x64"), "githubdesktop");
        assert_eq!(n("GitHub Desktop"), "githubdesktop");
        assert_eq!(n("Twinkle.Tray.v1.17.2"), n("Twinkle Tray 1.17.2"));
        assert_eq!(n("msys2-x86_64-20261120"), "msys2");
        assert_eq!(n("TegraRcmGUI_v2.6_Installer"), "tegrarcmgui");
        // nomi fatti solo di parole generiche non dicono nulla
        assert_eq!(n("setup-x64"), "");
        assert_ne!(n("Vault"), n("Vault Manager"));
    }
}
