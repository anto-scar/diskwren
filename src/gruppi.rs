//! Quanto pesano gli insiemi di cose. Ogni file conta in un solo gruppo.
//!
//! Prima si raccolgono le "assegnazioni" (questa cartella = questo gioco), poi si
//! scende l'albero una volta sola: un file eredita l'assegnazione della cartella
//! che lo contiene. Quando due si sovrappongono vince quella con priorità più alta:
//! gruppi tuoi > giochi > modelli AI > app e sistema > progetti > tipo di file.
use crate::indice::*;
use crate::ricerca::estensione;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Gruppo {
    Tuoi,
    Giochi,
    App,
    Progetti,
    Media,
    Documenti,
    ModelliAi,
    ImmaginiDisco,
    AltriUtenti,
    Sistema,
    Altro,
}
impl Gruppo {
    pub const TUTTI: [Gruppo; 11] = [
        Gruppo::Tuoi,
        Gruppo::Giochi,
        Gruppo::App,
        Gruppo::Progetti,
        Gruppo::Media,
        Gruppo::Documenti,
        Gruppo::ModelliAi,
        Gruppo::ImmaginiDisco,
        Gruppo::AltriUtenti,
        Gruppo::Sistema,
        Gruppo::Altro,
    ];
    pub fn titolo(self) -> &'static str {
        match self {
            Gruppo::Tuoi => "Your groups",
            Gruppo::Giochi => "Games",
            Gruppo::App => "Apps",
            Gruppo::Progetti => "Projects",
            Gruppo::Media => "Photos, videos, music",
            Gruppo::Documenti => "Documents",
            Gruppo::ModelliAi => "AI models",
            Gruppo::ImmaginiDisco => "Virtual machines and disk images",
            Gruppo::AltriUtenti => "Other users of this PC",
            Gruppo::Sistema => "Windows and system",
            Gruppo::Altro => "Other",
        }
    }
    fn priorita(self) -> u8 {
        match self {
            Gruppo::Tuoi => 6,
            Gruppo::Giochi => 5,
            Gruppo::ModelliAi => 4,
            Gruppo::App | Gruppo::Sistema | Gruppo::AltriUtenti => 3,
            Gruppo::Progetti => 2,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parte {
    Programma = 0,
    Dati = 1,
    Cache = 2,
}

#[derive(Clone)]
pub struct Elemento {
    pub gruppo: Gruppo,
    pub nome: String,
    pub parti: [u64; 3],
    pub file: u64,
    /// Riconosciuto solo dal nome della cartella: può essere sbagliato.
    pub incerto: bool,
    /// Cartella principale, da aprire con un doppio clic.
    pub cartella: Option<u32>,
}
impl Elemento {
    pub fn peso(&self) -> u64 {
        self.parti.iter().sum()
    }
}

#[derive(Clone, Copy, Default)]
struct Asseg {
    el: u32, // 0 = nessuna, altrimenti indice elemento + 1
    parte: u8,
}

pub struct Raccolta<'a> {
    pub ix: &'a Indice,
    pub elementi: Vec<Elemento>,
    chiavi: HashMap<(Gruppo, String), u32>,
    asseg: HashMap<u32, Asseg>,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

impl<'a> Raccolta<'a> {
    pub fn nuova(ix: &'a Indice) -> Self {
        Raccolta { ix, elementi: vec![], chiavi: HashMap::new(), asseg: HashMap::new() }
    }
    pub fn elemento(&mut self, g: Gruppo, nome: &str, incerto: bool) -> u32 {
        let nome = nome.trim();
        let mut k = norm(nome);
        if k.is_empty() {
            k = nome.to_lowercase();
        }
        *self.chiavi.entry((g, k)).or_insert_with(|| {
            self.elementi.push(Elemento { gruppo: g, nome: nome.into(), parti: [0; 3], file: 0, incerto, cartella: None });
            self.elementi.len() as u32 - 1
        })
    }
    fn gruppo_di(&self, a: Asseg) -> Option<Gruppo> {
        (a.el != 0).then(|| self.elementi[a.el as usize - 1].gruppo)
    }
    pub fn assegna(&mut self, voce: u32, el: u32, parte: Parte) {
        let nuovo = self.elementi[el as usize].gruppo.priorita();
        if let Some(v) = self.asseg.get(&voce) {
            if self.gruppo_di(*v).is_some_and(|g| g.priorita() >= nuovo) {
                return; // la prima assegnazione, più affidabile, resta
            }
        }
        self.asseg.insert(voce, Asseg { el: el + 1, parte: parte as u8 });
        let peso = |c: Option<u32>| c.map_or(0, |c| self.ix.voci[c as usize].alloc);
        if parte == Parte::Programma && peso(Some(voce)) >= peso(self.elementi[el as usize].cartella) || self.elementi[el as usize].cartella.is_none() {
            self.elementi[el as usize].cartella = Some(voce);
        }
    }
    pub fn assegna_percorso(&mut self, p: &str, el: u32, parte: Parte) -> bool {
        match self.ix.trova(p) {
            Some(v) => {
                self.assegna(v, el, parte);
                true
            }
            None => false,
        }
    }
    fn assegnata(&self, v: u32) -> bool {
        self.asseg.contains_key(&v)
    }
    /// La voce o una cartella che la contiene appartiene già a un gioco?
    fn dentro_gioco(&self, mut v: u32) -> bool {
        while v != NESSUNO {
            if self.asseg.get(&v).and_then(|a| self.gruppo_di(*a)) == Some(Gruppo::Giochi) {
                return true;
            }
            v = self.ix.voci[v as usize].padre;
        }
        false
    }
}

/// Cartelle di Windows che servono al riconoscimento.
#[derive(Clone, Default, Debug)]
pub struct Luoghi {
    pub casa: String,
    pub roaming: String,
    pub local: String,
    pub programdata: String,
    pub pf: String,
    pub pf86: String,
    pub windows: String,
}

/// Un programma preso dall'elenco "App installate" di Windows.
#[derive(Clone, Default, Debug)]
pub struct Installato {
    pub nome: String,
    pub cartella: String,
}

/// Ciò che è stato letto dal registro e dai file dei launcher.
#[derive(Clone, Default, Debug)]
pub struct Fonti {
    pub luoghi: Luoghi,
    pub installati: Vec<Installato>,
    /// Tutti i nomi dei programmi installati, anche quando non si sa in che cartella sono.
    pub nomi_installati: Vec<String>,
    /// (nome, cartella)
    pub giochi: Vec<(String, String)>,
    /// Cartelle "steamapps" delle librerie, con i giochi: (steamapps, appid, nome, installdir)
    pub steam: Vec<(String, String, String, String)>,
    pub steam_radice: Option<String>,
    /// Gruppi creati dall'utente: (nome gruppo, percorso)
    pub tuoi: Vec<(String, String)>,
}

/// Legge le coppie "chiave" "valore" dei file di Steam (.vdf e .acf).
pub fn vdf(t: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for r in t.lines() {
        let mut p = vec![];
        let (mut cur, mut dentro) = (String::new(), false);
        let mut it = r.trim().chars();
        while let Some(c) = it.next() {
            match c {
                '"' if dentro => {
                    p.push(std::mem::take(&mut cur));
                    dentro = false;
                }
                '"' => dentro = true,
                '\\' if dentro => cur.extend(it.next()),
                c if dentro => cur.push(c),
                _ => {}
            }
        }
        if p.len() == 2 {
            let v = p.pop().unwrap();
            out.push((p.pop().unwrap().to_lowercase(), v));
        }
    }
    out
}

const CACHE: &[&str] = &[
    "cache", "caches", "cache2", "gpucache", "code cache", "cacheddata", "cachedextensionvsixs", "dawncache", "dawngraphitecache",
    "dawnwebgpucache", "grshadercache", "shadercache", "shader cache", "cachestorage", "component_crx_cache", "webcache",
    "inetcache", "tempstate", "temp", "crashpad", "crashdumps",
];
const RIGENERABILI: &[&str] =
    &["target", "node_modules", "build", "__pycache__", ".gradle", ".venv", "venv", "dist", ".next", ".pytest_cache", ".mypy_cache"];
const SEGNI_PROGETTO: &[&str] = &[
    ".git", "cargo.toml", "package.json", "pyproject.toml", "cmakelists.txt", "build.gradle", "build.gradle.kts", "settings.gradle",
    "settings.gradle.kts", "pom.xml", "platformio.ini", "application.fam", "go.mod", "makefile",
];

pub(crate) fn per_tipo(est: &[u8]) -> (Gruppo, &'static str) {
    let Ok(e) = std::str::from_utf8(est) else { return (Gruppo::Altro, "") };
    match e {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "heif" | "avif" | "tif" | "tiff" | "raw" | "cr2" | "cr3" | "nef"
        | "arw" | "dng" | "psd" | "svg" | "xcf" | "kra" => (Gruppo::Media, "Images"),
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "flv" | "mpg" | "mpeg" | "m2ts" | "3gp" => (Gruppo::Media, "Videos"),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "wma" | "opus" | "aiff" | "mid" => (Gruppo::Media, "Music and audio"),
        "pdf" => (Gruppo::Documenti, "PDF"),
        "doc" | "docx" | "odt" | "rtf" | "pages" => (Gruppo::Documenti, "Word and similar"),
        "xls" | "xlsx" | "xlsm" | "ods" | "csv" => (Gruppo::Documenti, "Spreadsheets"),
        "ppt" | "pptx" | "odp" => (Gruppo::Documenti, "Presentations"),
        "txt" | "md" | "log" => (Gruppo::Documenti, "Text files"),
        "epub" | "mobi" | "azw3" | "cbz" | "cbr" => (Gruppo::Documenti, "Books and comics"),
        "gguf" | "ggml" | "safetensors" | "ckpt" | "pth" | "onnx" => (Gruppo::ModelliAi, "Loose models"),
        "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "vmem" => (Gruppo::ImmaginiDisco, "Virtual disks"),
        "iso" | "img" | "wim" | "esd" | "dmg" => (Gruppo::ImmaginiDisco, "Disk images (ISO, IMG...)"),
        "nsp" | "xci" | "nsz" | "xcz" | "3ds" | "cia" | "cci" | "nds" | "gba" | "gbc" | "gb" | "nes" | "sfc" | "smc" | "n64" | "z64"
        | "wbfs" | "rvz" | "gcm" | "wad" | "cso" | "chd" | "pbp" => (Gruppo::Giochi, "Console game files"),
        _ => (Gruppo::Altro, ""),
    }
}

fn unisci(a: &str, b: &str) -> String {
    format!("{}\\{}", a.trim_end_matches('\\'), b)
}

/// Cartelle troppo generiche per appartenere a un solo programma.
fn generica(ix: &Indice, l: &Luoghi, v: u32) -> bool {
    if ix.voci[v as usize].padre == NESSUNO {
        return true;
    }
    [&l.casa, &l.roaming, &l.local, &l.programdata, &l.pf, &l.pf86, &l.windows].iter().any(|p| {
        // la cartella stessa o una che la contiene
        let mut x = ix.trova(p);
        while let Some(i) = x {
            if i == v {
                return true;
            }
            x = Some(ix.voci[i as usize].padre).filter(|p| *p != NESSUNO);
        }
        false
    }) || ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"].iter().any(|n| ix.trova(&unisci(&l.casa, n)) == Some(v))
        || ix.trova(&unisci(&l.local, "Programs")) == Some(v)
        || ix.trova(&unisci(&l.windows, "System32")) == Some(v)
}

pub fn calcola(ix: &Indice, f: &Fonti) -> Vec<Elemento> {
    use Gruppo::*;
    use Parte::*;
    let l = &f.luoghi;
    let mut r = Raccolta::nuova(ix);
    let dirs = |v: u32| ix.figli(v).iter().copied().filter(|&c| ix.voci[c as usize].dir()).collect::<Vec<_>>();

    // 1. gruppi dell'utente
    for (g, p) in &f.tuoi {
        let e = r.elemento(Tuoi, g, false);
        r.assegna_percorso(p, e, Programma);
    }

    // 2. giochi
    for (apps, id, nome, dir) in &f.steam {
        let e = r.elemento(Giochi, nome, false);
        r.assegna_percorso(&unisci(apps, &format!("common\\{dir}")), e, Programma);
        r.assegna_percorso(&unisci(apps, &format!("workshop\\content\\{id}")), e, Dati);
        r.assegna_percorso(&unisci(apps, &format!("shadercache\\{id}")), e, Cache);
        r.assegna_percorso(&unisci(apps, &format!("downloading\\{id}")), e, Cache);
        if let Some(u) = f.steam_radice.as_ref().and_then(|s| ix.trova(&unisci(s, "userdata"))) {
            for utente in dirs(u) {
                if let Some(d) = dirs(utente).into_iter().find(|d| ix.nome(*d) == id) {
                    r.assegna(d, e, Dati);
                }
            }
        }
    }
    for (nome, p) in &f.giochi {
        if let Some(v) = ix.trova(p).filter(|v| !generica(ix, l, *v)) {
            let e = r.elemento(Giochi, nome, false);
            r.assegna(v, e, Programma);
        }
    }
    // cartelle di giochi senza elenco: vale il nome della sottocartella
    for d in &ix.dischi {
        for c in ["XboxGames", "Riot Games", "GOG Games", "Epic Games", "Games", "Games", "SteamLibrary\\steamapps\\common"] {
            let Some(v) = ix.trova(&unisci(&d.nome, c)) else { continue };
            for g in dirs(v) {
                if !r.assegnata(g) {
                    let e = r.elemento(Giochi, ix.nome(g), true);
                    r.assegna(g, e, Programma);
                }
            }
        }
    }
    // giochi rimasti in una libreria di Steam senza più il loro file di elenco
    let mut librerie: Vec<&String> = f.steam.iter().map(|s| &s.0).collect();
    librerie.dedup();
    for apps in librerie {
        let Some(v) = ix.trova(&unisci(apps, "common")) else { continue };
        for g in dirs(v) {
            if !r.assegnata(g) {
                // cartelle di servizio di Steam, non giochi
                let servizio = ["steamcontrollerconfigs", "steamworksshared", "steamlinuxruntime"].contains(&norm(ix.nome(g)).as_str());
                let e = if servizio { r.elemento(App, "Steam", true) } else { r.elemento(Giochi, ix.nome(g), true) };
                r.assegna(g, e, Programma);
            }
        }
    }
    for base in [&l.pf, &l.pf86] {
        for c in ["Epic Games", "Steam\\steamapps\\common", "EA Games", "Ubisoft\\Ubisoft Game Launcher\\games", "GOG Galaxy\\Games"] {
            let Some(v) = ix.trova(&unisci(base, c)) else { continue };
            for g in dirs(v) {
                if !r.assegnata(g) && !["launcher", "directxredist"].contains(&norm(ix.nome(g)).as_str()) {
                    let e = r.elemento(Giochi, ix.nome(g), true);
                    r.assegna(g, e, Programma);
                }
            }
        }
    }
    let mine = [
        unisci(&l.roaming, ".minecraft"),
        unisci(&l.roaming, "PrismLauncher"),
        unisci(&l.roaming, "ModrinthApp"),
        unisci(&l.roaming, "com.modrinth.theseus"),
        unisci(&l.roaming, ".technic"),
        unisci(&l.roaming, "ATLauncher"),
        unisci(&l.casa, "curseforge\\minecraft"),
        unisci(&l.casa, "Documents\\curseforge\\minecraft"),
    ];
    for p in &mine {
        let Some(v) = ix.trova(p) else { continue };
        let e = r.elemento(Giochi, "Minecraft", false);
        r.assegna(v, e, Programma);
        // salvataggi, mod e pacchetti, anche dentro le singole istanze
        let mut pila = vec![(v, 0)];
        while let Some((x, liv)) = pila.pop() {
            for c in dirs(x) {
                let n = ix.nome(c).to_lowercase();
                if ["saves", "mods", "resourcepacks", "shaderpacks", "screenshots", "config", "backups"].contains(&n.as_str()) {
                    r.assegna(c, e, Dati);
                } else if liv < 3 && ["instances", "profiles", "minecraft", ".minecraft"].contains(&n.as_str()) || liv > 0 && liv < 3 {
                    pila.push((c, liv + 1));
                }
            }
        }
    }

    // 3. modelli AI
    for (nome, base, sotto) in [
        ("LM Studio", &l.casa, ".lmstudio\\models"),
        ("LM Studio", &l.casa, ".cache\\lm-studio\\models"),
        ("Hugging Face", &l.casa, ".cache\\huggingface"),
        ("Ollama", &l.casa, ".ollama\\models"),
    ] {
        if let Some(v) = ix.trova(&unisci(base, sotto)) {
            let e = r.elemento(ModelliAi, nome, false);
            r.assegna(v, e, Programma);
        }
    }

    // 4. Windows
    let win = r.elemento(Sistema, "Windows", false);
    r.assegna_percorso(&l.windows, win, Programma);
    r.assegna_percorso(&unisci(&l.windows, "Temp"), win, Cache);
    r.assegna_percorso(&unisci(&l.windows, "SoftwareDistribution\\Download"), win, Cache);
    for d in &ix.dischi {
        for (nome, file) in [
            ("Previous Windows", "Windows.old"),
            ("Recycle Bin", "$Recycle.Bin"),
            ("Virtual memory and hibernation", "pagefile.sys"),
            ("Virtual memory and hibernation", "hiberfil.sys"),
            ("Virtual memory and hibernation", "swapfile.sys"),
            ("Restore points and indexing", "System Volume Information"),
            ("Windows recovery and updates", "Recovery"),
            ("Windows recovery and updates", "$WinREAgent"),
            ("Windows recovery and updates", "$Windows.~BT"),
            ("Windows recovery and updates", "$Windows.~WS"),
            ("Windows recovery and updates", "$SysReset"),
            ("Windows logs", "PerfLogs"),
        ] {
            if let Some(v) = ix.trova(&unisci(&d.nome, file)) {
                let e = r.elemento(Sistema, nome, false);
                r.assegna(v, e, Programma);
            }
        }
        for &c in ix.figli(d.radice) {
            if ix.voci[c as usize].flag & F_NTFS != 0 {
                let e = r.elemento(Sistema, "Internal drive structure (NTFS)", false);
                r.assegna(c, e, Programma);
            }
        }
    }
    for p in [unisci(&l.local, "Microsoft"), unisci(&l.roaming, "Microsoft"), unisci(&l.programdata, "Microsoft")] {
        r.assegna_percorso(&p, win, Dati);
    }
    for n in ["Common Files", "Windows Defender", "Windows NT", "Windows Mail", "Windows Media Player", "Windows Photo Viewer",
        "Windows Security", "WindowsPowerShell", "Internet Explorer", "ModifiableWindowsApps", "Windows Defender Advanced Threat Protection", "Windows Sidebar"]
    {
        for b in [&l.pf, &l.pf86] {
            r.assegna_percorso(&unisci(b, n), win, Programma);
        }
    }
    let tmp = r.elemento(Sistema, "Temporary files", false);
    r.assegna_percorso(&unisci(&l.local, "Temp"), tmp, Cache);
    let pc = r.elemento(Sistema, "Installers kept by Windows", false);
    r.assegna_percorso(&unisci(&l.programdata, "Package Cache"), pc, Cache);

    // le cartelle personali degli altri utenti restano separate
    for d in &ix.dischi {
        let Some(u) = ix.trova(&unisci(&d.nome, "Users")) else { continue };
        for c in dirs(u) {
            let p = ix.percorso(c);
            let n = crate::libera::utente(&p);
            if n != crate::libera::CONDIVISI && !l.casa.is_empty() && !p.eq_ignore_ascii_case(&l.casa) && ix.voci[c as usize].flag & F_RIMANDO == 0 {
                let e = r.elemento(AltriUtenti, &n, false);
                r.assegna(c, e, Programma);
            }
        }
    }

    // 5. app
    for a in &f.installati {
        let Some(v) = ix.trova(&a.cartella) else { continue };
        if !ix.voci[v as usize].dir() || generica(ix, l, v) || r.assegnata(v) || r.dentro_gioco(v) {
            continue;
        }
        let e = r.elemento(App, &a.nome, false);
        r.assegna(v, e, Programma);
    }
    let gia = |r: &Raccolta, v: u32| -> bool {
        // già presa, o contiene direttamente (fino a 2 livelli) qualcosa di già riconosciuto
        r.assegnata(v) || dirs(v).iter().any(|c| r.assegnata(*c) || dirs(*c).iter().any(|d| r.assegnata(*d)))
    };
    let da_nome = |r: &mut Raccolta, base: &str| {
        let Some(b) = ix.trova(base) else { return };
        for c in dirs(b) {
            if !gia(r, c) {
                let e = r.elemento(App, ix.nome(c), true);
                r.assegna(c, e, Programma);
            } else if !r.assegnata(c) {
                // cartella del produttore: ciò che resta va sotto il suo nome
                for d in dirs(c) {
                    if !gia(r, d) {
                        let e = r.elemento(App, &format!("{} {}", ix.nome(c), ix.nome(d)), true);
                        r.assegna(d, e, Programma);
                    }
                }
            }
        }
    };
    // app dello Store: Editore.Nome_versione_x64__codice
    let mut store: HashMap<String, u32> = HashMap::new();
    if let Some(b) = ix.trova(&unisci(&l.pf, "WindowsApps")) {
        for c in dirs(b) {
            let n = ix.nome(c);
            let pacchetto = n.split('_').next().unwrap_or(n).to_lowercase();
            let e = *store.entry(pacchetto).or_insert_with(|| {
                let breve = n.split('_').next().unwrap_or(n);
                let breve = breve.split_once('.').map_or(breve, |x| x.1);
                r.elemento(App, breve, true)
            });
            r.assegna(c, e, Programma);
        }
    }
    let wa = ix.trova(&unisci(&l.pf, "WindowsApps"));
    if let Some(v) = wa {
        let e = r.elemento(App, "Store apps (shared parts)", false);
        r.assegna(v, e, Programma);
    }
    if let Some(b) = ix.trova(&unisci(&l.local, "Packages")) {
        for c in dirs(b) {
            let n = ix.nome(c);
            let k = n.split('_').next().unwrap_or(n);
            let e = match store.get(&k.to_lowercase()) {
                Some(e) => *e,
                None => {
                    let breve = k.split_once('.').map_or(k, |x| x.1);
                    r.elemento(App, breve, true)
                }
            };
            r.assegna(c, e, Dati);
        }
    }
    for b in [&l.pf, &l.pf86, &unisci(&l.local, "Programs")] {
        da_nome(&mut r, b);
    }

    // 6. dati di giochi e app nelle cartelle dell'utente, abbinati per nome
    let mut nomi: HashMap<String, u32> = HashMap::new();
    for (i, e) in r.elementi.iter().enumerate() {
        if matches!(e.gruppo, Giochi | App) {
            nomi.entry(norm(&e.nome)).or_insert(i as u32);
            if let Some(c) = e.cartella {
                nomi.entry(norm(ix.nome(c))).or_insert(i as u32);
            }
        }
    }
    let locallow = l.local.trim_end_matches("Local").to_string() + "LocalLow";
    for (base, giochi) in [
        (l.local.clone(), false),
        (l.roaming.clone(), false),
        (locallow, false),
        (l.programdata.clone(), false),
        (unisci(&l.casa, "Documents\\My Games"), true),
        (unisci(&l.casa, "Saved Games"), true),
    ] {
        let Some(b) = ix.trova(&base) else { continue };
        for c in dirs(b) {
            let n = norm(ix.nome(c));
            if r.assegnata(c) || ["packages", "programs"].contains(&n.as_str()) && !giochi {
                continue;
            }
            if let Some(&e) = nomi.get(&n) {
                r.assegna(c, e, Dati);
                continue;
            }
            for d in dirs(c) {
                if let Some(&e) = nomi.get(&norm(ix.nome(d))).filter(|_| !r.assegnata(d)) {
                    r.assegna(d, e, Dati);
                }
            }
            let e = if giochi { r.elemento(Giochi, "Saves of other games", false) } else { r.elemento(App, ix.nome(c), true) };
            r.assegna(c, e, Dati);
        }
    }
    // cartelle nascoste nella cartella personale (.vscode, .gradle...): dati di strumenti
    if let Some(b) = ix.trova(&l.casa) {
        for c in dirs(b) {
            let n = ix.nome(c).trim_start_matches('.').to_string();
            if ix.nome(c).starts_with('.') && !n.is_empty() && !r.assegnata(c) && ix.trova(&format!("{}\\.git", ix.percorso(c))).is_none() {
                let e = match nomi.get(&norm(&n)) {
                    Some(e) => *e,
                    None => r.elemento(App, &n, true),
                };
                r.assegna(c, e, Dati);
            }
        }
    }

    distribuisci(ix, l, r)
}

/// Scende l'albero una volta e somma ogni file nel suo elemento.
fn distribuisci(ix: &Indice, l: &Luoghi, mut r: Raccolta) -> Vec<Elemento> {
    let mut st: Vec<Asseg> = vec![Asseg::default(); ix.voci.len()];
    let mut tipi: HashMap<&'static str, u32> = HashMap::new();
    for &i in &ix.ordine {
        let v = &ix.voci[i as usize];
        let mut a = if v.padre == NESSUNO { Asseg::default() } else { st[v.padre as usize] };
        let pr = r.gruppo_di(a).map_or(0, |g| g.priorita());
        if let Some(&mia) = r.asseg.get(&i) {
            if r.gruppo_di(mia).map_or(0, |g| g.priorita()) >= pr {
                a = mia;
            }
        }
        if v.dir() {
            if a.el == 0 && !generica_veloce(ix, i) && e_progetto(ix, i) && !generica(ix, l, i) {
                let e = r.elemento(Gruppo::Progetti, ix.nome(i), false);
                r.assegna(i, e, Parte::Programma);
                a = Asseg { el: e + 1, parte: Parte::Programma as u8 };
            } else if a.el != 0 && a.parte != Parte::Cache as u8 {
                let g = r.gruppo_di(a).unwrap();
                let n = std::str::from_utf8(ix.minuscolo(i)).unwrap_or("");
                let cache = match g {
                    Gruppo::Progetti => RIGENERABILI.contains(&n),
                    Gruppo::App | Gruppo::Giochi => a.parte == Parte::Dati as u8 && CACHE.contains(&n),
                    _ => false,
                };
                if cache {
                    a.parte = Parte::Cache as u8;
                }
            }
            st[i as usize] = a;
            continue;
        }
        let (el, parte) = if a.el != 0 {
            (a.el - 1, a.parte as usize)
        } else {
            let (g, n) = per_tipo(estensione(ix.minuscolo(i)));
            let e = if g == Gruppo::Altro {
                // si raggruppa per cartella, al massimo quattro livelli sotto il disco
                let mut catena = vec![];
                let mut x = v.padre;
                while x != NESSUNO {
                    catena.push(x);
                    x = ix.voci[x as usize].padre;
                }
                catena.reverse();
                let c = catena[(catena.len() - 1).min(4)];
                // riuso il campo dell'assegnazione della cartella per non ricalcolare il percorso
                match r.asseg.get(&c).filter(|a| r.gruppo_di(**a) == Some(Gruppo::Altro)) {
                    Some(a) => a.el - 1,
                    None => {
                        r.elementi.push(Elemento {
                            gruppo: Gruppo::Altro,
                            nome: ix.percorso(c),
                            parti: [0; 3],
                            file: 0,
                            incerto: false,
                            cartella: Some(c),
                        });
                        let e = r.elementi.len() as u32 - 1;
                        r.asseg.insert(c, Asseg { el: e + 1, parte: 0 });
                        e
                    }
                }
            } else {
                *tipi.entry(n).or_insert_with(|| r.elemento(g, n, false))
            };
            (e, 0)
        };
        let e = &mut r.elementi[el as usize];
        e.parti[parte] += v.alloc;
        e.file += 1;
    }
    let mut out: Vec<Elemento> = r.elementi.into_iter().filter(|e| e.peso() > 0).collect();
    out.sort_by_key(|e| (e.gruppo, std::cmp::Reverse(e.peso())));
    out
}

fn generica_veloce(ix: &Indice, i: u32) -> bool {
    ix.voci[i as usize].padre == NESSUNO
}

pub fn e_progetto(ix: &Indice, i: u32) -> bool {
    let f = ix.figli(i);
    SEGNI_PROGETTO.iter().any(|s| {
        let k = f.partition_point(|&c| ix.minuscolo(c) < s.as_bytes());
        f.get(k).is_some_and(|&c| ix.minuscolo(c) == s.as_bytes())
    }) || f.iter().any(|&c| !ix.voci[c as usize].dir() && matches!(estensione(ix.minuscolo(c)), b"sln" | b"vcxproj" | b"csproj" | b"slnx"))
}

#[cfg(test)]
mod prove {
    use super::*;
    #[test]
    fn legge_vdf() {
        let t = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(vdf(t), vec![("path".to_string(), "D:\\SteamLibrary".to_string())]);
    }
}
