//! Indice in memoria di tutti i file e le cartelle dei dischi scelti.
use crate::mft::{LeggiA, Letto, Mft, SOLO_RECORD};
use rayon::prelude::*;
use std::collections::{BTreeMap, VecDeque};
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

#[derive(Clone)]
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
    /// Ciò che serve per aggiornare l'indice: la prende chi lo segue (`vivo`).
    pub origine: Origine,
}

/// Da quale record della MFT viene ogni voce. Il numero di una voce non cambia mai finché il
/// file esiste, nemmeno se viene rinominato o spostato.
#[derive(Default)]
pub struct Origine {
    /// Cartella di ogni voce così come la dice la MFT, orfani compresi.
    padri: Vec<u32>,
    /// Altro nome dello stesso file (hard link), in catena a partire dal principale.
    altro: Vec<u32>,
    /// Uno per disco; vuoto se il disco è stato letto cartella per cartella.
    dischi: Vec<Mappa>,
    /// Voci di file eliminati: (voce, giro in cui è successo).
    morti: VecDeque<(u32, u32)>,
    giro: u32,
    /// Giri da aspettare prima di dare a un file nuovo il numero di uno eliminato: chi ha ancora
    /// in mano il vecchio numero non deve ritrovarsi con un altro file.
    pub riposo: u32,
}
#[derive(Default)]
struct Mappa {
    voce_di: Vec<u32>,
    seq: Vec<u16>,
}
impl Mappa {
    fn voce(&self, rec: u32) -> u32 {
        self.voce_di.get(rec as usize).copied().unwrap_or(NESSUNO)
    }
}
impl Origine {
    fn nomi_di(&self, disco: u8, rec: u32) -> Vec<u32> {
        let mut out = vec![];
        let mut x = self.dischi[disco as usize].voce(rec);
        while x != NESSUNO {
            out.push(x);
            x = self.altro[x as usize];
        }
        out
    }
    /// Record del file di questa voce.
    pub fn record_di(&self, disco: u8, voce: u32) -> Option<u32> {
        self.dischi[disco as usize].voce_di.iter().position(|v| *v == voce).map(|r| r as u32)
    }
    /// Voce della cartella indicata da un riferimento NTFS, se esiste ancora.
    fn cartella(&self, voci: &[Voce], disco: u8, rif: u64) -> u32 {
        let (rec, seq) = ((rif & SOLO_RECORD) as usize, (rif >> 48) as u16);
        let m = &self.dischi[disco as usize];
        match m.voce_di.get(rec) {
            Some(&v) if v != NESSUNO && voci[v as usize].dir() && (seq == 0 || seq == m.seq[rec]) => v,
            _ => NESSUNO,
        }
    }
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
        self.scrivi_nome(nome, &mut v);
        self.voci.push(v);
        i
    }
    fn scrivi_nome(&mut self, nome: &[u8], v: &mut Voce) {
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
    }

    fn nuovo_disco(&mut self, nome: &str, metodo: Metodo) -> u8 {
        let d = self.dischi.len() as u8;
        let v = Voce { size: 0, alloc: 0, mtime: 0, ctime: 0, nome: 0, min: 0, padre: NESSUNO, len: 0, disco: d, flag: F_DIR };
        let radice = self.aggiungi(nome.as_bytes(), v);
        self.dischi.push(Disco { nome: nome.into(), radice, usato: 0, totale: 0, metodo, scartati: 0, negate: 0 });
        self.origine.dischi.push(Mappa::default());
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
                self.origine.altro.resize(i as usize + 1, NESSUNO);
                if gia {
                    let primo = voce_di[n.rec as usize] as usize;
                    self.origine.altro[i as usize] = std::mem::replace(&mut self.origine.altro[primo], i);
                } else {
                    voce_di[n.rec as usize] = i;
                }
            }
        }
        for (k, p) in padri.iter().enumerate() {
            let (rec, seq) = ((p & 0xFFFF_FFFF_FFFF) as usize, (p >> 48) as u16);
            if let Some(inf) = m.info.get(rec)
                && inf.in_uso && inf.dir && (seq == 0 || seq == inf.seq)
            {
                self.voci[inizio + k].padre = voce_di[rec];
            }
        }
        self.origine.dischi[disco as usize] = Mappa { voce_di, seq: m.info.iter().map(|i| i.seq).collect() };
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
        if self.origine.dischi.iter().any(|m| !m.voce_di.is_empty()) {
            // più sotto gli orfani perdono la loro cartella: qui resta scritta
            self.origine.padri = self.voci.iter().map(|v| v.padre).collect();
            self.origine.altro.resize(n, NESSUNO);
        }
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

/// Percorso, dimensione, date di modifica e creazione, segni.
pub type Vista = (String, u64, u64, u64, u8);
/// Che cosa deve essere uguale tra due indici.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Confronto {
    /// Nomi e cartelle.
    Nomi,
    /// Anche pesi e date dei file.
    File,
    /// Anche il peso delle cartelle.
    Tutto,
}
/// Un file cambiato: disco, numero del record, com'è adesso (None = eliminato).
pub type Cambio = (u8, u32, Option<Letto>);

/// Voce che non corrisponde a nessun file: resta al suo posto per non spostare le altre.
fn morta(disco: u8) -> Voce {
    Voce { size: 0, alloc: 0, mtime: 0, ctime: 0, nome: 0, min: 0, padre: NESSUNO, len: 0, disco, flag: F_ORFANO }
}
fn segni(l: &Letto) -> u8 {
    let r = l.info.attrs & 0x400 != 0;
    if l.info.dir { if r { F_DIR | F_RIMANDO } else { F_DIR } } else { 0 }
}

/// Aggiornamento dell'indice quando i file cambiano.
impl Indice {
    /// L'indice dice già esattamente questo?
    fn gia_cosi(&self, o: &Origine, (d, rec, stato): &Cambio) -> bool {
        let voci = o.nomi_di(*d, *rec);
        let Some(l) = stato else { return voci.is_empty() };
        if voci.len() != l.nomi.len() || voci.is_empty() || o.dischi[*d as usize].seq[*rec as usize] != l.info.seq {
            return false;
        }
        let v = &self.voci[voci[0] as usize];
        v.flag & (F_DIR | F_RIMANDO) == segni(l)
            && (v.mtime, v.ctime) == (l.info.mtime, l.info.ctime)
            && (v.dir() || (v.size, v.alloc) == (l.info.size, l.info.alloc))
            && l.nomi.iter().all(|(p, n)| {
                let p = o.cartella(&self.voci, *d, *p);
                voci.iter().any(|&x| o.padri[x as usize] == p && self.nome(x) == n)
            })
    }

    /// Un nuovo indice con questi cambiamenti, o None se non cambia nulla. Le voci dei file che
    /// esistono ancora mantengono il loro numero.
    pub fn aggiorna(&self, o: &mut Origine, mut cambi: Vec<Cambio>) -> Option<Indice> {
        for c in &mut cambi {
            c.2 = c.2.take().filter(|l| !l.nomi.is_empty());
        }
        // i primi 24 record sono di NTFS
        cambi.retain(|c| c.1 >= 24 && !o.dischi[c.0 as usize].voce_di.is_empty() && !self.gia_cosi(o, c));
        if cambi.is_empty() {
            return None;
        }
        o.giro += 1;
        let mut voci = self.voci.clone();
        // nomi da riscrivere; vuoto = la voce è morta
        let mut nomi: BTreeMap<u32, String> = BTreeMap::new();
        // nomi e cartelle sono quelli di prima: basta correggere pesi e date
        let mut solo_dati = true;

        fn uccidi(v: u32, voci: &mut [Voce], nomi: &mut BTreeMap<u32, String>, o: &mut Origine) {
            let x = &mut voci[v as usize];
            *x = Voce { nome: x.nome, min: x.min, len: x.len, ..morta(x.disco) };
            nomi.insert(v, String::new());
            (o.padri[v as usize], o.altro[v as usize]) = (NESSUNO, NESSUNO);
            o.morti.push_back((v, o.giro));
        }
        fn nuova(d: u8, voci: &mut Vec<Voce>, o: &mut Origine) -> u32 {
            if o.morti.front().is_some_and(|m| o.giro - m.1 >= o.riposo) {
                let v = o.morti.pop_front().map_or(0, |m| m.0);
                voci[v as usize].disco = d;
                return v;
            }
            voci.push(morta(d));
            o.padri.push(NESSUNO);
            o.altro.push(NESSUNO);
            voci.len() as u32 - 1
        }

        // 1. via i file che non ci sono più, anche se il loro record è già di un altro
        for (d, rec, stato) in &cambi {
            let m = &mut o.dischi[*d as usize];
            if m.voce_di.len() <= *rec as usize {
                m.voce_di.resize(*rec as usize + 1, NESSUNO);
                m.seq.resize(*rec as usize + 1, 0);
            }
            if stato.as_ref().is_none_or(|l| l.info.seq != m.seq[*rec as usize]) {
                for v in o.nomi_di(*d, *rec) {
                    uccidi(v, &mut voci, &mut nomi, o);
                    solo_dati = false;
                }
                o.dischi[*d as usize].voce_di[*rec as usize] = NESSUNO;
            }
        }
        // 2. un posto per i file nuovi, prima di cercare le cartelle: possono essere nuove anche loro
        for (d, rec, stato) in &cambi {
            let Some(l) = stato else { continue };
            if o.dischi[*d as usize].voce(*rec) == NESSUNO {
                let v = nuova(*d, &mut voci, o);
                voci[v as usize].flag = segni(l);
                nomi.insert(v, l.nomi[0].1.clone());
                let m = &mut o.dischi[*d as usize];
                (m.voce_di[*rec as usize], m.seq[*rec as usize]) = (v, l.info.seq);
                solo_dati = false;
            }
        }
        // 3. nomi, cartelle, pesi e date
        let mut differenze = vec![];
        for (d, rec, stato) in &cambi {
            let Some(l) = stato else { continue };
            let mut vecchie = o.nomi_di(*d, *rec);
            let prima = vecchie[0];
            let voluti: Vec<(u32, &String)> = l.nomi.iter().map(|(p, n)| (o.cartella(&voci, *d, *p), n)).collect();
            let mut mie: Vec<Option<u32>> = voluti
                .iter()
                .map(|(p, n)| {
                    let k = vecchie.iter().position(|&x| o.padri[x as usize] == *p && nomi.get(&x).map_or_else(|| self.nome(x), |s| s) == *n)?;
                    Some(vecchie.remove(k))
                })
                .collect();
            // rinominato o spostato: resta la stessa voce
            for (m, (p, n)) in mie.iter_mut().zip(&voluti).filter(|x| x.0.is_none()) {
                let v = if vecchie.is_empty() { nuova(*d, &mut voci, o) } else { vecchie.remove(0) };
                nomi.insert(v, n.to_string());
                o.padri[v as usize] = *p;
                *m = Some(v);
                solo_dati = false;
            }
            for v in vecchie {
                uccidi(v, &mut voci, &mut nomi, o);
                solo_dati = false;
            }
            let mie: Vec<u32> = mie.into_iter().flatten().collect();
            solo_dati &= mie[0] == prima && voci[prima as usize].flag & (F_DIR | F_RIMANDO) == segni(l);
            o.dischi[*d as usize].voce_di[*rec as usize] = mie[0];
            for (k, &v) in mie.iter().enumerate() {
                o.altro[v as usize] = mie.get(k + 1).copied().unwrap_or(NESSUNO);
                let x = &mut voci[v as usize];
                let nomi_in_piu = if k > 0 { F_LINK } else if mie.len() > 1 { F_PIU_NOMI } else { 0 };
                x.flag = segni(l) | nomi_in_piu | x.flag & (F_ORFANO | F_NTFS);
                (x.mtime, x.ctime) = (l.info.mtime, l.info.ctime);
                if !x.dir() {
                    let (size, alloc) = (l.info.size, if k > 0 { 0 } else { l.info.alloc });
                    differenze.push((v, size.wrapping_sub(x.size), alloc.wrapping_sub(x.alloc)));
                    (x.size, x.alloc) = (size, alloc);
                }
            }
        }

        // somme arrivate al massimo (dati rovinati) non si possono correggere per differenza
        solo_dati &= self.dischi.iter().all(|d| self.voci[d.radice as usize].size.max(self.voci[d.radice as usize].alloc) < u64::MAX);
        let mut ix = Indice { dischi: self.dischi.clone(), ..Default::default() };
        if solo_dati {
            for (v, size, alloc) in differenze {
                let mut p = voci[v as usize].padre;
                while p != NESSUNO {
                    let x = &mut voci[p as usize];
                    (x.size, x.alloc) = (x.size.wrapping_add(size), x.alloc.wrapping_add(alloc));
                    p = x.padre;
                }
            }
            ix.voci = voci;
            ix.nomi = self.nomi.clone();
            ix.minuscoli = self.minuscoli.clone();
            ix.rango_nome = self.rango_nome.clone();
            ix.rango_percorso = self.rango_percorso.clone();
            ix.ordine = self.ordine.clone();
            ix.figli = self.figli.clone();
            ix.primo = self.primo.clone();
            return Some(ix);
        }
        self.riscrivi_nomi(&mut ix, &mut voci, &nomi);
        for (v, p) in voci.iter_mut().zip(&o.padri) {
            v.padre = *p;
            v.flag &= !F_ORFANO;
            if v.dir() {
                (v.size, v.alloc) = (0, 0);
            }
        }
        ix.voci = voci;
        ix.completa();
        Some(ix)
    }

    /// Copia i testi in `ix` cambiando solo i nomi indicati. I nomi restano nell'ordine delle
    /// voci, perché la ricerca ci conta.
    fn riscrivi_nomi(&self, ix: &mut Indice, voci: &mut [Voce], nuovi: &BTreeMap<u32, String>) {
        let n = self.voci.len();
        ix.nomi.reserve(self.nomi.len() + 4096);
        ix.minuscoli.reserve(self.minuscoli.len() + 4096);
        let mut da = 0;
        for (id, nome) in nuovi.iter().map(|(i, s)| (*i as usize, Some(s))).chain([(n, None)]) {
            let a = id.min(n);
            if da < a {
                let (x, y) = (&self.voci[da], self.voci.get(a));
                let (dn, dm) = ((ix.nomi.len() as u32).wrapping_sub(x.nome), (ix.minuscoli.len() as u32).wrapping_sub(x.min));
                ix.nomi.extend_from_slice(&self.nomi[x.nome as usize..y.map_or(self.nomi.len(), |v| v.nome as usize)]);
                ix.minuscoli.extend_from_slice(&self.minuscoli[x.min as usize..y.map_or(self.minuscoli.len(), |v| v.min as usize)]);
                for v in &mut voci[da..a] {
                    (v.nome, v.min) = (v.nome.wrapping_add(dn), v.min.wrapping_add(dm));
                }
            }
            if let Some(s) = nome {
                ix.scrivi_nome(s.as_bytes(), &mut voci[id]);
                da = id + 1;
            }
        }
    }

    /// Come l'indice vede un file: ogni suo percorso con dimensione, date e segni, poi lo spazio.
    pub fn descrivi(&self, o: &Origine, disco: u8, rec: u32, cosa: Confronto) -> (Vec<Vista>, u64) {
        let voci = o.nomi_di(disco, rec);
        let pesa = |x: &Voce| cosa == Confronto::Tutto || cosa == Confronto::File && !x.dir();
        let mut v: Vec<Vista> = voci
            .iter()
            .map(|&i| {
                let x = &self.voci[i as usize];
                let (m, c) = if cosa == Confronto::Nomi { (0, 0) } else { (x.mtime, x.ctime) };
                (self.percorso(i), if pesa(x) { x.size } else { 0 }, m, c, x.flag & !(F_LINK | F_PIU_NOMI))
            })
            .collect();
        v.sort();
        (v, voci.iter().map(|&i| &self.voci[i as usize]).filter(|x| pesa(x)).map(|x| x.alloc).sum())
    }

    /// Confronta file per file due indici degli stessi dischi. Restituisce (disco, record) diversi.
    pub fn differenze(&self, o: &Origine, altro: &Indice, p: &Origine, cosa: Confronto) -> Vec<(u8, u32)> {
        let mut out = vec![];
        for (d, (a, b)) in o.dischi.iter().zip(&p.dischi).enumerate() {
            let d = d as u8;
            let n = a.voce_di.len().max(b.voce_di.len()) as u32;
            out.par_extend((24..n).into_par_iter().filter(|&r| self.descrivi(o, d, r, cosa) != altro.descrivi(p, d, r, cosa)).map(|r| (d, r)));
        }
        out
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
