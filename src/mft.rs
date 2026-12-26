//! Lettura diretta della Master File Table di un volume NTFS.
//! Il volume viene aperto solo in lettura. Il codice non dipende da Windows,
//! quindi si prova anche su un'immagine disco.
use rayon::prelude::*;
use std::fs::File;
use std::io::{self, Error, ErrorKind};

pub trait LeggiA: Sync {
    fn leggi_a(&self, off: u64, buf: &mut [u8]) -> io::Result<()>;
}

impl LeggiA for File {
    #[cfg(unix)]
    fn leggi_a(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(self, buf, off)
    }
    #[cfg(windows)]
    fn leggi_a(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = self.seek_read(buf, off)?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            off += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }
}

fn u16a(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32a(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64a(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}
/// Un riferimento a un file: 48 bit di numero del record e 16 di sequenza.
pub const SOLO_RECORD: u64 = 0xFFFF_FFFF_FFFF;

fn male(s: &str) -> Error {
    Error::new(ErrorKind::InvalidData, s.to_string())
}

/// Dati di un record MFT. `seq == 0` e `in_uso == false` = record libero.
#[derive(Clone, Copy, Default)]
pub struct Info {
    pub size: u64,
    pub alloc: u64,
    pub mtime: u64,
    pub ctime: u64,
    pub attrs: u32,
    pub seq: u16,
    pub in_uso: bool,
    pub dir: bool,
}

pub struct Nome {
    pub rec: u32,
    pub parent: u64, // 48 bit record + 16 bit sequenza
    pub off: u32,
    pub len: u16,
}

#[derive(Default)]
pub struct Mft {
    pub info: Vec<Info>,
    /// Un blocco di nomi per ogni pezzo analizzato in parallelo.
    pub blocchi: Vec<(Vec<u8>, Vec<Nome>)>,
    pub scartati: u64,
}

struct Geo {
    cluster: u64,
    /// Byte del volume: nessun data run può uscirne.
    volume: u64,
    rec: usize,
    mft_lcn: u64,
}

fn geometria(d: &dyn LeggiA) -> io::Result<Geo> {
    let mut b = vec![0u8; 4096];
    d.leggi_a(0, &mut b)?;
    if &b[3..11] != b"NTFS    " {
        return Err(male("the volume is not NTFS"));
    }
    let bps = u16a(&b, 0x0B).unwrap() as u64;
    let spc = b[0x0D];
    let spc = if spc > 0x80 { 1u64 << (256 - spc as u32).min(31) } else { spc as u64 };
    let cluster = bps * spc;
    let c = b[0x40] as i8;
    let rec = if c < 0 { 1u64 << (-(c as i32)).min(31) } else { c as u64 * cluster };
    let volume = u64a(&b, 0x28).unwrap().saturating_mul(bps);
    let mft_lcn = u64a(&b, 0x30).unwrap();
    // 2 MB è il cluster più grande che NTFS ammette
    let strano = !(256..=4096).contains(&bps) || !(1..=2 << 20).contains(&cluster) || !(512..=65536).contains(&rec) || !rec.is_power_of_two();
    if strano || mft_lcn.checked_mul(cluster).is_none_or(|p| p >= volume) {
        return Err(male("invalid NTFS boot sector"));
    }
    Ok(Geo { cluster, volume, rec: rec as usize, mft_lcn })
}

/// Ripristina gli ultimi due byte di ogni settore. false = record danneggiato o in scrittura.
fn fixup(r: &mut [u8]) -> bool {
    if r.get(0..4) != Some(b"FILE") {
        return false;
    }
    let (Some(uo), Some(uc)) = (u16a(r, 4), u16a(r, 6)) else { return false };
    let (uo, uc) = (uo as usize, uc as usize);
    if uc == 0 || (uc - 1) * 512 > r.len() || uo + uc * 2 > r.len() {
        return false;
    }
    let usn = [r[uo], r[uo + 1]];
    for i in 1..uc {
        let p = i * 512 - 2;
        if r[p..p + 2] != usn {
            return false;
        }
        r[p] = r[uo + i * 2];
        r[p + 1] = r[uo + i * 2 + 1];
    }
    true
}

struct Attr<'a> {
    tipo: u32,
    b: &'a [u8],
}
impl<'a> Attr<'a> {
    fn non_residente(&self) -> bool {
        self.b.get(8).is_some_and(|v| *v != 0)
    }
    fn senza_nome(&self) -> bool {
        self.b.get(9) == Some(&0)
    }
    fn valore(&self) -> Option<&'a [u8]> {
        let l = u32a(self.b, 0x10)? as usize;
        let o = u16a(self.b, 0x14)? as usize;
        self.b.get(o..o.checked_add(l)?)
    }
}

fn attributi(r: &[u8]) -> impl Iterator<Item = Attr<'_>> {
    let mut o = u16a(r, 0x14).unwrap_or(u16::MAX) as usize;
    let fine = (u32a(r, 0x18).unwrap_or(0) as usize).min(r.len());
    std::iter::from_fn(move || {
        if o + 16 > fine {
            return None;
        }
        let tipo = u32a(r, o)?;
        let len = u32a(r, o + 4)? as usize;
        if tipo == 0xFFFF_FFFF || len < 16 || o.checked_add(len)? > fine {
            return None;
        }
        let a = Attr { tipo, b: &r[o..o + len] };
        o += len;
        Some(a)
    })
}

/// Decodifica i data run: (cluster iniziale o None se sparso, numero di cluster).
fn runs(a: &Attr) -> Vec<(Option<u64>, u64)> {
    let mut out = vec![];
    let Some(mut o) = u16a(a.b, 0x20).map(|v| v as usize) else { return out };
    let mut lcn: i64 = 0;
    while let Some(&h) = a.b.get(o) {
        if h == 0 {
            break;
        }
        let (nl, no) = ((h & 15) as usize, (h >> 4) as usize);
        if nl == 0 || nl > 8 || no > 8 {
            break;
        }
        let Some(x) = a.b.get(o + 1..o + 1 + nl + no) else { break };
        let len = x[..nl].iter().rev().fold(0u64, |v, b| v << 8 | *b as u64);
        if no == 0 {
            out.push((None, len));
        } else {
            let mut d = if x[nl + no - 1] & 0x80 != 0 { -1i64 } else { 0 };
            for b in x[nl..].iter().rev() {
                d = d << 8 | *b as i64;
            }
            lcn = lcn.wrapping_add(d);
            if lcn < 0 {
                break;
            }
            out.push((Some(lcn as u64), len));
        }
        o += 1 + nl + no;
    }
    out
}

type Tratti = Vec<(u64, u64)>; // (offset in byte sul volume, lunghezza in byte)

fn leggi_logico(d: &dyn LeggiA, t: &Tratti, mut off: u64, buf: &mut [u8]) -> io::Result<()> {
    let mut fatto = 0usize;
    for &(p, l) in t {
        if off >= l {
            off -= l;
            continue;
        }
        let n = ((l - off) as usize).min(buf.len() - fatto);
        d.leggi_a(p + off, &mut buf[fatto..fatto + n])?;
        fatto += n;
        off = 0;
        if fatto == buf.len() {
            return Ok(());
        }
    }
    Err(ErrorKind::UnexpectedEof.into())
}

fn leggi_record(d: &dyn LeggiA, g: &Geo, t: &Tratti, n: u64) -> io::Result<Vec<u8>> {
    // Le letture sul volume devono essere allineate al settore: si legge a blocchi di 4096.
    let off = n * g.rec as u64;
    let base = off & !4095;
    let lun = ((off - base) as usize + g.rec).next_multiple_of(4096);
    let mut b = vec![0u8; lun];
    leggi_logico(d, t, base, &mut b)?;
    let s = (off - base) as usize;
    let mut r = b[s..s + g.rec].to_vec();
    if !fixup(&mut r) {
        return Err(male("damaged MFT record"));
    }
    Ok(r)
}

fn tratti(g: &Geo, r: Vec<(Option<u64>, u64)>) -> io::Result<Tratti> {
    r.into_iter()
        .map(|(l, n)| {
            let l = l.ok_or_else(|| male("MFT with sparse runs"))?;
            let (p, n) = (l.saturating_mul(g.cluster), n.saturating_mul(g.cluster));
            if p.saturating_add(n) > g.volume {
                return Err(male("invalid MFT run"));
            }
            Ok((p, n))
        })
        .collect()
}

/// Riga dell'elenco degli attributi: dice in quale record si trova ciascuno.
struct Altrove {
    tipo: u32,
    senza_nome: bool,
    vcn: u64,
    rec: u64,
    /// Numero dell'attributo nel suo record.
    id: u16,
}
/// L'elenco, e se era leggibile fino in fondo.
fn elenco_attributi(d: &dyn LeggiA, g: &Geo, al: &Attr) -> io::Result<(Vec<Altrove>, bool)> {
    let lista: Vec<u8> = if al.non_residente() {
        let n = u64a(al.b, 0x30).unwrap_or(0).min(1 << 20) as usize;
        let lt = tratti(g, runs(al))?;
        let mut b = vec![0u8; n.next_multiple_of(g.cluster as usize)];
        leggi_logico(d, &lt, 0, &mut b)?;
        b.truncate(n);
        b
    } else {
        al.valore().unwrap_or(&[]).to_vec()
    };
    let mut out = vec![];
    let mut o = 0;
    while let (Some(tipo), Some(len)) = (u32a(&lista, o), u16a(&lista, o + 4)) {
        if len < 0x1A {
            break;
        }
        if let (Some(nome), Some(vcn), Some(rif)) = (lista.get(o + 6), u64a(&lista, o + 8), u64a(&lista, o + 0x10)) {
            out.push(Altrove { tipo, senza_nome: *nome == 0, vcn, rec: rif & SOLO_RECORD, id: u16a(&lista, o + 0x18).unwrap_or(0) });
        }
        o += len as usize;
    }
    Ok((out, o == lista.len()))
}

/// Trova dove si trova la MFT sul disco, anche se è frammentata su più record.
fn trova_mft(d: &dyn LeggiA, g: &Geo) -> io::Result<(Tratti, u64)> {
    let inizio: Tratti = vec![(g.mft_lcn * g.cluster, (g.rec as u64 * 16).next_multiple_of(4096))];
    let r0 = leggi_record(d, g, &inizio, 0)?;
    let dati = attributi(&r0)
        .find(|a| a.tipo == 0x80 && a.senza_nome() && a.non_residente())
        .ok_or_else(|| male("MFT without data"))?;
    let dim = u64a(dati.b, 0x30).ok_or_else(|| male("invalid MFT"))?;
    let mut t = tratti(g, runs(&dati))?;
    if let Some(al) = attributi(&r0).find(|a| a.tipo == 0x20) {
        let mut parti: Vec<(u64, u64)> =
            elenco_attributi(d, g, &al)?.0.into_iter().filter(|e| e.tipo == 0x80 && e.senza_nome && e.vcn != 0).map(|e| (e.vcn, e.rec)).collect();
        parti.sort_unstable();
        for (vcn, rec) in parti {
            let r = leggi_record(d, g, &t, rec)?;
            let a = attributi(&r)
                .find(|a| a.tipo == 0x80 && a.senza_nome() && a.non_residente() && u64a(a.b, 0x10) == Some(vcn))
                .ok_or_else(|| male("missing MFT run"))?;
            t.extend(tratti(g, runs(&a))?);
        }
    }
    let copre = t.iter().fold(0u64, |s, x| s.saturating_add(x.1));
    // più grande del volume = tratti ripetuti: sono dati rovinati
    if copre < dim || dim > g.volume {
        return Err(male("the MFT is incomplete"));
    }
    Ok((t, dim))
}

#[derive(Default)]
struct Pezzo {
    testo: Vec<u8>,
    nomi: Vec<Nome>,
    info: Vec<(u32, bool, bool, Info)>, // record, è base, dimensione presente, dati
    scartati: u64,
}

fn analizza(r: &mut [u8], n: u32, cluster: u64, p: &mut Pezzo) {
    if r.get(0..4) != Some(b"FILE") || u16a(r, 0x16).unwrap_or(0) & 1 == 0 {
        return; // mai usato o cancellato
    }
    if !fixup(r) {
        p.scartati += 1;
        return;
    }
    estrai(r, n, cluster, p);
}

/// Nomi, date e dimensioni di un record in uso e già riparato.
fn estrai(r: &[u8], n: u32, cluster: u64, p: &mut Pezzo) {
    let flag = u16a(r, 0x16).unwrap_or(0);
    // Riferimento al record principale: 0 solo se questo è un record principale.
    // Le estensioni della MFT stessa puntano al record 0, ma con sequenza diversa da 0.
    let rif = u64a(r, 0x20).unwrap_or(0);
    let e_base = rif == 0;
    let rec = if e_base { n } else { (rif & SOLO_RECORD) as u32 };
    let mut i = Info { in_uso: true, dir: flag & 2 != 0, seq: u16a(r, 0x10).unwrap_or(0), ..Default::default() };
    let mut ha_dim = false;
    for a in attributi(r) {
        match a.tipo {
            0x10 => {
                if let Some(v) = a.valore() {
                    i.ctime = u64a(v, 0).unwrap_or(0);
                    i.mtime = u64a(v, 8).unwrap_or(0);
                    i.attrs = u32a(v, 0x20).unwrap_or(0);
                }
            }
            0x30 => {
                let Some(v) = a.valore() else { continue };
                let (Some(par), Some(&nl), Some(&ns)) = (u64a(v, 0), v.get(0x40), v.get(0x41)) else { continue };
                if ns == 2 {
                    continue; // nome corto DOS, doppione di quello lungo
                }
                let Some(u) = v.get(0x42..0x42 + nl as usize * 2) else { continue };
                let off = p.testo.len();
                let it = u.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]]));
                for c in char::decode_utf16(it) {
                    let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
                    p.testo.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                p.nomi.push(Nome { rec, parent: par, off: off as u32, len: (p.testo.len() - off) as u16 });
            }
            0x80 => {
                if a.non_residente() {
                    // Si contano i cluster assegnati davvero, non lo spazio dichiarato:
                    // $BadClus dichiara l'intero disco pur essendo vuoto.
                    let cl = runs(&a).iter().filter(|r| r.0.is_some()).fold(0u64, |s, r| s.saturating_add(r.1));
                    i.alloc = i.alloc.saturating_add(cl.saturating_mul(cluster));
                    // le continuazioni di un file frammentato non ripetono la dimensione
                    if a.senza_nome() && u64a(a.b, 0x10) == Some(0) {
                        i.size = u64a(a.b, 0x30).unwrap_or(0);
                        ha_dim = true;
                    }
                } else if a.senza_nome() {
                    i.size = u32a(a.b, 0x10).unwrap_or(0) as u64;
                    ha_dim = true;
                }
            }
            _ => {}
        }
    }
    p.info.push((rec, e_base, ha_dim, i));
}

/// Un file può stare su più record: il principale e le sue estensioni, in qualsiasi ordine.
fn fondi(x: &mut Info, base: bool, ha_dim: bool, i: &Info) {
    if base {
        *x = Info { size: x.size, alloc: x.alloc, ..*i };
    }
    x.alloc = x.alloc.saturating_add(i.alloc);
    if ha_dim {
        x.size = i.size;
    }
}

/// Un volume da cui si può rileggere un record alla volta, per seguirne i cambiamenti.
pub trait Fonte: LeggiA {
    /// Byte di un cluster e dell'intero volume.
    fn misure(&self) -> (u64, u64);
    /// Il record com'è adesso, già passato da `ripara`. None = libero o inesistente.
    fn record(&self, n: u64) -> io::Result<Option<Vec<u8>>>;
    /// Nomi e pesi di un file chiesti al sistema, quando dal volume non si leggono bene.
    /// `rif` = record e sequenza.
    fn dal_sistema(&self, _rif: u64) -> Option<DalSistema> {
        None
    }
}
/// (cartella che lo contiene, nome) per ogni hard link, dimensione, spazio occupato.
pub type DalSistema = (Vec<(u64, String)>, u64, u64);
/// Stato attuale di un file: (cartella che lo contiene, nome), uno per ogni hard link.
pub struct Letto {
    pub info: Info,
    pub nomi: Vec<(u64, String)>,
    /// false = non si è riusciti a sapere con certezza com'è il file.
    pub certo: bool,
    /// In che cosa l'elenco dei pezzi del file, letto dal disco, non combacia con i record.
    pub dubbio: Option<String>,
}

/// Prepara un record avuto da Windows, che di solito lo dà già riparato: i contrassegni si
/// tolgono solo se ci sono ancora tutti.
pub fn ripara(r: &mut [u8]) {
    let (Some(uo), Some(uc)) = (u16a(r, 4), u16a(r, 6)) else { return };
    let usn = u16a(r, uo as usize);
    if uc > 1 && usn.is_some() && (1..uc as usize).all(|i| u16a(r, i * 512 - 2) == usn) {
        fixup(r);
    }
}

/// Rilegge un solo file. None = il record è libero, o non è più quello principale di un file.
pub fn leggi_uno(f: &dyn Fonte, n: u32) -> io::Result<Option<Letto>> {
    let in_uso = |r: &[u8]| r.get(0..4) == Some(b"FILE") && u16a(r, 0x16).unwrap_or(0) & 1 != 0;
    let Some(r) = f.record(n as u64)?.filter(|r| in_uso(r) && u64a(r, 0x20) == Some(0)) else { return Ok(None) };
    let (cluster, volume) = f.misure();
    let mut p = Pezzo::default();
    estrai(&r, n, cluster, &mut p);
    let mut dubbio = None;
    if let Some(al) = attributi(&r).find(|a| a.tipo == 0x20) {
        let g = Geo { cluster, volume, rec: r.len(), mft_lcn: 0 };
        // I record li dà Windows, sempre aggiornati. L'elenco, se è grande, si legge dal disco, dove
        // può restare a lungo quello vecchio: vale solo se corrisponde a ciò che c'è nei record.
        let (elenco, intero) = elenco_attributi(f, &g, &al)?;
        let mut detti: Vec<_> = elenco.iter().map(|e| (e.rec, e.tipo, e.vcn, e.id)).collect();
        let mut visti = vec![];
        let mut segna = |r: &[u8], x: u64| {
            visti.extend(attributi(r).filter(|a| a.tipo != 0x20).map(|a| (x, a.tipo, if a.non_residente() { u64a(a.b, 0x10).unwrap_or(0) } else { 0 }, u16a(a.b, 0x0E).unwrap_or(0))));
        };
        segna(&r, n as u64);
        let mut altri: Vec<u64> = elenco.iter().map(|e| e.rec).filter(|x| *x != n as u64).collect();
        altri.sort_unstable();
        altri.dedup();
        for x in altri {
            // l'estensione deve dichiararsi di questo file: potrebbe essere già stata riusata
            if let Some(e) = f.record(x)?.filter(|e| in_uso(e) && u64a(e, 0x20).is_some_and(|b| b != 0 && b & SOLO_RECORD == n as u64)) {
                estrai(&e, x as u32, cluster, &mut p);
                segna(&e, x);
            }
        }
        detti.sort_unstable();
        visti.sort_unstable();
        if !intero || detti != visti {
            let solo = |a: &[(u64, u32, u64, u16)], b: &[(u64, u32, u64, u16)]| a.iter().filter(|x| !b.contains(x)).take(6).map(|x| format!("{x:x?}")).collect::<Vec<_>>().join(" ");
            let dove = if al.non_residente() { "sul disco" } else { "nel record" };
            dubbio = Some(format!("elenco {dove}, intero: {intero}, {} righe per {} attributi; solo nell'elenco: {}; solo nei record: {}", detti.len(), visti.len(), solo(&detti, &visti), solo(&visti, &detti)));
        }
    }
    let mut info = Info::default();
    for (_, base, ha_dim, i) in &p.info {
        fondi(&mut info, *base, *ha_dim, i);
    }
    let mut nomi: Vec<_> = p.nomi.iter().map(|k| (k.parent, String::from_utf8_lossy(&p.testo[k.off as usize..k.off as usize + k.len as usize]).into_owned())).collect();
    let mut certo = dubbio.is_none();
    if !certo && let Some((n, size, alloc)) = f.dal_sistema(n as u64 | (info.seq as u64) << 48).filter(|s| !s.0.is_empty()) {
        (nomi, info.size, info.alloc, certo) = (n, size, alloc, true);
    }
    Ok(Some(Letto { info, nomi, certo, dubbio }))
}

/// Legge tutta la MFT. `avanzamento` riceve (record letti, record totali).
pub fn leggi(d: &dyn LeggiA, avanzamento: &(dyn Fn(u64, u64) + Sync)) -> io::Result<Mft> {
    let g = geometria(d)?;
    let (t, dim) = trova_mft(d, &g)?;
    let totale = dim / g.rec as u64;
    if totale > u32::MAX as u64 {
        return Err(male("MFT too large"));
    }
    let mut m = Mft { info: vec![Info::default(); totale as usize], ..Default::default() };
    // Un thread legge dal disco mentre gli altri analizzano.
    const BLOCCO: u64 = 8 << 20;
    let mut buf_err = Ok(());
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<io::Result<(u64, Vec<u8>)>>(3);
        let t = &t;
        let g = &g;
        s.spawn(move || {
            let mut off = 0;
            while off < dim {
                // si resta dentro la parte allocata, allineati al cluster
                let n = BLOCCO.min((dim - off).next_multiple_of(g.cluster)) as usize;
                let mut b = vec![0u8; n];
                let r = leggi_logico(d, t, off, &mut b).map(|_| (off, b));
                let fine = r.is_err();
                if tx.send(r).is_err() || fine {
                    return;
                }
                off += n as u64;
            }
        });
        for r in rx {
            let (off, mut b) = match r {
                Ok(x) => x,
                Err(e) => {
                    buf_err = Err(e);
                    return;
                }
            };
            let primo = off / g.rec as u64;
            let per = 1024usize;
            let pezzi: Vec<Pezzo> = b
                .par_chunks_mut(g.rec * per)
                .enumerate()
                .map(|(k, c)| {
                    let mut p = Pezzo::default();
                    for (j, r) in c.chunks_exact_mut(g.rec).enumerate() {
                        let n = primo + (k * per + j) as u64;
                        if n < totale {
                            analizza(r, n as u32, g.cluster, &mut p);
                        }
                    }
                    p
                })
                .collect();
            for p in pezzi {
                m.scartati += p.scartati;
                for (rec, base, ha_dim, i) in p.info {
                    let Some(x) = m.info.get_mut(rec as usize) else { continue };
                    fondi(x, base, ha_dim, &i);
                }
                if !p.nomi.is_empty() {
                    m.blocchi.push((p.testo, p.nomi));
                }
            }
            avanzamento((primo + b.len() as u64 / g.rec as u64).min(totale), totale);
        }
    });
    buf_err?;
    Ok(m)
}
