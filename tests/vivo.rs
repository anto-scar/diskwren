//! Prove dell'indice che si aggiorna da solo, su un disco NTFS finto che cambia nel tempo.
//! Non toccano nessun file: girano anche con `cargo test` da solo.
use diskwren::indice::*;
use diskwren::mft::{DalSistema, Fonte, LeggiA, ripara};
use diskwren::ricerca::{Colonna, Ordine, Query, cerca};
use diskwren::vivo::{self, *};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "comune/ntfs.rs"]
mod ntfs;
use ntfs::*;

/// Un file o una cartella del disco finto. Cartella 5 = radice.
#[derive(Clone)]
struct Oggetto {
    dir: bool,
    nomi: Vec<(u32, String)>,
    size: u64,
    cluster: u64,
    ora: u64,
    /// Record di estensione che tiene l'ultima parte dei dati.
    estensione: Option<u32>,
}
/// Il disco finto: ciò che esiste ora, e quante volte ogni record è stato usato.
#[derive(Clone, Default)]
struct Disco {
    vivi: BTreeMap<u32, Oggetto>,
    seq: BTreeMap<u32, u16>,
    ora: u64,
    eventi: Vec<Evento>,
}
const POSTI: u32 = 120;

impl Disco {
    fn rif(&self, rec: u32) -> u64 {
        if rec == 5 { RADICE } else { rec as u64 | (self.seq.get(&rec).copied().unwrap_or(0) as u64) << 48 }
    }
    fn evento(&mut self, rec: u32, cartella: u32, motivo: u32) {
        self.ora += 1;
        let e = Evento { file: self.rif(rec), cartella: self.rif(cartella), motivo };
        self.eventi.push(e);
        // Windows aggiorna anche la data della cartella, ma il journal non lo dice
        if motivo != DATI && let Some(c) = self.vivi.get_mut(&cartella) {
            c.ora = self.ora;
        }
        if let Some(f) = self.vivi.get_mut(&rec) {
            f.ora = self.ora;
        }
    }
    fn posto(&self) -> Option<u32> {
        let usati: Vec<u32> = self.vivi.values().filter_map(|o| o.estensione).collect();
        (24..POSTI).find(|r| !self.vivi.contains_key(r) && !usati.contains(r))
    }
    fn crea(&mut self, padre: u32, nome: &str, dir: bool, size: u64) -> u32 {
        let r = self.posto().expect("disco finto pieno");
        *self.seq.entry(r).or_default() += 1;
        let o = Oggetto { dir, nomi: vec![(padre, nome.into())], size, cluster: size.div_ceil(4096), ora: 0, estensione: None };
        self.vivi.insert(r, o);
        self.evento(r, padre, CREATO);
        r
    }
    /// L'evento parte quando il file non c'è già più, come quando si legge in ritardo.
    fn elimina(&mut self, rec: u32) {
        let o = self.vivi.remove(&rec).unwrap();
        for (p, _) in o.nomi {
            self.evento(rec, p, ELIMINATO);
        }
    }
    fn sposta(&mut self, rec: u32, k: usize, padre: u32, nome: &str) {
        let prima = std::mem::replace(&mut self.vivi.get_mut(&rec).unwrap().nomi[k], (padre, nome.into()));
        self.evento(rec, prima.0, RINOMINATO);
        self.evento(rec, padre, RINOMINATO);
    }
    fn scrivi(&mut self, rec: u32, size: u64) {
        let o = self.vivi.get_mut(&rec).unwrap();
        (o.size, o.cluster) = (size, size.div_ceil(4096));
        let p = o.nomi[0].0;
        self.evento(rec, p, DATI);
    }
    fn dentro(&self, mut c: u32, di: u32) -> bool {
        while c != 5 {
            if c == di {
                return true;
            }
            c = self.vivi[&c].nomi[0].0;
        }
        false
    }

    fn immagine(&self) -> Memoria {
        let mut v = vec![(POSTI as usize - 1, vec![0; REC])];
        for (r, s) in &self.seq {
            v.push((*r as usize, record(*s, 0, 0, &[]))); // libero, ma con la sua sequenza
        }
        for (r, o) in &self.vivi {
            let mut a = vec![date(1000 + *r as u64, o.ora, if o.dir { 0x10 } else { 0x20 })];
            a.extend(o.nomi.iter().map(|(p, n)| nome(self.rif(*p), n)));
            if !o.dir {
                a.push(if o.cluster == 0 { residente(0x80, "", b"") } else { altrove(0x80, "", 0, o.size, &[(Some(500 + *r as u64), o.cluster)]) });
            }
            numera(&mut a);
            if let Some(e) = o.estensione {
                let mut b = [altrove(0x80, "", o.cluster, 0, &[(Some(3000), 7)])];
                numera(&mut b);
                a.insert(1, residente(0x20, "", &elenco(&[(self.rif(*r), &a), (rif(e as u64), &b)])));
                v.push((e as usize, record(1, USATO, self.rif(*r), &b)));
            }
            v.push((*r as usize, record(self.seq[r], if o.dir { CARTELLA } else { USATO }, 0, &a)));
        }
        ntfs::Volume::nuovo(&v).immagine()
    }
}

/// Lo stesso disco visto come lo dà Windows: un record alla volta e gli eventi nuovi.
#[derive(Clone, Default)]
struct Finto(Arc<Mutex<Stato>>);
#[derive(Default)]
struct Stato {
    m: Vec<u8>,
    eventi: Vec<Evento>,
    perso: bool,
    /// Letture che devono fallire.
    guasti: u32,
    /// Il disco è rimasto indietro: i record Windows li dà aggiornati, il resto no.
    indietro: Option<Vec<u8>>,
    /// Ciò che risponde il sistema se gli si chiede di un file.
    risposta: Option<DalSistema>,
}
impl Finto {
    fn mostra(&self, d: &mut Disco) {
        let mut s = self.0.lock().unwrap();
        s.m = d.immagine().0;
        s.eventi.append(&mut d.eventi);
    }
}
impl LeggiA for Finto {
    fn leggi_a(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let s = self.0.lock().unwrap();
        Memoria(s.indietro.as_ref().unwrap_or(&s.m).clone()).leggi_a(off, buf)
    }
}
impl Fonte for Finto {
    fn misure(&self) -> (u64, u64) {
        (CLUSTER as u64, self.0.lock().unwrap().m.len() as u64)
    }
    fn dal_sistema(&self, _: u64) -> Option<DalSistema> {
        self.0.lock().unwrap().risposta.clone()
    }
    fn record(&self, n: u64) -> io::Result<Option<Vec<u8>>> {
        let mut s = self.0.lock().unwrap();
        if s.guasti > 0 {
            s.guasti -= 1;
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let o = LCN as usize * CLUSTER + n as usize * REC;
        let mut r = s.m[o..o + REC].to_vec();
        ripara(&mut r);
        Ok(Some(r).filter(|r| r[0x16] & 1 != 0))
    }
}
/// Su file veri (in una cartella temporanea): quello che risponde Windows deve essere giusto.
#[cfg(windows)]
#[test]
fn nomi_e_pesi_chiesti_a_windows() {
    use diskwren::sistema::{apri_cartella, dal_numero, numero};
    use std::fs;
    let base = std::env::temp_dir().join(format!("diskwren-nomi-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let p = |n: &str| base.join(n);
    fs::create_dir(p("altra")).unwrap();
    fs::write(p("altra\\vero.txt"), vec![7; 5_000_000]).unwrap();
    let cart = |n: &str| numero(&apri_cartella(p(n).to_str().unwrap()).unwrap()).unwrap();
    let (qui, altra) = (cart(""), cart("altra"));
    let radice = apri_cartella(&format!("{}\\", &base.to_str().unwrap()[..2])).unwrap();
    let rif = numero(&fs::File::open(p("altra\\vero.txt")).unwrap()).unwrap();
    let link = |k: usize| p(&format!("perché un altro nome abbastanza lungo dello stesso file {k}"));
    let chiedi = |rif| {
        let mut r = dal_numero(&radice, rif, 4096).unwrap();
        r.0.sort();
        r
    };
    let spazio = 5_000_000u64.next_multiple_of(4096);
    let uno = vec![(altra, "vero.txt".to_string())];
    assert_eq!(chiedi(rif), (uno.clone(), 5_000_000, spazio));
    (0..500).for_each(|k| fs::hard_link(p("altra\\vero.txt"), link(k)).unwrap());
    let mut tutti: Vec<_> = (0..500).map(|k| (qui, link(k).file_name().unwrap().to_str().unwrap().to_string())).chain(uno.clone()).collect();
    tutti.sort();
    assert_eq!(chiedi(rif), (tutti, 5_000_000, spazio));
    (0..500).for_each(|k| fs::remove_file(link(k)).unwrap());
    assert_eq!(chiedi(rif), (uno, 5_000_000, spazio));
    // un secondo flusso conta nello spazio ma non nella dimensione; un file minuscolo non occupa nulla
    fs::write(p("altra\\vero.txt:altro"), vec![1; 10_000]).unwrap();
    assert_eq!((chiedi(rif).1, chiedi(rif).2), (5_000_000, spazio + 12_288));
    fs::write(p("mini"), b"ciao").unwrap();
    assert_eq!(chiedi(numero(&fs::File::open(p("mini")).unwrap()).unwrap()), (vec![(qui, "mini".into())], 4, 0));
    assert_eq!((chiedi(altra).1, chiedi(altra).2), (0, 0));
    // eliminato: il numero non vale più
    fs::remove_file(p("altra\\vero.txt")).unwrap();
    assert!(dal_numero(&radice, rif, 4096).is_err());
    fs::remove_dir_all(&base).unwrap();
}

impl vivo::Volume for Finto {
    fn nuovi(&mut self) -> io::Result<Vec<Evento>> {
        let mut s = self.0.lock().unwrap();
        if s.perso { Err(io::Error::other("journal")) } else { Ok(std::mem::take(&mut s.eventi)) }
    }
    fn spazio(&self) -> Option<(u64, u64)> {
        Some((123, 456))
    }
}

fn leggi(m: &[u8]) -> (Indice, Origine) {
    let mut ix = Indice::default();
    ix.aggiungi_mft("C:", &Memoria(m.to_vec()), &|_, _| {}).unwrap();
    ix.completa();
    let o = std::mem::take(&mut ix.origine);
    (ix, o)
}
fn motore(d: &mut Disco) -> (Motore, Finto) {
    let f = Finto::default();
    f.mostra(d);
    f.0.lock().unwrap().eventi.clear();
    let (ix, o) = leggi(&d.immagine().0);
    (Motore::nuovo(Arc::new(ix), o, vec![(0, Box::new(f.clone()))]), f)
}

/// Tutto ciò che l'app usa deve essere come in un indice letto da capo.
fn uguale_a_uno_riletto(m: &Motore, d: &Disco, dove: &str) {
    let (b, p) = leggi(&d.immagine().0);
    let a = &m.ix;
    let diversi = a.differenze(&m.origine, &b, &p, Confronto::Tutto);
    let vedi = |x: &Indice, o: &Origine| diversi.iter().map(|k| x.descrivi(o, k.0, k.1, Confronto::Tutto)).collect::<Vec<_>>();
    assert!(diversi.is_empty(), "{dove}: {:#?} / {:#?}", vedi(a, &m.origine), vedi(&b, &p));
    assert_eq!(a.ordine.len(), b.ordine.len(), "{dove}");
    let percorsi = |x: &Indice| x.ordine.iter().map(|&i| x.percorso(i)).collect::<Vec<_>>();
    assert_eq!(percorsi(a), percorsi(&b), "{dove}: ordine per percorso");
    for (k, &i) in a.ordine.iter().enumerate() {
        assert_eq!(a.rango_percorso[i as usize], k as u32);
        assert_eq!(a.trova(&a.percorso(i)), Some(i), "{dove}: {}", a.percorso(i));
        assert_eq!(std::str::from_utf8(a.minuscolo(i)).unwrap(), a.nome(i).to_lowercase());
    }
    let g = AtomicU64::new(0);
    for q in ["", "a", "è", "nuovo", "c\\", "ext:txt", "size:>5kb", "folder:"] {
        let trova = |x: &Indice| {
            let v = cerca(x, &Query::nuova(q), &Ordine::solo(Colonna::Nome, true), 0, &g).unwrap();
            let nomi: Vec<String> = v.iter().map(|&i| x.nome(i).to_lowercase()).collect();
            assert!(nomi.is_sorted(), "{dove}: {q}");
            let mut p: Vec<String> = v.iter().map(|&i| x.percorso(i)).collect();
            p.sort();
            p
        };
        assert_eq!(trova(a), trova(&b), "{dove}: ricerca {q:?}");
    }
    assert_eq!((a.dischi[0].usato, a.dischi[0].totale), (123, 456));
}

#[test]
fn un_cambiamento_alla_volta() {
    let mut d = Disco::default();
    let doc = d.crea(5, "Documenti", true, 0);
    let foto = d.crea(5, "Foto", true, 0);
    let a = d.crea(doc, "a.txt", false, 5000);
    let b = d.crea(doc, "b.txt", false, 100);
    let (mut m, f) = motore(&mut d);
    let fisso = m.ix.trova("C:\\Documenti\\b.txt").unwrap();
    let voce_a = m.ix.trova("C:\\Documenti\\a.txt").unwrap();

    let mut giro = |d: &mut Disco, dove: &str| {
        f.mostra(d);
        m.ascolta().unwrap();
        assert!(m.aggiorna().is_some(), "{dove}: nessun cambiamento visto");
        uguale_a_uno_riletto(&m, d, dove);
        m.ix.clone()
    };
    d.scrivi(a, 9000);
    let ix = giro(&mut d, "cresciuto");
    assert_eq!(ix.voci[ix.trova("C:\\Documenti").unwrap() as usize].size, 9100);
    assert_eq!(ix.trova("C:\\Documenti\\a.txt"), Some(voce_a));

    d.sposta(a, 0, doc, "Perché no.txt");
    assert_eq!(giro(&mut d, "rinominato").trova("C:\\Documenti\\perché no.txt"), Some(voce_a), "un file rinominato resta la stessa voce");
    d.sposta(a, 0, foto, "Perché no.txt");
    assert_eq!(giro(&mut d, "spostato").trova("C:\\Foto\\Perché no.txt"), Some(voce_a));
    d.sposta(doc, 0, foto, "Archivio");
    assert_eq!(giro(&mut d, "cartella spostata col contenuto").trova("C:\\Foto\\Archivio\\b.txt"), Some(fisso));

    // cartella nuova con dentro altre cose nuove, tutto nello stesso giro
    let c = d.crea(5, "Nuova", true, 0);
    let c2 = d.crea(c, "Dentro", true, 0);
    d.crea(c2, "nuovo.txt", false, 7000);
    d.sposta(a, 0, c2, "a.txt");
    assert_eq!(giro(&mut d, "cartelle nuove").trova("C:\\Nuova\\Dentro\\a.txt"), Some(voce_a));

    d.elimina(a);
    let ix = giro(&mut d, "eliminato");
    assert_ne!(ix.voci[voce_a as usize].flag & F_ORFANO, 0);
    assert_eq!(ix.nome(voce_a), "");
    // il record passa a un altro file: il vecchio numero di voce non deve indicare quello nuovo
    assert_eq!(d.crea(5, "altro.txt", false, 10), a);
    let ix = giro(&mut d, "record riusato");
    assert_ne!(ix.trova("C:\\altro.txt"), Some(voce_a));

    d.vivi.get_mut(&b).unwrap().nomi.push((5, "gemello.txt".into()));
    d.evento(b, 5, HARD_LINK);
    let ix = giro(&mut d, "hard link");
    assert_eq!(ix.voci[fisso as usize].flag & (F_PIU_NOMI | F_LINK), F_PIU_NOMI);
    // se ne va il nome principale: il peso passa all'altro
    let p = d.vivi.get_mut(&b).unwrap().nomi.remove(0).0;
    d.evento(b, p, HARD_LINK);
    let ix = giro(&mut d, "hard link tolto");
    let g = ix.voci[ix.trova("C:\\gemello.txt").unwrap() as usize];
    assert_eq!((g.alloc, g.flag), (4096, 0));

    let e = d.crea(5, "video.mp4", false, 40_000);
    giro(&mut d, "file normale");
    d.vivi.get_mut(&e).unwrap().estensione = Some(POSTI - 2);
    d.evento(e, 5, DATI);
    let ix = giro(&mut d, "file diviso su due record");
    assert_eq!(ix.voci[ix.trova("C:\\video.mp4").unwrap() as usize].alloc, 17 * 4096);
}

#[test]
fn creato_ed_eliminato_nello_stesso_giro() {
    let mut d = Disco::default();
    let c = d.crea(5, "c", true, 0);
    let (mut m, f) = motore(&mut d);
    let prima = m.ix.clone();
    let t = d.crea(c, "x.tmp", false, 10);
    d.elimina(t);
    d.vivi.get_mut(&c).unwrap().ora = prima.voci[prima.trova("C:\\c").unwrap() as usize].mtime;
    f.mostra(&mut d);
    m.ascolta().unwrap();
    assert!(m.da_fare() && m.aggiorna().is_none(), "nulla è cambiato");
    assert!(Arc::ptr_eq(&prima, &m.ix) && !m.da_fare());
    // eventi che non riguardano l'indice (permessi) e file interni di NTFS
    f.0.lock().unwrap().eventi = vec![Evento { file: c as u64, cartella: RADICE, motivo: 0x800 }, Evento { file: 9, cartella: RADICE, motivo: DATI }];
    m.ascolta().unwrap();
    assert!(!m.da_fare());
}

#[test]
fn gli_eventi_possono_ripetersi() {
    // la posizione nel journal si prende prima di leggere il disco: i primi eventi parlano di
    // cose già viste, magari di file che nel frattempo sono cambiati ancora
    let mut d = Disco::default();
    let c = d.crea(5, "c", true, 0);
    let a = d.crea(c, "a", false, 10);
    d.sposta(a, 0, 5, "b");
    let via = d.crea(c, "via", false, 10);
    d.elimina(via);
    let tutti = d.eventi.clone();
    let (mut m, f) = motore(&mut d);
    f.0.lock().unwrap().eventi = tutti.iter().chain(&tutti).copied().collect();
    m.ascolta().unwrap();
    assert!(m.aggiorna().is_none());
    // una lettura che fallisce si riprova
    d.scrivi(a, 20_000);
    f.mostra(&mut d);
    f.0.lock().unwrap().guasti = 1;
    m.ascolta().unwrap();
    assert!(m.aggiorna().is_none() && m.da_fare());
    assert!(m.aggiorna().is_some());
    uguale_a_uno_riletto(&m, &d, "dopo un errore");
}

/// Un file con tanti nomi tiene altrove l'elenco dei suoi pezzi, e sul disco può restare a lungo
/// quello vecchio. Se Windows non risponde, finché elenco e record non combaciano vale ciò che si sapeva.
#[test]
fn elenco_non_ancora_scritto() {
    // il file è nel record 30; i nomi in più nel 31, i dati nel 32 (o nel 31 quando i nomi sono pochi)
    let disco = |nomi: usize| {
        let mut a = vec![date(1, 2, 0x20), nome(RADICE, "vero.txt")];
        let mut b: Vec<_> = (0..nomi).map(|k| nome(RADICE, &format!("altro nome {k}"))).collect();
        let mut c = vec![altrove(0x80, "", 0, 9000, &[(Some(60), 3)])];
        for x in [&mut a, &mut b, &mut c] {
            numera(x);
        }
        let dati = if nomi > 0 { 32 } else { 31 };
        let e = elenco(&[(rif(30), &a), (rif(31), &b), (rif(dati), &c)]);
        a.insert(1, altrove(0x20, "", 0, e.len() as u64, &[(Some(50), 1)]));
        let mut v = vec![(30, record(1, USATO, 0, &a)), (dati as usize, record(1, USATO, rif(30), &c)), (39, vec![0; REC])];
        if nomi > 0 {
            v.push((31, record(1, USATO, rif(30), &b)));
        }
        let mut v = ntfs::Volume::nuovo(&v);
        v.extra = vec![(50, e)];
        v.immagine().0
    };
    let (molti, pochi) = (disco(5), disco(0));
    let evento = Evento { file: rif(30), cartella: RADICE, motivo: HARD_LINK };
    for (da, a, quanti) in [(&molti, &pochi, 1), (&pochi, &molti, 6)] {
        let f = Finto::default();
        *f.0.lock().unwrap() = Stato { m: a.clone(), eventi: vec![evento], indietro: Some(da.clone()), ..Default::default() };
        let (ix, o) = leggi(da);
        let mut m = Motore::nuovo(Arc::new(ix), o, vec![(0, Box::new(f.clone()))]);
        let prima = m.ix.clone();
        for _ in 0..20 {
            m.ascolta().unwrap();
            assert!(m.aggiorna().is_none() && m.da_fare() && Arc::ptr_eq(&prima, &m.ix), "l'elenco è ancora quello vecchio");
        }
        f.0.lock().unwrap().indietro = None;
        let ix = m.aggiorna().expect("ora l'elenco è giusto");
        assert!(!m.da_fare());
        assert_eq!(ix.ordine.len() - 1, leggi(a).0.ordine.len() - 1);
        assert_eq!(ix.descrivi(&m.origine, 0, 30, Confronto::Tutto).0.len(), quanti);
        let x = ix.voci[ix.trova("C:\\vero.txt").unwrap() as usize];
        assert_eq!((x.size, x.alloc), (9000, 3 * 4096));
        let giusto = |m: &Motore| m.ix.differenze(&m.origine, &leggi(a).0, &leggi(a).1, Confronto::Tutto).is_empty();
        assert!(giusto(&m));

        // se invece Windows risponde, non serve aspettare
        let (ix, o) = leggi(da);
        let nomi = std::iter::once("vero.txt".to_string()).chain((0..quanti - 1).map(|k| format!("altro nome {k}"))).map(|n| (RADICE, n)).collect();
        *f.0.lock().unwrap() = Stato { m: a.clone(), eventi: vec![evento], indietro: Some(da.clone()), risposta: Some((nomi, 9000, 3 * 4096)), ..Default::default() };
        let mut m = Motore::nuovo(Arc::new(ix), o, vec![(0, Box::new(f.clone()))]);
        m.ascolta().unwrap();
        assert!(m.aggiorna().is_some() && !m.da_fare() && giusto(&m));
    }
}

/// Centinaia di cambiamenti a caso (sempre gli stessi), con i record riusati di continuo.
#[test]
fn cambiamenti_a_caso() {
    for partenza in 1..=6u64 {
        let mut seme = partenza.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut caso = move |n: usize| {
            seme ^= seme << 13;
            seme ^= seme >> 7;
            seme ^= seme << 17;
            (seme >> 16) as usize % n.max(1)
        };
        let nomi = ["a", "Àncora", "nuovo.txt", "B.TXT", "日本", "zeta.bin", "c", "Perché", "x y.txt", "🐦"];
        let mut d = Disco::default();
        for _ in 0..20 {
            let cart: Vec<u32> = std::iter::once(5).chain(d.vivi.iter().filter(|o| o.1.dir).map(|o| *o.0)).collect();
            let k = d.vivi.len();
            d.crea(cart[caso(cart.len())], &format!("{} {k}", nomi[caso(nomi.len())]), caso(3) == 0, caso(30_000) as u64);
        }
        let (mut m, f) = motore(&mut d);
        // con 0 i numeri delle voci si riusano subito, con 1000 mai: devono funzionare entrambi
        m.origine.riposo = [0, 3, 1000][partenza as usize % 3];
        for giro in 0..120 {
            for _ in 0..1 + caso(8) {
                let cart: Vec<u32> = std::iter::once(5).chain(d.vivi.iter().filter(|o| o.1.dir).map(|o| *o.0)).collect();
                let tutti: Vec<u32> = d.vivi.keys().copied().collect();
                let (c, x) = (cart[caso(cart.len())], tutti.get(caso(tutti.len())).copied());
                let n = format!("{} {giro}_{}", nomi[caso(nomi.len())], d.ora);
                let dir = x.is_some_and(|x| d.vivi[&x].dir);
                match (caso(10), x) {
                    (0..=3, _) if d.vivi.len() < 70 => {
                        d.crea(c, &n, caso(4) == 0, caso(30_000) as u64);
                    }
                    (4 | 5, Some(x)) if !dir || !d.vivi.values().any(|o| o.nomi.iter().any(|p| p.0 == x)) => d.elimina(x),
                    (6 | 7, Some(x)) if !dir || !d.dentro(c, x) => {
                        let k = caso(d.vivi[&x].nomi.len());
                        d.sposta(x, k, c, &n);
                    }
                    (8, Some(x)) if !dir => d.scrivi(x, caso(60_000) as u64),
                    (9, Some(x)) if !dir => {
                        let o = d.vivi.get_mut(&x).unwrap();
                        let p = if o.nomi.len() < 3 { o.nomi.push((c, n)); c } else { o.nomi.remove(caso(3)).0 };
                        d.evento(x, p, HARD_LINK);
                    }
                    _ => {}
                }
            }
            f.mostra(&mut d);
            m.ascolta().unwrap();
            m.aggiorna();
            if m.ix.dischi[0].totale > 0 {
                uguale_a_uno_riletto(&m, &d, &format!("partenza {partenza}, giro {giro}"));
            }
        }
        // i posti dei file eliminati si riusano: l'indice non cresce per sempre
        if m.origine.riposo == 0 {
            assert!(m.ix.voci.len() < 250, "{} voci", m.ix.voci.len());
        }
    }
}

/// Un disco letto dalla MFT accanto a uno letto cartella per cartella, che non si segue.
#[test]
fn due_dischi() {
    let mut d = Disco::default();
    let a = d.crea(5, "a.txt", false, 10);
    let f = Finto::default();
    f.mostra(&mut d);
    let mut ix = Indice::default();
    let dati = format!("{}\\tests\\dati", env!("CARGO_MANIFEST_DIR"));
    ix.aggiungi_cartelle("X:", std::path::Path::new(&dati.replace('\\', "/")), &|_| {});
    ix.aggiungi_mft("C:", &d.immagine(), &|_, _| {}).unwrap();
    ix.completa();
    let o = std::mem::take(&mut ix.origine);
    let peso = ix.voci[ix.trova("X:").unwrap() as usize].size;
    assert!(peso > 0);
    let mut m = Motore::nuovo(Arc::new(ix), o, vec![(1, Box::new(f.clone()))]);
    f.0.lock().unwrap().eventi.clear();
    d.sposta(a, 0, 5, "b.txt");
    d.crea(5, "c", true, 0);
    f.mostra(&mut d);
    m.ascolta().unwrap();
    let ix = m.aggiorna().unwrap();
    assert!(ix.trova("C:\\b.txt").is_some() && ix.trova("C:\\c").is_some() && ix.trova("C:\\a.txt").is_none());
    assert!(ix.trova("X:\\set.7z").is_some());
    assert_eq!(ix.voci[ix.trova("X:").unwrap() as usize].size, peso);
}

#[test]
fn righe_del_journal() {
    let riga = |versione: u16, file: u64, motivo: u32| {
        let mut r = vec![0u8; 0x48];
        metti(&mut r, 0, &0x48u32.to_le_bytes());
        metti(&mut r, 4, &versione.to_le_bytes());
        metti(&mut r, 8, &file.to_le_bytes());
        metti(&mut r, 0x10, &RADICE.to_le_bytes());
        metti(&mut r, 0x28, &motivo.to_le_bytes());
        r
    };
    let mut b = 777i64.to_le_bytes().to_vec();
    b.extend(riga(2, 40, CREATO));
    b.extend(riga(3, 41, CREATO)); // altra versione: si salta senza fermarsi
    b.extend(riga(2, 42, DATI));
    let attesi = [Evento { file: 40, cartella: RADICE, motivo: CREATO }, Evento { file: 42, cartella: RADICE, motivo: DATI }];
    assert_eq!(eventi(&b), (777, attesi.to_vec()));
    // tagliato in qualsiasi punto o con lunghezze assurde: mai un errore interno
    for n in 0..b.len() {
        assert!(eventi(&b[..n]).1.len() <= 2);
    }
    for l in [0u32, 1, 0x3B, u32::MAX] {
        metti(&mut b, 8, &l.to_le_bytes());
        assert!(eventi(&b).1.is_empty());
    }
}

#[test]
fn il_filo_aspetta_la_conferma() {
    let mut d = Disco::default();
    let a = d.crea(5, "a", false, 10);
    let (m, f) = motore(&mut d);
    let (tx, rx) = channel();
    let v = segui(m, Duration::from_millis(20), move |n| drop(tx.send(n)));
    let aspetta = Duration::from_secs(10);
    let nuovo = |d: &mut Disco, s: u64| {
        d.scrivi(a, s);
        f.mostra(d);
    };
    let size = |n: Notizia| match n {
        Notizia::Nuovo(ix) => ix.voci[ix.trova("C:\\a").unwrap() as usize].size,
        _ => panic!("atteso un indice nuovo"),
    };
    nuovo(&mut d, 5000);
    assert_eq!(size(rx.recv_timeout(aspetta).unwrap()), 5000);
    // senza conferma si accumula e basta
    nuovo(&mut d, 6000);
    nuovo(&mut d, 7000);
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    v.ricevuto();
    v.subito();
    assert_eq!(size(rx.recv_timeout(aspetta).unwrap()), 7000);
    // il journal non basta più: lo dice una volta sola e si ferma
    f.0.lock().unwrap().perso = true;
    assert!(matches!(rx.recv_timeout(aspetta).unwrap(), Notizia::Perso(_)));
    assert!(rx.recv_timeout(aspetta).is_err(), "il filo doveva finire");
}

#[test]
fn il_filo_si_ferma_quando_non_serve() {
    let mut d = Disco::default();
    d.crea(5, "a", false, 10);
    let (m, _f) = motore(&mut d);
    let (tx, rx) = channel::<()>();
    let v = segui(m, Duration::from_secs(60), move |_| { let _ = tx.send(()); });
    drop(v);
    // il canale si chiude solo quando il filo lascia ciò che teneva
    assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
}
