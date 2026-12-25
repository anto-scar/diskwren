//! Indice in memoria di tutti i file e le cartelle dei dischi scelti.
use crate::mft::{LeggiA, Mft};
use rayon::prelude::*;
use std::path::Path;

pub const NESSUNO: u32 = u32::MAX;
pub const F_DIR: u8 = 1;
/// Altro nome dello stesso file (hard link): lo spazio è già contato sul primo.
pub const F_LINK: u8 = 2;
/// File interni di NTFS ($MFT, $LogFile...): contano nel peso ma non nella ricerca.
pub const F_NTFS: u8 = 4;
/// Non raggiungibile dalla radice: escluso da tutto.
pub const F_ORFANO: u8 = 8;
/// Collegamento a un'altra cartella (junction o link simbolico).
pub const F_RIMANDO: u8 = 16;
/// Il file ha anche altri nomi (hard link): eliminarne uno non libera spazio.
pub const F_PIU_NOMI: u8 = 32;

#[derive(Clone, Copy)]
pub struct Voce {
    /// Dimensione; per le cartelle è la somma del contenuto.
    pub size: u64,
    /// Spazio occupato davvero sul disco; per le cartelle è la somma.
    pub alloc: u64,
    /// Data di modifica in formato FILETIME (100 ns dal 1601).
    pub mtime: u64,
    /// Data di creazione, stesso formato.
    pub ctime: u64,
    pub nome: u32,
    pub min: u32,
    pub padre: u32,
    pub len: u16,
    pub disco: u8,
    pub flag: u8,
}

impl Voce {
    pub fn dir(&self) -> bool {
        self.flag & F_DIR != 0
    }
}

pub struct Disco {
    /// "C:" su Windows, un percorso qualsiasi nelle prove.
    pub nome: String,
    pub radice: u32,
    pub usato: u64,
    pub totale: u64,
    pub metodo: Metodo,
    pub scartati: u64,
    pub negate: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Metodo {
    Mft,
    Cartelle,
}

#[derive(Default)]
pub struct Indice {
    pub nomi: Vec<u8>,
    /// Nomi in minuscolo, separati da un byte 0: ci si cerca con una passata sola.
    pub minuscoli: Vec<u8>,
    pub voci: Vec<Voce>,
    pub dischi: Vec<Disco>,
    /// Posizione di ogni voce in ordine alfabetico e in ordine di percorso.
    pub rango_nome: Vec<u32>,
    pub rango_percorso: Vec<u32>,
    /// Voci in ordine di percorso (padre sempre prima dei figli).
    pub ordine: Vec<u32>,
    /// Figli di `i`: figli[primo[i]..primo[i+1]], in ordine alfabetico.
    figli: Vec<u32>,
    primo: Vec<u32>,
}

/// Voce appena letta da una cartella (scansione normale).
pub struct Letta {
    pub nome: String,
    pub dir: bool,
    pub rimando: bool,
    pub size: u64,
    pub alloc: u64,
    pub mtime: u64,
    pub ctime: u64,
}

impl Indice {
    pub fn nome(&self, i: u32) -> &str {
        let v = &self.voci[i as usize];
        std::str::from_utf8(&self.nomi[v.nome as usize..v.nome as usize + v.len as usize]).unwrap_or("?")
    }
    pub fn minuscolo(&self, i: u32) -> &[u8] {
        let a = self.voci[i as usize].min as usize;
        let b = self.voci.get(i as usize + 1).map_or(self.minuscoli.len(), |v| v.min as usize);
        &self.minuscoli[a..b - 1]
    }
    pub fn figli(&self, i: u32) -> &[u32] {
        &self.figli[self.primo[i as usize] as usize..self.primo[i as usize + 1] as usize]
    }
    /// Figlio con quel nome (in minuscolo).
    pub fn figlio(&self, i: u32, nome: &str) -> Option<u32> {
        let f = self.figli(i);
        let k = f.partition_point(|&c| self.minuscolo(c) < nome.as_bytes());
        f.get(k).copied().filter(|&c| self.minuscolo(c) == nome.as_bytes())
    }
    pub fn percorso(&self, i: u32) -> String {
        let mut parti = vec![];
        let mut x = i;
        while x != NESSUNO {
            parti.push(self.nome(x));
            x = self.voci[x as usize].padre;
        }
        parti.reverse();
        if parti.len() == 1 {
            return format!("{}\\", parti[0]);
        }
        parti.join("\\")
    }
    /// Percorso della cartella che contiene la voce.
    pub fn cartella(&self, i: u32) -> String {
        match self.voci[i as usize].padre {
            NESSUNO => String::new(),
            p => self.percorso(p),
        }
    }
    /// Percorso completo in minuscolo, in un buffer riutilizzabile.
    pub fn percorso_min(&self, i: u32, buf: &mut Vec<u8>, pila: &mut Vec<u32>) {
        buf.clear();
        pila.clear();
        let mut x = i;
        while x != NESSUNO {
            pila.push(x);
            x = self.voci[x as usize].padre;
        }
        for (k, x) in pila.iter().rev().enumerate() {
            if k > 0 {
                buf.push(b'\\');
            }
            buf.extend_from_slice(self.minuscolo(*x));
        }
    }
    /// Cerca una voce dal percorso ("C:\Users\..."), senza badare alle maiuscole.
    pub fn trova(&self, percorso: &str) -> Option<u32> {
        let p = percorso.trim().trim_matches('"').replace('/', "\\").to_lowercase();
        let d = self.dischi.iter().find(|d| {
            let n = d.nome.to_lowercase();
            p == n || p.strip_prefix(&n).is_some_and(|r| r.starts_with('\\'))
        })?;
        let mut x = d.radice;
        for parte in p[d.nome.to_lowercase().len()..].split('\\').filter(|s| !s.is_empty()) {
            x = self.figlio(x, parte)?;
        }
        Some(x)
    }

    fn aggiungi(&mut self, nome: &[u8], mut v: Voce) -> u32 {
        let i = self.voci.len() as u32;
        v.nome = self.nomi.len() as u32;
        v.min = self.minuscoli.len() as u32;
        v.len = nome.len() as u16;
        self.nomi.extend_from_slice(nome);
        if nome.is_ascii() {
            self.minuscoli.extend(nome.iter().map(|b| b.to_ascii_lowercase()));
        } else {
            let s = String::from_utf8_lossy(nome).to_lowercase();
            self.minuscoli.extend_from_slice(s.as_bytes());
        }
        self.minuscoli.push(0);
        self.voci.push(v);
        i
    }

    fn nuovo_disco(&mut self, nome: &str, metodo: Metodo) -> u8 {
        let d = self.dischi.len() as u8;
        let v = Voce { size: 0, alloc: 0, mtime: 0, ctime: 0, nome: 0, min: 0, padre: NESSUNO, len: 0, disco: d, flag: F_DIR };
        let radice = self.aggiungi(nome.as_bytes(), v);
        self.dischi.push(Disco { nome: nome.into(), radice, usato: 0, totale: 0, metodo, scartati: 0, negate: 0 });
        d
    }

    pub fn aggiungi_mft(&mut self, nome: &str, d: &dyn LeggiA, av: &(dyn Fn(u64, u64) + Sync)) -> std::io::Result<()> {
        let m: Mft = crate::mft::leggi(d, av)?;
        if !m.info.get(5).is_some_and(|i| i.in_uso && i.dir) {
            return Err(std::io::Error::other("root folder not found in the MFT"));
        }
        let disco = self.nuovo_disco(nome, Metodo::Mft);
        let radice = self.dischi[disco as usize].radice;
        self.dischi[disco as usize].scartati = m.scartati;
        let mut voce_di = vec![NESSUNO; m.info.len()];
        voce_di[5] = radice;
        let inizio = self.voci.len();
        let mut padri: Vec<u64> = vec![];
        for (testo, nomi) in &m.blocchi {
            for n in nomi {
                let Some(inf) = m.info.get(n.rec as usize) else { continue };
                if !inf.in_uso || n.rec == 5 {
                    continue;
                }
                let gia = voce_di[n.rec as usize] != NESSUNO;
                let mut flag = 0;
                if inf.dir {
                    flag |= F_DIR;
                }
                if gia {
                    self.voci[voce_di[n.rec as usize] as usize].flag |= F_PIU_NOMI;
                    flag |= F_LINK;
                }
                if inf.attrs & 0x400 != 0 && inf.dir {
                    flag |= F_RIMANDO;
                }
                if n.rec < 24 {
                    flag |= F_NTFS;
                }
                let v = Voce {
                    size: if inf.dir { 0 } else { inf.size },
                    alloc: if inf.dir || gia { 0 } else { inf.alloc },
                    mtime: inf.mtime,
                    ctime: inf.ctime,
                    nome: 0,
                    min: 0,
                    padre: NESSUNO,
                    len: 0,
                    disco,
                    flag,
                };
                let i = self.aggiungi(&testo[n.off as usize..n.off as usize + n.len as usize], v);
                padri.push(n.parent);
                if !gia {
                    voce_di[n.rec as usize] = i;
                }
            }
        }
        for (k, p) in padri.iter().enumerate() {
            let (rec, seq) = ((p & 0xFFFF_FFFF_FFFF) as usize, (p >> 48) as u16);
            if let Some(inf) = m.info.get(rec) {
                if inf.in_uso && inf.dir && (seq == 0 || seq == inf.seq) {
                    self.voci[inizio + k].padre = voce_di[rec];
                }
            }
        }
        Ok(())
    }

    /// Scansione cartella per cartella: più lenta, ma non chiede permessi speciali.
    pub fn aggiungi_cartelle(&mut self, nome: &str, radice: &Path, av: &(dyn Fn(u64) + Sync)) {
        let disco = self.nuovo_disco(nome, Metodo::Cartelle);
        let mut livello = vec![(self.dischi[disco as usize].radice, radice.to_path_buf())];
        let mut letti = 0;
        while !livello.is_empty() {
            let mut prossimo = vec![];
            for gruppo in livello.chunks(4096) {
                let letture: Vec<_> = gruppo.par_iter().map(|(p, c)| (*p, c, leggi_cartella(c))).collect();
                for (padre, cart, r) in letture {
                    let Some(r) = r else {
                        self.dischi[disco as usize].negate += 1;
                        continue;
                    };
                    letti += r.len() as u64;
                    for l in r {
                        let mut flag = 0;
                        if l.dir {
                            flag |= F_DIR;
                        }
                        if l.rimando {
                            flag |= F_RIMANDO;
                        }
                        let v = Voce { size: l.size, alloc: l.alloc, mtime: l.mtime, ctime: l.ctime, nome: 0, min: 0, padre, len: 0, disco, flag };
                        let i = self.aggiungi(l.nome.as_bytes(), v);
                        if l.dir && !l.rimando {
                            prossimo.push((i, cart.join(&l.nome)));
                        }
                    }
                }
                av(letti);
            }
            livello = prossimo;
        }
    }

    /// Da chiamare una volta aggiunti tutti i dischi.
    pub fn completa(&mut self) {
        let n = self.voci.len();
        let mut per_nome: Vec<u32> = (0..n as u32).collect();
        per_nome.par_sort_unstable_by(|&a, &b| self.minuscolo(a).cmp(self.minuscolo(b)).then(a.cmp(&b)));
        self.rango_nome = inverti(&per_nome);
        // figli raggruppati per padre, già in ordine alfabetico
        let mut primo = vec![0u32; n + 1];
        for v in &self.voci {
            if v.padre != NESSUNO {
                primo[v.padre as usize + 1] += 1;
            }
        }
        for i in 0..n {
            primo[i + 1] += primo[i];
        }
        let mut pos = primo.clone();
        let mut figli = vec![0u32; primo[n] as usize];
        for &i in &per_nome {
            let p = self.voci[i as usize].padre;
            if p != NESSUNO {
                figli[pos[p as usize] as usize] = i;
                pos[p as usize] += 1;
            }
        }
        self.primo = primo;
        self.figli = figli;
        // visita in ordine di percorso
        let mut ordine = Vec::with_capacity(n);
        let mut pila: Vec<u32> = self.dischi.iter().rev().map(|d| d.radice).collect();
        while let Some(i) = pila.pop() {
            ordine.push(i);
            pila.extend(self.figli(i).iter().rev());
        }
        let mut rango = vec![NESSUNO; n];
        for (k, &i) in ordine.iter().enumerate() {
            rango[i as usize] = k as u32;
        }
        for (v, r) in self.voci.iter_mut().zip(&rango) {
            if *r == NESSUNO {
                v.flag |= F_ORFANO;
                v.padre = NESSUNO;
            }
        }
        // anche il contenuto di $Extend è interno a NTFS
        for &i in &ordine {
            let p = self.voci[i as usize].padre;
            if p != NESSUNO {
                self.voci[i as usize].flag |= self.voci[p as usize].flag & F_NTFS;
            }
        }
        for &i in ordine.iter().rev() {
            let v = self.voci[i as usize];
            if v.padre != NESSUNO {
                let p = &mut self.voci[v.padre as usize];
                p.size = p.size.saturating_add(v.size);
                p.alloc = p.alloc.saturating_add(v.alloc);
            }
        }
        self.rango_percorso = rango;
        self.ordine = ordine;
    }
}

fn inverti(v: &[u32]) -> Vec<u32> {
    let mut r = vec![0; v.len()];
    for (k, &i) in v.iter().enumerate() {
        r[i as usize] = k as u32;
    }
    r
}

fn leggi_cartella(c: &Path) -> Option<Vec<Letta>> {
    let mut out = vec![];
    for e in std::fs::read_dir(c).ok()?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        #[cfg(windows)]
        let (rimando, nuvola, mtime, ctime) = {
            use std::os::windows::fs::MetadataExt;
            let a = m.file_attributes();
            // 0x1000 = offline, 0x400000 = si scarica quando lo si legge
            // Le cartelle di OneDrive sono reparse point ma non rimandi: is_symlink le distingue.
            (m.file_type().is_symlink(), a & 0x0040_1000 != 0, m.last_write_time(), m.creation_time())
        };
        #[cfg(not(windows))]
        let (rimando, nuvola, mtime, ctime) = {
            use std::os::unix::fs::MetadataExt;
            let ft = |s: i64| (s as u64 + 11_644_473_600) * 10_000_000;
            (m.file_type().is_symlink(), false, ft(m.mtime()), ft(m.mtime()))
        };
        let dir = m.is_dir() || (rimando && e.path().is_dir());
        let size = if dir || rimando { 0 } else { m.len() };
        out.push(Letta {
            nome: e.file_name().to_string_lossy().into_owned(),
            dir,
            rimando,
            size,
            alloc: if nuvola { 0 } else { size.next_multiple_of(4096) },
            mtime,
            ctime,
        });
    }
    Some(out)
}
