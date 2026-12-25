//! Un finto disco C: e piccoli aiuti per le prove, uguali su Windows e altrove.
#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};
use diskwren::gruppi::{Fonti, Luoghi};
use diskwren::indice::Indice;

/// Porta indietro le date di un file o di una cartella (su Windows anche la creazione).
pub fn invecchia(p: &Path, giorni: u64) {
    let q = SystemTime::now() - Duration::from_secs(giorni * 86400);
    #[cfg(windows)]
    {
        use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
        // 0x100 = scrivere gli attributi; 0x02000000 = serve per aprire una cartella
        let f = fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(p).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(q).set_created(q)).unwrap();
    }
    #[cfg(not(windows))]
    fs::File::open(p).unwrap().set_modified(q).unwrap();
}

/// Crea in `dove` un collegamento alla cartella `verso`.
pub fn collega(verso: &Path, dove: &Path) {
    #[cfg(windows)]
    {
        // una giunzione non chiede permessi speciali, un link simbolico sì
        let pulito = |p: &Path| p.to_string_lossy().replace('/', "\\");
        let o = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &pulito(dove), &pulito(verso)]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(verso, dove).unwrap();
}

static UNO: Mutex<()> = Mutex::new(());
/// Un finto disco C: in una cartella temporanea. Una prova alla volta.
pub struct Finto {
    pub r: PathBuf,
    _g: MutexGuard<'static, ()>,
}
pub const MB: usize = 1 << 20;
impl Finto {
    pub fn nuovo(n: &str) -> Self {
        let g = UNO.lock().unwrap_or_else(|e| e.into_inner());
        let r = std::env::temp_dir().join(format!("tt_libera_{}_{n}", std::process::id()));
        fs::create_dir_all(&r).unwrap();
        // le prove girano una alla volta grazie a UNO
        unsafe {
            std::env::set_var("TT_RADICE", &r);
            std::env::set_var("APPDATA", r.join("cfg"));
        }
        Finto { r, _g: g }
    }
    pub fn p(&self, p: &str) -> PathBuf {
        self.r.join(p)
    }
    pub fn f(&self, p: &str, dati: &[u8], giorni: u64) {
        let q = self.p(p);
        fs::create_dir_all(q.parent().unwrap()).unwrap();
        fs::write(&q, dati).unwrap();
        invecchia(&q, giorni);
        // anche le cartelle devono risultare vecchie
        let mut d = q.parent().unwrap().to_path_buf();
        while d != self.r {
            invecchia(&d, 400);
            d = d.parent().unwrap().into();
        }
    }
    pub fn fonti(&self) -> Fonti {
        let c = "C:\\Users\\marco";
        Fonti {
            luoghi: Luoghi {
                casa: c.into(),
                roaming: format!("{c}\\AppData\\Roaming"),
                local: format!("{c}\\AppData\\Local"),
                programdata: "C:\\ProgramData".into(),
                pf: "C:\\Program Files".into(),
                pf86: "C:\\Program Files (x86)".into(),
                windows: "C:\\Windows".into(),
            },
            ..Default::default()
        }
    }
    pub fn indice(&self) -> Indice {
        let mut ix = Indice::default();
        ix.aggiungi_cartelle("C:", &self.r, &|_| {});
        ix.completa();
        ix
    }
}
impl Drop for Finto {
    fn drop(&mut self) {
        assert!(self.r.file_name().unwrap().to_str().unwrap().starts_with("tt_libera_"));
        let _ = fs::remove_dir_all(&self.r);
    }
}
pub fn pieno(b: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| (i as u32).wrapping_mul(31).to_le_bytes()[1] ^ b).collect()
}

/// Uno zip vero, senza compressione, con questi file (`/` nei nomi; `x/` è una cartella).
pub fn zip(file: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut indice) = (vec![], vec![]);
    for (nome, dati) in file {
        let mut c = diskwren::archivio::Crc::default();
        c.aggiungi(dati);
        let mut comune = vec![];
        for x in [20u16, 0x800, 0, 0, 0] {
            comune.extend(x.to_le_bytes()); // versione, nomi in UTF-8, nessuna compressione, ora, data
        }
        for x in [c.valore(), dati.len() as u32, dati.len() as u32] {
            comune.extend(x.to_le_bytes());
        }
        comune.extend((nome.len() as u16).to_le_bytes());
        comune.extend(0u16.to_le_bytes());
        let inizio = out.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend(&comune);
        out.extend(nome.as_bytes());
        out.extend(*dati);
        indice.extend(b"PK\x01\x02\x14\x00");
        indice.extend(&comune);
        indice.extend([0u8; 10]); // commento, disco, attributi
        indice.extend(inizio.to_le_bytes());
        indice.extend(nome.as_bytes());
    }
    let inizio = out.len() as u32;
    out.extend(&indice);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((file.len() as u16).to_le_bytes());
    }
    out.extend((indice.len() as u32).to_le_bytes());
    out.extend(inizio.to_le_bytes());
    out.extend([0, 0]);
    out
}
