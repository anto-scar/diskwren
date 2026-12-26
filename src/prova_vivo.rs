//! Prova sul PC vero dell'indice che si aggiorna da solo: `diskwren.exe --live-test`.
//! Crea una cartella sua in `AppData\Local`, ci lavora dentro e la toglie. Il resto del disco si
//! legge soltanto; alla fine l'indice aggiornato si confronta con uno riletto da capo.
use crate::indice::{Confronto, Indice, Origine};
use crate::sistema::{self, Impostazioni, Unita, VolumeVivo};
use crate::vivo::Motore;
use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn leggi(u: &Unita) -> Result<(Indice, Origine, Duration), String> {
    let t = Instant::now();
    let mut ix = Indice::default();
    if let Some(n) = sistema::aggiungi_disco(&mut ix, u, &|_, _| {}) {
        return Err(n);
    }
    ix.completa();
    let o = std::mem::take(&mut ix.origine);
    Ok((ix, o, t.elapsed()))
}

struct Banco<'a> {
    m: Motore,
    s: &'a mut String,
    tempi: Vec<Duration>,
    /// Il file su cui si lavora: se qualcosa non torna si scrive come lo si legge.
    rec: Option<u32>,
    falliti: usize,
}
impl Banco<'_> {
    fn giro(&mut self) -> Result<(), String> {
        self.m.ascolta().map_err(|e| format!("lettura del journal: {e}"))?;
        let t = Instant::now();
        if self.m.aggiorna().is_some() {
            self.tempi.push(t.elapsed());
        }
        Ok(())
    }
    /// Fa qualcosa ai file di prova, poi aspetta che l'indice se ne accorga.
    fn passo(&mut self, cosa: &str, fai: impl FnOnce() -> std::io::Result<()>, visto: impl Fn(&Indice) -> bool) -> Result<(), String> {
        fai().map_err(|e| format!("{cosa}: {e}"))?;
        let t = Instant::now();
        loop {
            self.giro()?;
            if visto(&self.m.ix) {
                let _ = writeln!(self.s, "OK  {cosa} ({} ms)", t.elapsed().as_millis());
                if let Some(r) = self.rec.filter(|_| cosa.contains("hard link")) {
                    let _ = writeln!(self.s, "    {}", self.m.diagnosi(0, r));
                }
                return Ok(());
            }
            if t.elapsed().as_secs() >= 40 {
                // si va avanti: una prova sola deve dire tutto quello che non va
                self.falliti += 1;
                let _ = writeln!(self.s, "NO  {cosa}: dopo 40 secondi l'indice non lo sa ancora");
                if let Some(r) = self.rec {
                    let _ = writeln!(self.s, "    {}\n    nell'indice: {:?}", self.m.diagnosi(0, r), self.m.ix.descrivi(&self.m.origine, 0, r, Confronto::File));
                }
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn esegui(s: &mut String) -> Result<(), String> {
    let l = sistema::fonti(&Impostazioni::default()).luoghi;
    let disco = l.local.get(..2).ok_or("cartella AppData non trovata")?.to_uppercase();
    let base = format!("{}\\DiskWren prova dal vivo {}", l.local, crate::ricerca::adesso());
    // `create_dir` fallisce se esiste già: ciò che c'è dentro è di sicuro nostro
    fs::create_dir(&base).map_err(|e| e.to_string())?;
    let r = prova(s, &disco, &base);
    if let Err(e) = fs::remove_dir_all(&base) {
        let _ = writeln!(s, "La cartella di prova è rimasta ({e}): {base}");
    }
    r
}

fn prova(s: &mut String, disco: &str, base: &str) -> Result<(), String> {
    let _ = writeln!(s, "DiskWren {} - prova dell'indice in tempo reale su {disco}", env!("CARGO_PKG_VERSION"));
    let u = sistema::unita().into_iter().find(|u| u.nome == disco).ok_or("disco non trovato")?;
    // appena scritto: sul disco la MFT può non saperlo ancora
    let subito = format!("{base}\\appena prima.txt");
    fs::write(&subito, b"ciao").map_err(|e| e.to_string())?;
    let volume = VolumeVivo::apri(&u).ok_or("il journal non si può leggere: disco non NTFS, journal spento o permessi mancanti")?;
    let (ix, origine, t) = leggi(&u)?;
    let _ = writeln!(s, "OK  {} voci lette in {:.1} s", ix.ordine.len(), t.as_secs_f32());
    let _ = writeln!(s, "    un file creato un attimo prima {} nella MFT letta dal disco", if ix.trova(&subito).is_some() { "era già" } else { "non era ancora" });
    let mut b = Banco { m: Motore::nuovo(Arc::new(ix), origine, vec![(0, Box::new(volume))]), s, tempi: vec![], rec: None, falliti: 0 };
    b.passo("file creato un attimo prima di leggere il disco", || Ok(()), |ix| ix.trova(&subito).is_some())?;
    fs::remove_file(&subito).map_err(|e| e.to_string())?;

    let p = |n: &str| format!("{base}\\{n}");
    let size = |ix: &Indice, n: &str| ix.trova(&p(n)).map(|i| ix.voci[i as usize].size);
    b.passo("file nuovi, anche con nomi non ASCII", || {
        fs::write(p("uno.txt"), b"ciao")?;
        fs::write(p("perché 日本 🐦.txt"), vec![1; 3000])
    }, |ix| size(ix, "uno.txt") == Some(4) && size(ix, "perché 日本 🐦.txt") == Some(3000))?;
    let voce = b.m.ix.trova(&p("uno.txt"));
    b.rec = voce.and_then(|v| b.m.origine.record_di(0, v));
    b.passo("file cresciuto a 5 MB", || fs::write(p("uno.txt"), vec![7; 5_000_000]), |ix| {
        ix.trova(&p("uno.txt")).is_some_and(|i| ix.voci[i as usize].size == 5_000_000 && ix.voci[i as usize].alloc > 0)
    })?;
    b.passo("file rinominato: è ancora la stessa voce", || fs::rename(p("uno.txt"), p("due.txt")), |ix| ix.trova(&p("due.txt")) == voce && ix.trova(&p("uno.txt")).is_none())?;
    b.passo("spostato in una cartella appena creata", || {
        fs::create_dir(p("sotto"))?;
        fs::rename(p("due.txt"), p("sotto\\due.txt"))
    }, |ix| ix.trova(&p("sotto\\due.txt")) == voce && size(ix, "sotto") == Some(5_000_000))?;
    b.passo("cartella rinominata col suo contenuto", || fs::rename(p("sotto"), p("altra")), |ix| ix.trova(&p("altra\\due.txt")) == voce && ix.trova(&p("sotto")).is_none())?;
    // tanti nomi non stanno in un record solo: NTFS lo divide
    b.passo("100 hard link dello stesso file", || (0..100).try_for_each(|k| fs::hard_link(p("altra\\due.txt"), p(&format!("un altro nome abbastanza lungo dello stesso file {k}")))), |ix| {
        let pesi: Vec<u64> = (0..100).filter_map(|k| ix.trova(&p(&format!("un altro nome abbastanza lungo dello stesso file {k}")))).chain(ix.trova(&p("altra\\due.txt"))).map(|i| ix.voci[i as usize].alloc).collect();
        pesi.len() == 101 && pesi.iter().filter(|a| **a > 0).count() == 1
    })?;
    b.passo("hard link tolti", || (0..100).try_for_each(|k| fs::remove_file(p(&format!("un altro nome abbastanza lungo dello stesso file {k}")))), |ix| {
        ix.trova(base).is_some_and(|i| ix.figli(i).len() == 2) && size(ix, "altra\\due.txt") == Some(5_000_000)
    })?;
    b.passo("2000 file creati insieme", || {
        fs::create_dir(p("tanti"))?;
        (0..2000).try_for_each(|k| fs::write(p(&format!("tanti\\{k}.bin")), vec![0; 100]))
    }, |ix| size(ix, "tanti") == Some(200_000))?;
    b.passo("2000 file eliminati insieme", || fs::remove_dir_all(p("tanti")), |ix| ix.trova(&p("tanti")).is_none() && size(ix, "") == Some(5_003_000))?;

    // Il disco intanto lavora: conta solo ciò che resta diverso in due confronti di seguito.
    let mut diversi: Option<HashSet<(u8, u32)>> = None;
    let mut pesi: Option<HashSet<(u8, u32)>> = None;
    let mut ultimo = None;
    for _ in 0..2 {
        // NTFS scrive la MFT sul disco qualche secondo dopo: chi rilegge da capo la vede lì
        std::thread::sleep(Duration::from_secs(6));
        let (nuovo, o, _) = leggi(&u)?;
        b.giro()?;
        let ora = |c| b.m.ix.differenze(&b.m.origine, &nuovo, &o, c).into_iter().collect::<HashSet<_>>();
        let (n, f) = (ora(Confronto::Nomi), ora(Confronto::File));
        diversi = Some(diversi.map_or(n.clone(), |d| &d & &n));
        pesi = Some(pesi.map_or(f.clone(), |d| &d & &f));
        ultimo = Some((nuovo, o));
    }
    let (diversi, pesi) = (diversi.unwrap_or_default(), pesi.unwrap_or_default());
    let _ = writeln!(b.s, "    confronto con una rilettura completa: {} file con nome o cartella diversi, {} con peso o data diversi", diversi.len(), pesi.len());
    if let Some((nuovo, o)) = &ultimo {
        for (d, r) in diversi.iter().chain(pesi.difference(&diversi)).take(20) {
            let _ = writeln!(b.s, "    record {r}\n        aggiornato {:?}\n        riletto    {:?}", b.m.ix.descrivi(&b.m.origine, *d, *r, Confronto::File), nuovo.descrivi(o, *d, *r, Confronto::File));
        }
    }
    let _ = writeln!(b.s, "    riletture rimandate: {}", b.m.rimandate);
    b.tempi.sort();
    if let (Some(a), Some(z)) = (b.tempi.first(), b.tempi.last()) {
        let _ = writeln!(b.s, "    {} aggiornamenti: da {} a {} ms, a metà {} ms", b.tempi.len(), a.as_millis(), z.as_millis(), b.tempi[b.tempi.len() / 2].as_millis());
    }
    if !diversi.is_empty() {
        return Err("alcuni nomi non coincidono con quelli sul disco".into());
    }
    if b.falliti > 0 {
        return Err(format!("{} controlli non passati", b.falliti));
    }
    Ok(())
}
