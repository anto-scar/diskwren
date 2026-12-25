//! L'unico punto del programma che sposta o elimina file.
//!
//! Tutto passa dal Cestino di Windows e ogni operazione è scritta in un registro,
//! prima di cominciare e alla fine. "Annulla" rimette i file dov'erano; "Svuota"
//! elimina per sempre solo ciò che è stato messo nel Cestino da qui.
//!
//! Anche il riordino passa da qui (`riordina`): sposta senza mai sovrascrivere, con lo
//! stesso registro e lo stesso "Annulla".
use crate::archivio::stesso_contenuto;
use crate::gruppi::Luoghi;
use crate::libera::{Avanza, Categoria, GIORNO, Proposta, identici, utente, vietato};
use crate::ricerca::adesso;
use crate::riordino::Spostamento;
use crate::sistema::{self, reale};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

#[derive(Clone, PartialEq, Debug)]
pub enum Stato {
    InAttesa,
    NelCestino,
    Ripristinato,
    Svuotato,
    /// Riordino: ora si trova in `destinazione`.
    Spostato,
    Saltato(String),
}
impl Stato {
    fn testo(&self) -> String {
        match self {
            Stato::InAttesa => "in attesa".into(),
            Stato::NelCestino => "nel cestino".into(),
            Stato::Ripristinato => "ripristinato".into(),
            Stato::Svuotato => "svuotato".into(),
            Stato::Spostato => "spostato".into(),
            Stato::Saltato(m) => format!("saltato: {m}"),
        }
    }
    fn da(t: &str) -> Stato {
        match t {
            "nel cestino" => Stato::NelCestino,
            "ripristinato" => Stato::Ripristinato,
            "svuotato" => Stato::Svuotato,
            "spostato" => Stato::Spostato,
            "in attesa" => Stato::InAttesa,
            t => Stato::Saltato(t.trim_start_matches("saltato: ").into()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Voce {
    pub percorso: String,
    pub utente: String,
    pub peso: u64,
    pub motivo: String,
    pub stato: Stato,
    /// File $R del Cestino, dove si trova ora il contenuto.
    pub nel_cestino: Option<String>,
    /// Riordino: percorso completo dopo lo spostamento.
    pub destinazione: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Operazione {
    pub file: PathBuf,
    pub quando: u64,
    pub voci: Vec<Voce>,
    /// È un riordino, non un'operazione di "Libera spazio".
    pub riordino: bool,
    /// Cartelle create dal riordino: "Annulla" le toglie, se sono rimaste vuote.
    pub create: Vec<String>,
}

impl Operazione {
    pub fn peso(&self, s: Stato) -> u64 {
        self.voci.iter().filter(|v| v.stato == s).map(|v| v.peso).sum()
    }
    pub fn quante(&self, s: Stato) -> usize {
        self.voci.iter().filter(|v| v.stato == s).count()
    }
    pub fn saltate(&self) -> impl Iterator<Item = (&Voce, &str)> {
        self.voci.iter().filter_map(|v| if let Stato::Saltato(m) = &v.stato { Some((v, m.as_str())) } else { None })
    }
    fn salva(&self) -> io::Result<()> {
        let v: Vec<Value> = self
            .voci
            .iter()
            .map(|v| json!({"percorso": v.percorso, "utente": v.utente, "peso": v.peso, "motivo": v.motivo, "stato": v.stato.testo(), "nel_cestino": v.nel_cestino, "destinazione": v.destinazione}))
            .collect();
        fs::create_dir_all(self.file.parent().unwrap())?;
        let tmp = self.file.with_extension("nuovo");
        fs::write(&tmp, serde_json::to_string_pretty(&json!({"quando": self.quando, "riordino": self.riordino, "create": self.create, "voci": v}))?)?;
        fs::rename(tmp, &self.file)
    }
    fn carica(f: &Path) -> Option<Self> {
        let v: Value = serde_json::from_str(&fs::read_to_string(f).ok()?).ok()?;
        let s = |x: &Value| x.as_str().unwrap_or("").to_string();
        Some(Operazione {
            file: f.into(),
            quando: v["quando"].as_u64()?,
            voci: v["voci"]
                .as_array()?
                .iter()
                .map(|x| Voce {
                    percorso: s(&x["percorso"]),
                    utente: s(&x["utente"]),
                    peso: x["peso"].as_u64().unwrap_or(0),
                    motivo: s(&x["motivo"]),
                    stato: Stato::da(x["stato"].as_str().unwrap_or("")),
                    nel_cestino: x["nel_cestino"].as_str().map(String::from),
                    destinazione: x["destinazione"].as_str().map(String::from),
                })
                .collect(),
            riordino: v["riordino"].as_bool().unwrap_or(false),
            create: v["create"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect(),
        })
    }
}

fn cartella_registro() -> PathBuf {
    sistema::file_impostazioni().with_file_name("registro")
}

/// Operazioni di "Libera spazio", dalla più recente.
pub fn storico() -> Vec<Operazione> {
    leggi_registro(false)
}
/// Riordini passati, dal più recente.
pub fn storico_riordini() -> Vec<Operazione> {
    leggi_registro(true)
}
fn leggi_registro(riordini: bool) -> Vec<Operazione> {
    let mut v: Vec<Operazione> = fs::read_dir(cartella_registro())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Operazione::carica(&e.path()))
        .filter(|o| o.riordino == riordini)
        .collect();
    v.sort_by_key(|o| std::cmp::Reverse(o.quando));
    v
}

#[cfg(windows)]
fn dati(m: &fs::Metadata) -> (u64, bool) {
    use std::os::windows::fs::MetadataExt;
    (m.last_write_time(), m.file_attributes() & 0x400 != 0)
}
#[cfg(not(windows))]
fn dati(m: &fs::Metadata) -> (u64, bool) {
    use std::os::unix::fs::MetadataExt;
    ((m.mtime() as u64 + 11_644_473_600) * 10_000_000, m.file_type().is_symlink())
}
#[cfg(windows)]
fn creato(m: &fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    m.creation_time()
}
#[cfg(not(windows))]
fn creato(_: &fs::Metadata) -> u64 {
    0
}

/// (numero di file, data più recente) di ciò che c'è ora sul disco.
fn rileggi(p: &Path) -> io::Result<(u64, u64)> {
    let m = fs::symlink_metadata(p)?;
    let (t, rimando) = dati(&m);
    let mut r = (0, t.max(creato(&m)));
    if rimando {
        return Err(io::Error::other("contains a link"));
    }
    if m.is_dir() {
        for e in fs::read_dir(p)? {
            let (n, t) = rileggi(&e?.path())?;
            r = (r.0 + n, r.1.max(t));
        }
    } else {
        r.0 = 1;
    }
    Ok(r)
}

/// Nessuna cartella del percorso deve essere un collegamento verso un altro posto.
fn senza_collegamenti(percorso: &str) -> Result<(), String> {
    let mut parti = percorso.split('\\');
    let mut cur = parti.next().unwrap_or("").to_string();
    for x in parti {
        cur = format!("{cur}\\{x}");
        let m = fs::symlink_metadata(reale(&cur)).map_err(|_| "no longer exists".to_string())?;
        if dati(&m).1 {
            return Err("goes through a link to another folder".into());
        }
    }
    Ok(())
}

/// Tutto è ancora come durante l'analisi? Err = perché non si procede.
fn ricontrolla(p: &Proposta, l: &Luoghi, protette: &[String]) -> Result<(), String> {
    if let Some(m) = vietato(&p.percorso, p.cat, l, protette) {
        return Err(m);
    }
    senza_collegamenti(&p.percorso)?;
    let m = fs::symlink_metadata(reale(&p.percorso)).map_err(|_| "no longer exists".to_string())?;
    if m.is_dir() != p.dir {
        return Err("changed after the scan".into());
    }
    if !p.dir && (m.len() != p.size || dati(&m).0 != p.mtime) {
        return Err("changed after the scan".into());
    }
    if p.cat == Categoria::Temporanei || p.cat == Categoria::Scelti && p.dir {
        let (n, t) = rileggi(&reale(&p.percorso)).map_err(|e| e.to_string())?;
        if n != p.file {
            return Err("changed after the scan".into());
        }
        if p.cat == Categoria::Temporanei && t + 7 * GIORNO > adesso() {
            return Err("was used recently".into());
        }
    }
    if p.cat == Categoria::Doppioni {
        let t = p.tieni.as_deref().ok_or("the copy to keep is missing")?;
        if t.eq_ignore_ascii_case(&p.percorso) || !identici(&p.percorso, t) {
            return Err("the copy to keep is no longer identical".into());
        }
    }
    if p.cat == Categoria::Estratti {
        let t = p.tieni.as_deref().ok_or("the extracted folder is missing")?;
        if vietato(t, Categoria::Scelti, l, &[]).is_some() || senza_collegamenti(t).is_err() || !stesso_contenuto(&p.percorso, t) {
            return Err("the extracted folder no longer has the same files".into());
        }
    }
    Ok(())
}

/// Voce del Cestino letta dal suo file $I.
struct Info {
    originale: String,
    quando: u64,
    r: PathBuf,
}
fn leggi_info(f: &Path) -> Option<Info> {
    let n = f.file_name()?.to_str()?.to_string();
    let coda = n.strip_prefix("$I").or(n.strip_prefix("$i"))?;
    let b = fs::read(f).ok()?;
    let u = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
    let t = match u(0)? {
        1 => b.get(24..)?,
        2 => {
            let k = u32::from_le_bytes(b.get(24..28)?.try_into().ok()?) as usize;
            b.get(28..28 + k * 2)?
        }
        _ => return None,
    };
    let w: Vec<u16> = t.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(Info { originale: String::from_utf16(&w).ok()?, quando: u(16)?, r: f.with_file_name(format!("$R{coda}")) })
}
/// Voci del Cestino di un disco, dalla data indicata: percorso originale -> $R.
fn cerca_nel_cestino(disco: &str, dal: u64) -> HashMap<String, PathBuf> {
    let mut m: HashMap<String, (u64, PathBuf)> = HashMap::new();
    for u in fs::read_dir(reale(&format!("{disco}\\$Recycle.Bin"))).into_iter().flatten().flatten() {
        for f in fs::read_dir(u.path()).into_iter().flatten().flatten() {
            if !f.file_name().to_string_lossy().to_lowercase().starts_with("$i") {
                continue;
            }
            if let Some(i) = leggi_info(&f.path()).filter(|i| i.quando >= dal && i.r.exists()) {
                let k = i.originale.to_lowercase();
                if m.get(&k).is_none_or(|x| x.0 < i.quando) {
                    m.insert(k, (i.quando, i.r));
                }
            }
        }
    }
    m.into_iter().map(|(k, v)| (k, v.1)).collect()
}

/// Elimina per sempre un file o una cartella, senza Cestino. Usato solo quando
/// l'utente sceglie l'eliminazione definitiva; passa comunque per `ricontrolla`.
fn elimina_diretto(percorso: &str) -> Result<(), String> {
    let p = reale(percorso);
    match fs::symlink_metadata(&p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(&p).map_err(|e| e.to_string()),
        Ok(_) => fs::remove_file(&p).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Prova dell'eliminazione diretta: crea due file, ne elimina uno e verifica che
/// l'altro resti. Se non torna, "Libera spazio" non tocca nulla.
pub fn autoprova_diretta(cartella: &str) -> Result<(), String> {
    let base = format!("{cartella}\\DiskWren prova {}", adesso());
    let via = format!("{base}\\via.txt");
    let resta = format!("{base}\\resta.txt");
    fs::create_dir_all(reale(&base)).map_err(|e| format!("deletion test: {e}"))?;
    fs::write(reale(&via), b"x").and(fs::write(reale(&resta), b"y")).map_err(|e| format!("deletion test: {e}"))?;
    let giro = || -> Result<(), String> {
        elimina_diretto(&via)?;
        if fs::symlink_metadata(reale(&via)).is_ok() {
            return Err("the file was not deleted".into());
        }
        if fs::symlink_metadata(reale(&resta)).is_err() {
            return Err("the wrong file was deleted".into());
        }
        Ok(())
    };
    let r = giro();
    let _ = fs::remove_dir_all(reale(&base));
    r.map_err(|m| format!("The deletion test failed ({m}). Stopped to be safe: none of your files were touched."))
}

/// Sposta nel Cestino ciò che supera ancora tutti i controlli.
pub fn sposta(prop: &[Proposta], l: &Luoghi, protette: &[String], senza_cestino: bool, av: &Avanza) -> io::Result<Operazione> {
    let quando = adesso();
    let mut op = Operazione {
        file: cartella_registro().join(format!("{quando}.json")),
        quando,
        voci: prop
            .iter()
            .map(|p| Voce { percorso: p.percorso.clone(), utente: p.utente.clone(), peso: p.peso, motivo: p.motivo.clone(), stato: Stato::InAttesa, nel_cestino: None, destinazione: None })
            .collect(),
        riordino: false,
        create: vec![],
    };
    op.salva()?; // senza registro non si comincia
    av.totale.store(prop.len() as u64, Ordering::Relaxed);
    let _com = sistema::Com::avvia();
    let scelti: Vec<String> = prop.iter().map(|p| p.percorso.to_lowercase()).collect();
    for (p, v) in prop.iter().zip(&mut op.voci) {
        // mai eliminare una copia se nella stessa operazione se ne va anche quella da tenere
        if let Some(t) = p.tieni.as_ref().map(|t| t.to_lowercase()) {
            // per un archivio la copia è una cartella: non deve sparire nemmeno un suo pezzo
            if scelti.iter().any(|s| t == *s || t.starts_with(&format!("{s}\\")) || s.starts_with(&format!("{t}\\"))) {
                v.stato = Stato::Saltato("the copy to keep is among the files to delete".into());
                av.fatti.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        v.stato = if av.stop.load(Ordering::Relaxed) {
            Stato::Saltato("stopped by you".into())
        } else if senza_cestino {
            // eliminazione definitiva: nessun passaggio dal Cestino, nessun annullamento
            match ricontrolla(p, l, protette).and_then(|_| elimina_diretto(&p.percorso)) {
                Err(m) => Stato::Saltato(m),
                Ok(()) => Stato::Svuotato,
            }
        } else {
            match ricontrolla(p, l, protette).and_then(|_| sistema::cestina(&p.percorso)) {
                Err(m) => Stato::Saltato(m),
                Ok(()) if fs::symlink_metadata(reale(&p.percorso)).is_ok() && !p.dir => Stato::Saltato("Windows did not move it".into()),
                Ok(()) => Stato::NelCestino,
            }
        };
        av.fatti.fetch_add(1, Ordering::Relaxed);
    }
    let mut dischi: Vec<String> = if senza_cestino { vec![] } else { prop.iter().filter_map(|p| p.percorso.get(..2)).map(|d| d.to_uppercase()).collect() };
    dischi.sort();
    dischi.dedup();
    for d in dischi {
        // 2 secondi di margine: Windows arrotonda l'ora
        let t = cerca_nel_cestino(&d, quando.saturating_sub(20_000_000));
        for v in op.voci.iter_mut().filter(|v| v.stato == Stato::NelCestino) {
            if let Some(r) = t.get(&v.percorso.to_lowercase()) {
                v.nel_cestino = Some(r.to_string_lossy().into_owned());
            }
        }
    }
    op.salva()?;
    Ok(op)
}

/// Il percorso è davvero un $R dentro il Cestino?
fn e_nel_cestino(r: &Path) -> bool {
    let s = r.to_string_lossy().replace('/', "\\").to_lowercase();
    let c: Vec<&str> = s.split('\\').collect();
    let n = c.len();
    n >= 4 && c[n - 3] == "$recycle.bin" && c[n - 2].starts_with("s-1-") && c[n - 1].starts_with("$r") && c[n - 1].len() > 2 && !c.contains(&"..") && fs::symlink_metadata(r).is_ok_and(|m| !dati(&m).1)
}
fn file_info(r: &Path) -> PathBuf {
    let n = r.file_name().unwrap_or_default().to_string_lossy().into_owned();
    r.with_file_name(format!("$I{}", &n[2..]))
}

fn ripristina(percorso: &str, r: &Path) -> Result<(), String> {
    if !e_nel_cestino(r) {
        return Err("is no longer in the Recycle Bin".into());
    }
    let d = reale(percorso);
    if fs::symlink_metadata(&d).is_ok() {
        return Err("something new is already in its place: it stays in the Recycle Bin".into());
    }
    if let Some(p) = d.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::rename(r, &d).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(file_info(r));
    Ok(())
}

/// Rimette al loro posto i file di un'operazione. Restituisce ciò che non è stato possibile.
pub fn annulla(op: &mut Operazione) -> Vec<String> {
    let mut err = vec![];
    if op.riordino {
        riporta(op, &mut err);
    }
    for v in op.voci.iter_mut().filter(|v| v.stato == Stato::NelCestino) {
        let Some(r) = &v.nel_cestino else {
            err.push(format!("{}: restore it from the Windows Recycle Bin", v.percorso));
            continue;
        };
        match ripristina(&v.percorso, Path::new(r)) {
            Ok(()) => {
                v.stato = Stato::Ripristinato;
                v.nel_cestino = None;
            }
            Err(e) => err.push(format!("{}: {e}", v.percorso)),
        }
    }
    if let Err(e) = op.salva() {
        err.push(format!("Log not updated: {e}"));
    }
    err
}

/// Elimina per sempre dal Cestino solo i file di questa operazione.
pub fn svuota(op: &mut Operazione) -> Vec<String> {
    let mut err = vec![];
    for v in op.voci.iter_mut().filter(|v| v.stato == Stato::NelCestino) {
        let Some(r) = v.nel_cestino.clone() else { continue };
        let r = Path::new(&r);
        // il $I deve ancora dire che quel contenuto è proprio il nostro
        let nostro = leggi_info(&file_info(r)).is_some_and(|i| i.originale.eq_ignore_ascii_case(&v.percorso));
        if !nostro || !e_nel_cestino(r) {
            err.push(format!("{}: is no longer in the Recycle Bin", v.percorso));
            continue;
        }
        let e = match fs::symlink_metadata(r) {
            Ok(m) if m.is_dir() => fs::remove_dir_all(r),
            _ => fs::remove_file(r),
        };
        match e {
            Ok(()) => {
                let _ = fs::remove_file(file_info(r));
                v.stato = Stato::Svuotato;
                v.nel_cestino = None;
            }
            Err(e) => err.push(format!("{}: {e}", v.percorso)),
        }
    }
    if let Err(e) = op.salva() {
        err.push(format!("Log not updated: {e}"));
    }
    err
}

/// Prova l'intero giro su due file creati apposta: Cestino, ritrovamento, ripristino.
/// Se qualcosa non torna, "Libera spazio" non tocca nessun file vero.
pub fn autoprova(cartella: &str) -> Result<(), String> {
    let base = format!("{cartella}\\DiskWren prova {}", adesso());
    let voci = [format!("{base}\\file, di prova & è.txt"), format!("{base}\\cartella")];
    let testo = b"DiskWren: file di prova";
    let _com = sistema::Com::avvia();
    let dal = adesso().saturating_sub(20_000_000);
    let giro = || -> Result<(), String> {
        let e = |x: io::Error| x.to_string();
        fs::create_dir_all(reale(&voci[1])).map_err(e)?;
        fs::write(reale(&voci[0]), testo).map_err(e)?;
        fs::write(reale(&format!("{}\\dentro.txt", voci[1])), testo).map_err(e)?;
        for v in &voci {
            sistema::cestina(v)?;
            if fs::symlink_metadata(reale(v)).is_ok() {
                return Err("Windows did not move the test file".into());
            }
        }
        let t = cerca_nel_cestino(&cartella[..2], dal);
        for v in &voci {
            let r = t.get(&v.to_lowercase()).ok_or("the test file is not in the Recycle Bin")?;
            ripristina(v, r)?;
        }
        for v in [voci[0].clone(), format!("{}\\dentro.txt", voci[1])] {
            if fs::read(reale(&v)).ok().as_deref() != Some(testo) {
                return Err("the test file did not come back the same".into());
            }
        }
        Ok(())
    };
    let r = giro();
    // pulizia dei soli file creati qui sopra
    let _ = fs::remove_file(reale(&voci[0]));
    let _ = fs::remove_file(reale(&format!("{}\\dentro.txt", voci[1])));
    let _ = fs::remove_dir(reale(&voci[1]));
    let _ = fs::remove_dir(reale(&base));
    r.map_err(|m| format!("The Recycle Bin test failed ({m}). Stopped to be safe: none of your files were touched."))
}

/// Il riordino si può ancora fare così come è stato mostrato? Err = perché no.
fn ricontrolla_spostamento(s: &Spostamento, l: &Luoghi, protette: &[String]) -> Result<(), String> {
    for p in [&s.percorso, &s.destinazione] {
        if let Some(m) = vietato(p, Categoria::Scelti, l, protette) {
            return Err(m);
        }
    }
    let (a, b) = (s.percorso.to_lowercase(), s.destinazione.to_lowercase());
    if a == b || b.starts_with(&format!("{a}\\")) {
        return Err("it would end up inside itself".into());
    }
    // l'estensione e il nome non cambiano mai: rinominare è un'altra cosa
    if a.rsplit('\\').next() != b.rsplit('\\').next() {
        return Err("its name would change".into());
    }
    if a[..2] != b[..2] || utente(&s.percorso) != utente(&s.destinazione) {
        return Err("it would end up on another drive or among another user's files".into());
    }
    senza_collegamenti(&s.percorso)?;
    let m = fs::symlink_metadata(reale(&s.percorso)).map_err(|_| "no longer exists".to_string())?;
    if m.is_dir() != s.dir || !s.dir && (m.len() != s.size || dati(&m).0 != s.mtime) {
        return Err("changed after the scan".into());
    }
    if s.dir && rileggi(&reale(&s.percorso)).map_err(|e| e.to_string())? != (s.file, s.mtime) {
        return Err("changed after the scan".into());
    }
    if sistema::solo_nel_cloud(&m) {
        return Err("is only in the cloud".into());
    }
    if !s.dir && sistema::in_uso(&s.percorso) {
        return Err("is open in a program".into());
    }
    Ok(())
}

/// Crea le cartelle che mancano fino a `cartella` e aggiunge a `create` solo quelle nuove.
fn crea_cartelle(cartella: &str, create: &mut Vec<String>) -> Result<(), String> {
    let mut parti = cartella.split('\\');
    let mut cur = parti.next().unwrap_or("").to_string();
    for x in parti {
        cur = format!("{cur}\\{x}");
        match fs::symlink_metadata(reale(&cur)) {
            Ok(m) if dati(&m).1 => return Err("the destination goes through a link to another folder".into()),
            Ok(m) if !m.is_dir() => return Err(format!("{cur} is a file, not a folder")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(reale(&cur)).map_err(|e| format!("could not create {cur}: {e}"))?;
                create.push(cur.clone());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}
/// Toglie le cartelle create dal riordino. `remove_dir` rifiuta da sola quelle non vuote.
fn togli_create(create: &mut Vec<String>) {
    let mut resta = vec![];
    while let Some(c) = create.pop() {
        if fs::remove_dir(reale(&c)).is_err() && fs::symlink_metadata(reale(&c)).is_ok() {
            resta.push(c);
        }
    }
    resta.reverse();
    *create = resta;
}

fn cartella_di(p: &str) -> &str {
    p.rsplit_once('\\').map_or("", |x| x.0)
}

/// Esegue un riordino già confermato. Ogni spostamento viene scritto nel registro prima
/// di passare al successivo, così si può annullare anche dopo un'interruzione.
pub fn riordina(sp: &[Spostamento], l: &Luoghi, protette: &[String], av: &Avanza) -> io::Result<Operazione> {
    let quando = adesso();
    let mut op = Operazione {
        file: cartella_registro().join(format!("{quando}-riordino.json")),
        quando,
        voci: sp
            .iter()
            .map(|s| Voce {
                percorso: s.percorso.clone(),
                utente: utente(&s.percorso),
                peso: s.size,
                motivo: s.motivo.clone(),
                stato: Stato::InAttesa,
                nel_cestino: None,
                destinazione: Some(s.destinazione.clone()),
            })
            .collect(),
        riordino: true,
        create: vec![],
    };
    op.salva()?; // senza registro non si comincia
    av.totale.store(sp.len() as u64, Ordering::Relaxed);
    let mut fermo = None;
    for (k, s) in sp.iter().enumerate() {
        if av.stop.load(Ordering::Relaxed) {
            fermo.get_or_insert("stopped by you".to_string());
        }
        let r = match &fermo {
            Some(m) => Err(m.clone()),
            None => ricontrolla_spostamento(s, l, protette)
                .and_then(|_| crea_cartelle(cartella_di(&s.destinazione), &mut op.create))
                .and_then(|_| sistema::sposta_file(&s.percorso, &s.destinazione)),
        };
        let mosso = r.is_ok();
        op.voci[k].stato = match r {
            Ok(()) => Stato::Spostato,
            Err(m) => Stato::Saltato(m),
        };
        if mosso {
            if let Err(e) = op.salva() {
                // senza registro non si potrebbe annullare: si torna indietro e ci si ferma
                let m = format!("could not write the log ({e})");
                if sistema::sposta_file(&s.destinazione, &s.percorso).is_ok() {
                    op.voci[k].stato = Stato::Saltato(m.clone());
                }
                fermo = Some(m);
            }
        }
        av.fatti.fetch_add(1, Ordering::Relaxed);
    }
    // una cartella creata per un file che poi non si è potuto spostare non serve
    togli_create(&mut op.create);
    op.salva()?;
    Ok(op)
}

/// Riporta al loro posto i file di un riordino, dall'ultimo al primo.
fn riporta(op: &mut Operazione, err: &mut Vec<String>) {
    for v in op.voci.iter_mut().rev() {
        let Some(d) = v.destinazione.clone() else { continue };
        // "in attesa" con il file già di là = interruzione subito dopo lo spostamento
        let interrotto = v.stato == Stato::InAttesa && fs::symlink_metadata(reale(&d)).is_ok() && fs::symlink_metadata(reale(&v.percorso)).is_err();
        if v.stato != Stato::Spostato && !interrotto {
            continue;
        }
        // il registro è un file qualunque: se qualcuno l'ha cambiato, "Annulla" non deve
        // poter toccare Windows o i programmi, tanto più come amministratore
        let r = [&d, &v.percorso]
            .into_iter()
            .find_map(|p| vietato(p, Categoria::Scelti, &Luoghi::default(), &[]))
            .map_or(Ok(()), Err)
            .and_then(|_| senza_collegamenti(&d))
            .and_then(|_| crea_cartelle(cartella_di(&v.percorso), &mut vec![]))
            .and_then(|_| sistema::sposta_file(&d, &v.percorso));
        match r {
            Ok(()) => v.stato = Stato::Ripristinato,
            Err(e) => err.push(format!("{d}: {e}")),
        }
    }
    togli_create(&mut op.create);
}

/// Prova lo spostamento su file creati apposta: andata, rifiuto di sovrascrivere, ritorno.
/// Se qualcosa non torna, il riordino non tocca nessun file vero.
pub fn autoprova_spostamento(cartella: &str) -> Result<(), String> {
    let base = format!("{cartella}\\DiskWren prova {}", adesso());
    let (da, a) = (format!("{base}\\file, di prova & è.txt"), format!("{base}\\nuova\\dentro\\file, di prova & è.txt"));
    let testo = b"DiskWren: file di prova";
    let mut create = vec![];
    let mut giro = || -> Result<(), String> {
        let uguale = |p: &str, t: &[u8]| fs::read(reale(p)).ok().as_deref() == Some(t);
        crea_cartelle(&base, &mut create)?;
        fs::write(reale(&da), testo).map_err(|e| e.to_string())?;
        crea_cartelle(cartella_di(&a), &mut create)?;
        sistema::sposta_file(&da, &a)?;
        if !uguale(&a, testo) || fs::symlink_metadata(reale(&da)).is_ok() {
            return Err("the test file did not arrive the same".into());
        }
        // un file già presente non deve essere sovrascritto
        fs::write(reale(&da), b"altro").map_err(|e| e.to_string())?;
        if sistema::sposta_file(&a, &da).is_ok() || !uguale(&da, b"altro") || !uguale(&a, testo) {
            return Err("an existing file could have been overwritten".into());
        }
        fs::remove_file(reale(&da)).map_err(|e| e.to_string())?;
        sistema::sposta_file(&a, &da)?;
        if !uguale(&da, testo) {
            return Err("the test file did not come back the same".into());
        }
        Ok(())
    };
    let r = giro();
    // pulizia dei soli file creati qui sopra
    let _ = fs::remove_file(reale(&da));
    let _ = fs::remove_file(reale(&a));
    togli_create(&mut create);
    r.map_err(|m| format!("The move test failed ({m}). Stopped to be safe: none of your files were touched."))
}
