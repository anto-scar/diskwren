//! Legge l'elenco dei file di un archivio (.zip, .7z, .rar) e controlla se è già stato
//! estratto. Sola lettura: qui non si estrae nulla.
//!
//! Nel dubbio (archivio rovinato, diviso in più parti, con l'elenco cifrato, nomi in una
//! codifica non dichiarata) risponde di no: l'archivio semplicemente non viene proposto.
use crate::sistema::{self, reale};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Estensioni degli archivi che si sanno leggere.
pub const ESTENSIONI: &[&str] = &["zip", "7z", "rar"];
/// Un elenco più grande di così non è di un archivio normale.
const ELENCO_MAX: u64 = 64 << 20;

pub struct VoceArchivio {
    /// Percorso dentro l'archivio, con `\`.
    pub nome: String,
    pub size: u64,
    pub crc: u32,
}

/// Percorso relativo semplice: niente "..", dischi o parti vuote che portino altrove.
fn semplice(n: &str) -> bool {
    n.split('\\').all(|x| !x.is_empty() && x != "." && x != ".." && !x.contains([':', '*', '?', '"', '<', '>', '|', '\0']))
}

/// Come `elenco`, da un file già aperto o dalla memoria.
pub fn leggi<R: Read + Seek>(f: &mut R, lungo: u64) -> Option<Vec<VoceArchivio>> {
    let mut firma = [0u8; 8];
    f.read_exact(&mut firma).ok()?;
    // conta ciò che il file è, non come si chiama
    let v = if firma.starts_with(b"7z\xBC\xAF\x27\x1C") {
        settezip(f)
    } else if firma == *b"Rar!\x1A\x07\x01\x00" {
        rar5(f, lungo)
    } else if firma.starts_with(b"Rar!\x1A\x07\x00") {
        rar4(f, lungo)
    } else {
        zip(f, lungo)
    }?;
    (!v.is_empty() && v.iter().all(|x| semplice(&x.nome))).then_some(v)
}
/// File contenuti in un archivio (le cartelle non contano). None = non leggibile con certezza.
pub fn elenco(archivio: &str) -> Option<Vec<VoceArchivio>> {
    let mut f = File::open(reale(archivio)).ok()?;
    let m = f.metadata().ok()?;
    if sistema::solo_nel_cloud(&m) {
        return None; // leggerlo lo scaricherebbe
    }
    leggi(&mut f, m.len())
}

fn u16a(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32a(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn crc(b: &[u8]) -> u32 {
    let mut c = Crc::default();
    c.aggiungi(b);
    c.valore()
}

/// .7z: l'elenco è quasi sempre compresso, lo apre la libreria. I file non si estraggono.
fn settezip<R: Read + Seek>(f: &mut R) -> Option<Vec<VoceArchivio>> {
    f.seek(SeekFrom::Start(0)).ok()?;
    // un archivio costruito male non deve chiudere l'app né riempire la memoria
    let a = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sevenz_rust2::Archive::read_with_memory_limit(f, &sevenz_rust2::Password::empty(), 256 << 10))).ok()?.ok()?;
    let mut out = vec![];
    for x in &a.files {
        if x.is_directory {
            continue;
        }
        // senza CRC non si potrebbe confrontare; un file vuoto non ne ha bisogno
        if x.is_anti_item || x.has_stream && !x.has_crc {
            return None;
        }
        let (size, crc) = if x.has_stream { (x.size, u32::try_from(x.crc).ok()?) } else { (0, 0) };
        out.push(VoceArchivio { nome: x.name.replace('/', "\\"), size, crc });
    }
    Some(out)
}

/// Numero di lunghezza variabile dei RAR 5: 7 bit per byte, il bit alto dice se continua.
fn vint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for k in 0..10 {
        let x = *b.get(*p)?;
        *p += 1;
        v |= ((x & 0x7F) as u64).checked_shl(7 * k)?;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}
/// .rar dalla versione 5: blocchi in fila, ognuno con il CRC della propria intestazione.
fn rar5<R: Read + Seek>(f: &mut R, lungo: u64) -> Option<Vec<VoceArchivio>> {
    let (mut out, mut pos, mut letti) = (vec![], 8u64, 0u64);
    loop {
        // CRC (4 byte), poi la lunghezza dell'intestazione (al massimo 3)
        let mut t = vec![0; (lungo.checked_sub(pos)?).min(7) as usize];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut t).ok()?;
        let mut p = 4;
        let n = vint(&t, &mut p)?;
        let testa = p as u64 + n;
        letti += testa;
        if n == 0 || n > 2 << 20 || letti > ELENCO_MAX || pos + testa > lungo {
            return None;
        }
        let mut b = vec![0; testa as usize];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut b).ok()?;
        if crc(&b[4..]) != u32a(&b, 0)? {
            return None;
        }
        let (tipo, flag) = (vint(&b, &mut p)?, vint(&b, &mut p)?);
        let extra = if flag & 1 != 0 { vint(&b, &mut p)? } else { 0 };
        let dati = if flag & 2 != 0 { vint(&b, &mut p)? } else { 0 };
        match tipo {
            1 if vint(&b, &mut p)? & 1 != 0 => return None, // diviso in più parti
            1 => {}
            2 | 3 => {
                let ff = vint(&b, &mut p)?;
                let size = vint(&b, &mut p)?;
                vint(&b, &mut p)?; // attributi
                p += if ff & 2 != 0 { 4 } else { 0 }; // data
                let c = if ff & 4 != 0 {
                    p += 4;
                    Some(u32a(&b, p - 4)?)
                } else {
                    None
                };
                vint(&b, &mut p)?; // compressione
                vint(&b, &mut p)?; // sistema
                let ln = usize::try_from(vint(&b, &mut p)?).ok()?;
                let nome = std::str::from_utf8(b.get(p..p.checked_add(ln)?)?).ok()?;
                p += ln;
                if tipo == 3 {
                    // dati nascosti accanto a un file: nella cartella non si vedrebbero
                    if nome == "STM" {
                        return None;
                    }
                } else if ff & 1 == 0 {
                    // a cavallo di più parti, di lunghezza ignota
                    if flag & 0x18 != 0 || ff & 8 != 0 {
                        return None;
                    }
                    let mut e = b.len().checked_sub(usize::try_from(extra).ok()?)?;
                    if e < p {
                        return None;
                    }
                    while e < b.len() {
                        let lx = usize::try_from(vint(&b, &mut e)?).ok()?;
                        let fine = e.checked_add(lx)?;
                        // 1 = cifrato, 4 = vecchia versione di un file, 5 = collegamento
                        if [1, 4, 5].contains(&vint(&b, &mut e)?) || fine > b.len() {
                            return None;
                        }
                        e = fine;
                    }
                    // senza CRC32 (opzione BLAKE2) non si può confrontare
                    out.push(VoceArchivio { nome: nome.replace('/', "\\"), size, crc: c? });
                }
            }
            4 => return None, // elenco cifrato
            5 => return Some(out),
            _ => {}
        }
        pos = pos.checked_add(testa)?.checked_add(dati)?;
    }
}
/// .rar fino alla versione 4.
fn rar4<R: Read + Seek>(f: &mut R, lungo: u64) -> Option<Vec<VoceArchivio>> {
    let (mut out, mut pos, mut letti) = (vec![], 7u64, 0u64);
    // senza il blocco finale l'archivio potrebbe essere stato troncato: non ci si fida
    loop {
        let mut t = [0; 7];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut t).ok()?;
        let (tipo, flag, n) = (t[2], u16a(&t, 3)?, u16a(&t, 5)? as usize);
        letti += n as u64;
        if n < 7 || letti > ELENCO_MAX {
            return None;
        }
        let mut b = vec![0; n];
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut b).ok()?;
        if crc(&b[2..]) as u16 != u16a(&b, 0)? {
            return None;
        }
        let mut dati = if flag & 0x8000 != 0 || [0x74, 0x7A].contains(&tipo) { u32a(&b, 7)? as u64 } else { 0 };
        match tipo {
            0x73 if flag & 0x81 != 0 => return None, // diviso in più parti, o elenco cifrato
            0x74 | 0x7A => {
                let (mut size, mut p) = (u32a(&b, 11)? as u64, 32);
                if flag & 0x100 != 0 {
                    dati |= (u32a(&b, 32)? as u64) << 32;
                    size |= (u32a(&b, 36)? as u64) << 32;
                    p = 40;
                }
                let nome = b.get(p..p + u16a(&b, 26)? as usize)?;
                if tipo == 0x7A {
                    if nome.starts_with(b"STM") {
                        return None;
                    }
                } else if flag & 0xE0 != 0xE0 {
                    // a cavallo di più parti, cifrato, o vecchia versione di un file
                    if flag & 0x807 != 0 {
                        return None;
                    }
                    // con caratteri particolari il nome è scritto due volte; qui basta l'ASCII
                    let nome = nome.split(|c| *c == 0).next()?;
                    if !nome.is_ascii() {
                        return None;
                    }
                    out.push(VoceArchivio { nome: std::str::from_utf8(nome).ok()?.replace('/', "\\"), size, crc: u32a(&b, 16)? });
                }
            }
            0x7B => return Some(out),
            _ => {}
        }
        pos = pos.checked_add(n as u64)?.checked_add(dati)?;
        if pos > lungo {
            return None;
        }
    }
}

fn zip<R: Read + Seek>(f: &mut R, lungo: u64) -> Option<Vec<VoceArchivio>> {
    // l'indice finale sta in fondo, seguito al massimo da 64 KB di commento
    let n = lungo.min(65_557);
    let mut coda = vec![0; n as usize];
    f.seek(SeekFrom::Start(lungo - n)).ok()?;
    f.read_exact(&mut coda).ok()?;
    let k = (0..coda.len().saturating_sub(21)).rev().find(|&k| coda[k..].starts_with(b"PK\x05\x06"))?;
    let (quante, dim, inizio) = (u16a(&coda, k + 10)?, u32a(&coda, k + 12)?, u32a(&coda, k + 16)?);
    if quante == u16::MAX || dim as u64 > ELENCO_MAX || inizio == u32::MAX || inizio as u64 + dim as u64 > lungo {
        return None;
    }
    let mut b = vec![0; dim as usize];
    f.seek(SeekFrom::Start(inizio as u64)).ok()?;
    f.read_exact(&mut b).ok()?;
    let (mut out, mut p) = (vec![], 0);
    for _ in 0..quante {
        if !b.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (crc, size) = (u32a(&b, p + 16)?, u32a(&b, p + 24)?);
        let (ln, lx, lc) = (u16a(&b, p + 28)? as usize, u16a(&b, p + 30)? as usize, u16a(&b, p + 32)? as usize);
        let nome = b.get(p + 46..p + 46 + ln)?;
        // il bit 11 dice che il nome è in UTF-8; altrimenti ci si fida solo dell'ASCII
        if size == u32::MAX || u16a(&b, p + 8)? & 0x800 == 0 && !nome.is_ascii() {
            return None;
        }
        let nome = std::str::from_utf8(nome).ok()?.replace('/', "\\");
        if !nome.ends_with('\\') {
            out.push(VoceArchivio { nome, size: size as u64, crc });
        }
        p += 46 + ln + lx + lc;
    }
    Some(out)
}

/// Cartella unica che contiene tutto l'archivio, se c'è.
pub fn cima(v: &[VoceArchivio]) -> Option<&str> {
    let c = v.first()?.nome.split_once('\\')?.0;
    v.iter().all(|x| x.nome.split_once('\\').is_some_and(|y| y.0.eq_ignore_ascii_case(c))).then_some(c)
}

/// Ogni file dell'archivio si trova in `cartella`, secondo `c_e(percorso, voce)`?
/// Si può estrarre dentro la cartella, oppure la cartella è quella contenuta nell'archivio.
pub fn estratto(v: &[VoceArchivio], cartella: &str, c_e: impl Fn(&str, &VoceArchivio) -> bool) -> bool {
    let tutti = |base: &str| v.iter().all(|x| c_e(&format!("{base}\\{}", x.nome), x));
    let Some((sopra, nome)) = cartella.rsplit_once('\\') else { return false };
    !v.is_empty() && (tutti(cartella) || cima(v).is_some_and(|c| c.eq_ignore_ascii_case(nome)) && tutti(sopra))
}

/// Controllo definitivo, subito prima di eliminare l'archivio: rilegge ogni file estratto e ne
/// confronta dimensione e CRC32 con quelli scritti nell'archivio.
pub fn stesso_contenuto(archivio: &str, cartella: &str) -> bool {
    elenco(archivio).is_some_and(|v| estratto(&v, cartella, |p, x| uguale(p, x)))
}
fn uguale(p: &str, x: &VoceArchivio) -> bool {
    let p = reale(p);
    let Ok(m) = std::fs::symlink_metadata(&p) else { return false };
    if !m.is_file() || m.len() != x.size || sistema::solo_nel_cloud(&m) {
        return false;
    }
    let Ok(mut f) = File::open(&p) else { return false };
    let (mut b, mut c) = (vec![0u8; 1 << 20], Crc::default());
    loop {
        match f.read(&mut b) {
            Ok(0) => return c.valore() == x.crc,
            Ok(n) => c.aggiungi(&b[..n]),
            Err(_) => return false,
        }
    }
}

const TAVOLA: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};
/// CRC32, quello di zip, 7z e rar.
pub struct Crc(u32);
impl Default for Crc {
    fn default() -> Self {
        Crc(!0)
    }
}
impl Crc {
    pub fn aggiungi(&mut self, b: &[u8]) {
        for x in b {
            self.0 = TAVOLA[((self.0 ^ *x as u32) & 0xFF) as usize] ^ (self.0 >> 8);
        }
    }
    pub fn valore(&self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod prove {
    use super::*;
    #[test]
    fn crc_noto() {
        let mut c = Crc::default();
        c.aggiungi(b"1234");
        c.aggiungi(b"56789");
        assert_eq!(c.valore(), 0xCBF4_3926);
    }
    #[test]
    fn nomi_pericolosi() {
        for n in ["..\\x", "a\\..\\b", "C:\\x", "\\x", "a\\\\b", ""] {
            assert!(!semplice(n), "{n}");
        }
        assert!(semplice("a\\b è.txt"));
    }
}
