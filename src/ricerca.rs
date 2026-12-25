//! Interpreta il testo cercato e scorre l'indice in parallelo.
//!
//! parole separate da spazio = tutte; `a|b` = una delle due; `!parola` = senza;
//! "frase esatta"; `*` e `?`; `ext:pdf;doc`; `size:>10mb`; `dm:7` (ultimi 7 giorni);
//! `file:`; `cartella:`; se una parola contiene `\` si cerca nel percorso.
use crate::indice::*;
use memchr::memmem::Finder;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub enum Cond {
    Nome(Finder<'static>, usize),
    Percorso(Finder<'static>),
    Modello(Vec<u8>, bool),
    Est(Vec<Vec<u8>>),
    Dim(u64, u64),
    Data(u64, u64),
    Dir(bool),
}
struct Blocco {
    nega: bool,
    una_di: Vec<Cond>,
}
pub struct Query {
    blocchi: Vec<Blocco>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Colonna {
    Nome,
    Percorso,
    Tipo,
    Dimensione,
    Spazio,
    Data,
    Creato,
}
impl Colonna {
    pub const TUTTE: [Colonna; 7] =
        [Colonna::Nome, Colonna::Percorso, Colonna::Tipo, Colonna::Dimensione, Colonna::Spazio, Colonna::Data, Colonna::Creato];
    pub fn titolo(self) -> &'static str {
        match self {
            Colonna::Nome => "Name",
            Colonna::Percorso => "Path",
            Colonna::Tipo => "Type",
            Colonna::Dimensione => "Size",
            Colonna::Spazio => "Size on disk",
            Colonna::Data => "Date modified",
            Colonna::Creato => "Date created",
        }
    }
    /// Nome con cui la colonna è salvata in `impostazioni.json`: non si traduce e non cambia mai.
    pub fn salvata(self) -> &'static str {
        match self {
            Colonna::Nome => "Nome",
            Colonna::Percorso => "Percorso",
            Colonna::Tipo => "Tipo",
            Colonna::Dimensione => "Dimensione",
            Colonna::Spazio => "Spazio su disco",
            Colonna::Data => "Data di modifica",
            Colonna::Creato => "Data di creazione",
        }
    }
    /// I testi partono dalla A, pesi e date dal più grande e dal più recente.
    pub fn cresce_di_solito(self) -> bool {
        matches!(self, Colonna::Nome | Colonna::Percorso | Colonna::Tipo)
    }
    fn chiave(self, ix: &Indice, i: u32) -> u64 {
        let v = &ix.voci[i as usize];
        match self {
            Colonna::Nome => ix.rango_nome[i as usize] as u64,
            Colonna::Percorso => ix.rango_percorso[i as usize] as u64,
            Colonna::Tipo if v.dir() => 0,
            Colonna::Tipo => {
                // bastano i primi 8 byte dell'estensione, già in ordine alfabetico
                let mut b = [0u8; 8];
                let e = estensione(ix.minuscolo(i));
                let n = e.len().min(8);
                b[..n].copy_from_slice(&e[..n]);
                u64::from_be_bytes(b).max(1)
            }
            Colonna::Dimensione => v.size,
            Colonna::Spazio => v.alloc,
            Colonna::Data => v.mtime,
            Colonna::Creato => v.ctime,
        }
    }
}

/// Come ordinare i risultati: un criterio, un eventuale secondo a parità del primo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ordine {
    pub per: Colonna,
    pub cresce: bool,
    pub poi: Option<(Colonna, bool)>,
    pub cartelle_prima: bool,
}
impl Default for Ordine {
    fn default() -> Self {
        Ordine { per: Colonna::Nome, cresce: true, poi: None, cartelle_prima: false }
    }
}
impl Ordine {
    pub fn solo(per: Colonna, cresce: bool) -> Self {
        Ordine { per, cresce, ..Default::default() }
    }
    fn applica(&self, ix: &Indice, r: Vec<u32>) -> Vec<u32> {
        let k = |c: Colonna, su: bool, i: u32| if su { c.chiave(ix, i) } else { !c.chiave(ix, i) };
        let mut t: Vec<(bool, u64, u64, u32, u32)> = r
            .into_par_iter()
            .map(|i| {
                let dopo = self.cartelle_prima && !ix.voci[i as usize].dir();
                (dopo, k(self.per, self.cresce, i), self.poi.map_or(0, |(c, su)| k(c, su, i)), ix.rango_nome[i as usize], i)
            })
            .collect();
        t.par_sort_unstable();
        t.into_par_iter().map(|x| x.4).collect()
    }
}

pub fn adesso() -> u64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (d.as_secs() + 11_644_473_600) * 10_000_000
}

fn spezza(q: &str) -> Vec<(String, bool)> {
    // (testo, c'erano virgolette); '|' fuori dalle virgolette diventa un pezzo a sé
    let mut out: Vec<(String, bool)> = vec![];
    let (mut cur, mut dentro, mut virg) = (String::new(), false, false);
    let mut chiudi = |cur: &mut String, virg: &mut bool| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), *virg));
        }
        *virg = false;
    };
    for c in q.chars() {
        match c {
            '"' => {
                dentro = !dentro;
                virg = true;
            }
            '|' if !dentro => {
                chiudi(&mut cur, &mut virg);
                cur.push('|');
                chiudi(&mut cur, &mut virg);
            }
            c if c.is_whitespace() && !dentro => chiudi(&mut cur, &mut virg),
            c => cur.push(c),
        }
    }
    chiudi(&mut cur, &mut virg);
    out
}

fn dimensione(s: &str) -> Option<u64> {
    let s = s.trim();
    let k = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(s.len());
    let n: f64 = s[..k].replace(',', ".").parse().ok()?;
    let m = match s[k..].trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1024.0,
        "m" | "mb" => 1048576.0,
        "g" | "gb" => 1073741824.0,
        "t" | "tb" => 1099511627776.0,
        _ => return None,
    };
    Some((n * m) as u64)
}

fn cond(t: &str, virgolette: bool) -> Option<Cond> {
    let t = t.to_lowercase();
    if !virgolette || t.starts_with("ext:") {
        if let Some((chi, val)) = t.split_once(':') {
            match chi {
                "ext" | "est" => {
                    return Some(Cond::Est(
                        val.split([';', ',']).map(|e| e.trim().trim_start_matches('.').as_bytes().to_vec()).filter(|e| !e.is_empty()).collect(),
                    ));
                }
                "size" | "dim" => {
                    let r = if let Some(v) = val.strip_prefix(">=") {
                        (dimensione(v)?, u64::MAX)
                    } else if let Some(v) = val.strip_prefix('>') {
                        (dimensione(v)?.saturating_add(1), u64::MAX)
                    } else if let Some(v) = val.strip_prefix("<=") {
                        (0, dimensione(v)?)
                    } else if let Some(v) = val.strip_prefix('<') {
                        (0, dimensione(v)?.saturating_sub(1))
                    } else if let Some((a, b)) = val.split_once("..") {
                        (dimensione(a)?, dimensione(b)?)
                    } else {
                        (dimensione(val)?, dimensione(val)?)
                    };
                    return Some(Cond::Dim(r.0, r.1));
                }
                "dm" => {
                    let vecchi = val.starts_with('>');
                    let g: u64 = val.trim_start_matches(['>', '<']).trim_end_matches('g').parse().ok()?;
                    let limite = adesso().saturating_sub(g.saturating_mul(864_000_000_000));
                    return Some(if vecchi { Cond::Data(1, limite) } else { Cond::Data(limite, u64::MAX) });
                }
                "file" if val.is_empty() => return Some(Cond::Dir(false)),
                "cartella" | "folder" if val.is_empty() => return Some(Cond::Dir(true)),
                _ => {}
            }
        }
    }
    let t = t.replace('/', "\\");
    if t.is_empty() {
        return None;
    }
    if !virgolette && t.contains(['*', '?']) {
        return Some(Cond::Modello(t.as_bytes().to_vec(), t.contains('\\')));
    }
    let f = Finder::new(t.as_bytes()).into_owned();
    Some(if t.contains('\\') { Cond::Percorso(f) } else { Cond::Nome(f, t.len()) })
}

impl Query {
    pub fn nuova(q: &str) -> Query {
        let mut blocchi: Vec<Blocco> = vec![];
        let mut oppure = false;
        for (t, v) in spezza(q) {
            if t == "|" && !v {
                oppure = true;
                continue;
            }
            let (nega, t) = match t.strip_prefix('!') {
                Some(r) if !r.is_empty() => (true, r.to_string()),
                _ => (false, t),
            };
            let Some(c) = cond(&t, v) else { continue };
            match blocchi.last_mut() {
                Some(b) if oppure && !nega && !b.nega => b.una_di.push(c),
                _ => blocchi.push(Blocco { nega, una_di: vec![c] }),
            }
            oppure = false;
        }
        Query { blocchi }
    }
}

/// `*` = qualsiasi testo, `?` = un carattere; deve corrispondere tutto il nome.
/// Lavora sui byte UTF-8: solo `?` deve sapere quanto è lungo un carattere.
fn modello(m: &[u8], s: &[u8]) -> bool {
    let (mut i, mut j, mut stella, mut segno) = (0, 0, None, 0);
    while i < s.len() {
        if j < m.len() && m[j] == b'*' {
            stella = Some(j);
            segno = i;
            j += 1;
        } else if j < m.len() && m[j] == b'?' && s[i] & 0xC0 != 0x80 {
            i += 1;
            while i < s.len() && s[i] & 0xC0 == 0x80 {
                i += 1;
            }
            j += 1;
        } else if j < m.len() && m[j] == s[i] {
            i += 1;
            j += 1;
        } else if let Some(k) = stella {
            j = k + 1;
            segno += 1;
            i = segno;
        } else {
            return false;
        }
    }
    m[j..].iter().all(|c| *c == b'*')
}

pub fn estensione(nome: &[u8]) -> &[u8] {
    match memchr::memrchr(b'.', nome) {
        Some(k) if k > 0 => &nome[k + 1..],
        _ => b"",
    }
}

#[derive(Default)]
struct Appoggio {
    percorso: Vec<u8>,
    pila: Vec<u32>,
    pronto: bool,
}

impl Cond {
    fn vale(&self, ix: &Indice, i: u32, a: &mut Appoggio) -> bool {
        let v = &ix.voci[i as usize];
        let perc = |a: &mut Appoggio| {
            if !a.pronto {
                ix.percorso_min(i, &mut a.percorso, &mut a.pila);
                a.pronto = true;
            }
        };
        match self {
            Cond::Nome(f, _) => f.find(ix.minuscolo(i)).is_some(),
            Cond::Percorso(f) => {
                perc(a);
                f.find(&a.percorso).is_some()
            }
            Cond::Modello(m, false) => modello(m, ix.minuscolo(i)),
            Cond::Modello(m, true) => {
                perc(a);
                modello(m, &a.percorso)
            }
            Cond::Est(l) => !v.dir() && l.iter().any(|e| e == estensione(ix.minuscolo(i))),
            Cond::Dim(da, fino) => !v.dir() && v.size >= *da && v.size <= *fino,
            Cond::Data(da, fino) => v.mtime >= *da && v.mtime <= *fino,
            Cond::Dir(d) => v.dir() == *d,
        }
    }
}

/// Restituisce None se nel frattempo è partita una ricerca più nuova.
pub fn cerca(ix: &Indice, q: &Query, ord: &Ordine, turno: u64, ultima: &AtomicU64) -> Option<Vec<u32>> {
    let n = ix.voci.len();
    const PEZZO: usize = 32768;
    let superata = || ultima.load(Ordering::Relaxed) != turno;
    // La parola più lunga e obbligatoria si cerca su tutto il testo in una volta sola.
    let guida = q
        .blocchi
        .iter()
        .enumerate()
        .filter_map(|(k, b)| match (&b.una_di[..], b.nega) {
            ([Cond::Nome(f, l)], false) => Some((k, f, *l)),
            _ => None,
        })
        .max_by_key(|x| x.2);
    let parti: Vec<Vec<u32>> = (0..n.div_ceil(PEZZO))
        .into_par_iter()
        .map(|p| {
            let mut out = vec![];
            if superata() {
                return out;
            }
            let (a, b) = (p * PEZZO, ((p + 1) * PEZZO).min(n));
            let mut app = Appoggio::default();
            let salta = guida.map(|g| g.0);
            let mut prova = |i: usize| {
                if ix.voci[i].flag & (F_ORFANO | F_NTFS) != 0 {
                    return;
                }
                app.pronto = false;
                let ok = q
                    .blocchi
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| Some(*k) != salta)
                    .all(|(_, bl)| bl.una_di.iter().any(|c| c.vale(ix, i as u32, &mut app)) != bl.nega);
                if ok {
                    out.push(i as u32);
                }
            };
            if let Some((_, f, _)) = guida {
                let da = ix.voci[a].min as usize;
                let fino = ix.voci.get(b).map_or(ix.minuscoli.len(), |v| v.min as usize);
                let testo = &ix.minuscoli[da..fino];
                let (mut pos, mut i) = (0, a);
                while let Some(k) = f.find(&testo[pos..]) {
                    let ass = (da + pos + k) as u32;
                    // salta avanti fino alla voce che contiene la posizione trovata
                    let resto = &ix.voci[i..b];
                    let mut passo = 1;
                    while passo < resto.len() && resto[passo].min <= ass {
                        passo *= 2;
                    }
                    let lim = passo.min(resto.len());
                    i += resto[..lim].partition_point(|v| v.min <= ass) - 1;
                    prova(i);
                    i += 1;
                    if i >= b {
                        break;
                    }
                    pos = ix.voci[i].min as usize - da;
                }
            } else {
                (a..b).for_each(&mut prova);
            }
            out
        })
        .collect();
    if superata() {
        return None;
    }
    let r = ord.applica(ix, parti.concat());
    (!superata()).then_some(r)
}

#[cfg(test)]
mod prove {
    use super::*;
    fn m(a: &str, b: &str) -> bool {
        modello(a.as_bytes(), b.as_bytes())
    }
    #[test]
    fn modelli() {
        assert!(m("*.pdf", "a.b.pdf") && !m("*.pdf", "a.pdf.txt") && m("a?c*", "abcdef") && m("*", "") && m("*à*", "città"));
        assert!(!m("a", "ab") && m("*ab*ab", "abxabab"));
        assert!(m("citt?", "città") && m("??", "日本") && !m("?", "日本") && m("*?.txt", "è.txt") && !m("*?.txt", ".txt"));
    }
    #[test]
    fn dimensioni() {
        assert_eq!(dimensione("1,5gb"), Some(1610612736));
        assert_eq!(dimensione("10 mb"), Some(10485760));
        assert_eq!(dimensione("abc"), None);
        assert_eq!(estensione(b".gitignore"), b"");
    }
    #[test]
    fn ordini() {
        let d = std::env::temp_dir().join(format!("tt_ordini_{}", std::process::id()));
        std::fs::create_dir_all(d.join("Zeta")).unwrap();
        for (n, k) in [("b.txt", 5), ("A.pdf", 9), ("c.pdf", 5), ("senza", 1)] {
            std::fs::write(d.join(n), vec![0u8; k]).unwrap();
        }
        let mut ix = Indice::default();
        ix.aggiungi_cartelle("C:", &d, &|_| {});
        ix.completa();
        std::fs::remove_dir_all(&d).unwrap();
        let prova = |o: Ordine| -> Vec<String> {
            let g = AtomicU64::new(0);
            cerca(&ix, &Query::nuova(""), &o, 0, &g).unwrap().into_iter().map(|i| ix.nome(i).to_string()).filter(|n| n != "C:").collect()
        };
        assert_eq!(prova(Ordine::solo(Colonna::Nome, true)), ["A.pdf", "b.txt", "c.pdf", "senza", "Zeta"]);
        assert_eq!(prova(Ordine { cartelle_prima: true, ..Ordine::solo(Colonna::Nome, false) }), ["Zeta", "senza", "c.pdf", "b.txt", "A.pdf"]);
        // a parità di dimensione resta l'ordine alfabetico, anche al contrario
        assert_eq!(prova(Ordine::solo(Colonna::Dimensione, false)), ["A.pdf", "b.txt", "c.pdf", "senza", "Zeta"]);
        let o = Ordine { poi: Some((Colonna::Dimensione, true)), ..Ordine::solo(Colonna::Tipo, true) };
        assert_eq!(prova(o), ["Zeta", "senza", "c.pdf", "A.pdf", "b.txt"]);
    }
}
