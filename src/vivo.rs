//! Tiene l'indice aggiornato mentre i file cambiano.
//!
//! Il journal USN di NTFS dice soltanto *quali* file sono cambiati; com'è ora ciascuno si rilegge
//! dalla MFT. Così non contano né l'ordine né le ripetizioni degli eventi, e si può partire da una
//! posizione del journal presa prima di leggere il disco. Qui si legge e basta.
use crate::indice::{Cambio, Indice, Origine};
use crate::mft::{Fonte, SOLO_RECORD, leggi_uno};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Tempo minimo tra due aggiornamenti.
pub const PAUSA: Duration = Duration::from_secs(2);
/// Ogni quanto si guarda se il journal ha novità.
const GIRO: Duration = Duration::from_millis(500);
/// Dopo almeno 10 minuti di aggiornamenti il numero di un file eliminato si può riusare.
const RIPOSO: u32 = 300;
/// Quanto si riprova a leggere un file prima di prendere quel che c'è.
const PAZIENZA: Duration = Duration::from_secs(60);
/// I primi record sono di NTFS e non cambiano mai nome.
const PRIMO: u32 = 24;

/// Una riga del journal.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Evento {
    pub file: u64,
    pub cartella: u64,
    pub motivo: u32,
}
pub const CREATO: u32 = 0x100;
pub const ELIMINATO: u32 = 0x200;
pub const DATI: u32 = 0x2;
pub const RINOMINATO: u32 = 0x1000 | 0x2000;
pub const HARD_LINK: u32 = 0x1_0000;
/// Cambiano il contenuto di una cartella, quindi anche la sua data.
const NELLA_CARTELLA: u32 = CREATO | ELIMINATO | RINOMINATO | HARD_LINK;
/// Ciò che si vede nell'indice: dati (anche dei flussi), nomi, date, compressione, collegamenti.
/// Restano fuori permessi, indicizzazione e attributi estesi.
pub const UTILI: u32 = 0x77 | NELLA_CARTELLA | 0x8000 | 0x2_0000 | 0x10_0000 | 0x20_0000;

/// Legge la risposta di Windows: la prossima posizione e gli eventi (record di versione 2).
pub fn eventi(b: &[u8]) -> (i64, Vec<Evento>) {
    let u32a = |o: usize| b.get(o..o + 4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes);
    let u64a = |o: usize| b.get(o..o + 8).and_then(|x| x.try_into().ok()).map(u64::from_le_bytes);
    let mut out = vec![];
    let mut o = 8;
    while let (Some(lun), Some(versione)) = (u32a(o), u32a(o + 4)) {
        if lun < 0x3C || o + lun as usize > b.len() {
            break;
        }
        if let (2, Some(file), Some(cartella), Some(motivo)) = (versione & 0xFFFF, u64a(o + 8), u64a(o + 0x10), u32a(o + 0x28)) {
            out.push(Evento { file, cartella, motivo });
        }
        o += lun as usize;
    }
    (u64a(0).unwrap_or(0) as i64, out)
}

/// Un disco di cui si possono seguire i cambiamenti.
pub trait Volume: Fonte + Send {
    /// Eventi dall'ultima chiamata. Err = se n'è perso qualcuno, il disco va riletto.
    fn nuovi(&mut self) -> io::Result<Vec<Evento>>;
    /// (spazio usato, totale)
    fn spazio(&self) -> Option<(u64, u64)>;
}

/// L'indice con ciò che serve per aggiornarlo.
pub struct Motore {
    pub ix: Arc<Indice>,
    pub origine: Origine,
    /// (posizione in `Indice::dischi`, volume)
    volumi: Vec<(u8, Box<dyn Volume>)>,
    /// Record da rileggere, e da quando non ci si riesce.
    attesi: HashMap<(u8, u32), Option<Instant>>,
    /// Quante riletture si sono dovute rimandare.
    pub rimandate: u64,
}

impl Motore {
    /// `origine` è quella tolta dall'indice, `volumi` quelli aperti *prima* di leggerlo.
    pub fn nuovo(ix: Arc<Indice>, mut origine: Origine, volumi: Vec<(u8, Box<dyn Volume>)>) -> Self {
        origine.riposo = RIPOSO;
        Motore { ix, origine, volumi, attesi: HashMap::new(), rimandate: 0 }
    }

    /// Prende nota di ciò che è cambiato. Costa pochissimo.
    pub fn ascolta(&mut self) -> io::Result<()> {
        for (d, v) in &mut self.volumi {
            for e in v.nuovi()? {
                if e.motivo & UTILI == 0 {
                    continue;
                }
                let anche = if e.motivo & NELLA_CARTELLA != 0 { e.cartella } else { e.file };
                for f in [e.file, anche] {
                    if let Ok(rec @ PRIMO..) = u32::try_from(f & SOLO_RECORD) {
                        self.attesi.entry((*d, rec)).or_insert(None);
                    }
                }
            }
        }
        Ok(())
    }
    /// Quanti dischi segue.
    pub fn dischi(&self) -> usize {
        self.volumi.len()
    }
    /// Come si legge adesso un file, per capire cosa non va.
    pub fn diagnosi(&self, disco: u8, rec: u32) -> String {
        let Some((_, v)) = self.volumi.iter().find(|x| x.0 == disco) else { return "disco non seguito".into() };
        match leggi_uno(v.as_ref(), rec) {
            Ok(Some(l)) => {
                let come = match (&l.dubbio, l.certo) {
                    (None, _) => "letto dai record".into(),
                    (Some(d), true) => format!("chiesto a Windows ({d})"),
                    (Some(d), false) => format!("incerto ({d})"),
                };
                format!("record {rec}: {} nomi, {} byte, {} occupati, in attesa: {}, {come}", l.nomi.len(), l.info.size, l.info.alloc, self.attesi.contains_key(&(disco, rec)))
            }
            Ok(None) => format!("record {rec}: libero"),
            Err(e) => format!("record {rec}: {e}"),
        }
    }
    pub fn da_fare(&self) -> bool {
        !self.attesi.is_empty()
    }

    /// Rilegge i file cambiati. None = nell'indice non cambia nulla.
    pub fn aggiorna(&mut self) -> Option<Arc<Indice>> {
        let mut cambi: Vec<Cambio> = vec![];
        for ((d, rec), da) in std::mem::take(&mut self.attesi) {
            let Some((_, v)) = self.volumi.iter().find(|x| x.0 == d) else { continue };
            let letto = leggi_uno(v.as_ref(), rec);
            let certo = matches!(&letto, Ok(l) if l.as_ref().is_none_or(|l| l.certo));
            if !certo && da.is_none_or(|t| t.elapsed() < PAZIENZA) {
                self.attesi.insert((d, rec), da.or_else(|| Some(Instant::now())));
                self.rimandate += 1;
                continue;
            }
            // passato il tempo si prende quel che c'è, ma senza far sparire il file
            if let Ok(l) = letto
                && (certo || l.as_ref().is_some_and(|l| !l.nomi.is_empty()))
            {
                cambi.push((d, rec, l));
            }
        }
        cambi.sort_unstable_by_key(|c| (c.0, c.1));
        let mut ix = self.ix.aggiorna(&mut self.origine, cambi)?;
        for (d, v) in &self.volumi {
            if let Some((usato, totale)) = v.spazio() {
                let x = &mut ix.dischi[*d as usize];
                (x.usato, x.totale) = (usato, totale);
            }
        }
        self.ix = Arc::new(ix);
        Some(self.ix.clone())
    }
}

pub enum Notizia {
    /// Va confermato con `Vivo::ricevuto`, altrimenti non ne arrivano altri.
    Nuovo(Arc<Indice>),
    /// Il journal è andato oltre o non c'è più: serve una rilettura completa.
    Perso(String),
    /// Errore interno: l'indice resta fermo a prima.
    Fermo,
}

#[derive(Default)]
struct Controllo {
    ferma: AtomicBool,
    subito: AtomicBool,
    /// L'ultimo indice è stato mostrato.
    ricevuto: AtomicBool,
    /// `true` = qualcuno ha chiesto di svegliarsi.
    sveglia: Mutex<bool>,
    suona: Condvar,
}
impl Controllo {
    fn sveglia(&self) {
        *self.sveglia.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.suona.notify_all();
    }
    fn dormi(&self, t: Duration) {
        let g = self.sveglia.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok((mut g, _)) = self.suona.wait_timeout_while(g, t, |s| !*s) {
            *g = false;
        }
    }
}

/// Il filo che segue i dischi; si ferma quando questo valore viene lasciato.
pub struct Vivo(Arc<Controllo>);
impl Vivo {
    /// L'indice nuovo è in uso: può arrivare il prossimo. Se la finestra è ridotta a icona la
    /// conferma non arriva, e intanto i cambiamenti si accumulano senza consumare nulla.
    pub fn ricevuto(&self) {
        self.0.ricevuto.store(true, Ordering::Release);
    }
    /// Il programma ha appena spostato dei file: non aspettare la solita pausa.
    pub fn subito(&self) {
        self.0.subito.store(true, Ordering::Release);
        self.0.sveglia();
    }
}
impl Drop for Vivo {
    fn drop(&mut self) {
        self.0.ferma.store(true, Ordering::Release);
        self.0.sveglia();
    }
}

pub fn segui(mut m: Motore, pausa: Duration, mut invia: impl FnMut(Notizia) + Send + 'static) -> Vivo {
    let c = Arc::new(Controllo { ricevuto: true.into(), ..Default::default() });
    let k = c.clone();
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut riparti = Instant::now();
            while !k.ferma.load(Ordering::Acquire) {
                if let Err(e) = m.ascolta() {
                    return Some(Notizia::Perso(e.to_string()));
                }
                let ora = k.subito.load(Ordering::Acquire) || Instant::now() >= riparti;
                if m.da_fare() && ora && k.ricevuto.load(Ordering::Acquire) {
                    k.subito.store(false, Ordering::Release);
                    let t = Instant::now();
                    if let Some(ix) = m.aggiorna() {
                        k.ricevuto.store(false, Ordering::Release);
                        invia(Notizia::Nuovo(ix));
                    }
                    // su un PC lento mai più di un ventesimo del tempo
                    riparti = Instant::now() + pausa.max(t.elapsed() * 20);
                }
                k.dormi(GIRO.min(pausa));
            }
            None
        }));
        match r {
            Ok(None) => {}
            Ok(Some(n)) => invia(n),
            Err(_) => invia(Notizia::Fermo),
        }
    });
    Vivo(c)
}
