//! Tutto ciò che dipende da Windows. I file dell'utente si toccano solo con `cestina` e
//! `sposta_file`, che vengono chiamate esclusivamente dal modulo `cestino`.
use crate::gruppi::Fonti;
use crate::indice::Indice;
use crate::ricerca::{Colonna, Ordine};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Unita {
    pub nome: String,
    pub etichetta: String,
    pub fs: String,
    pub totale: u64,
    pub libero: u64,
}

#[derive(Clone)]
pub struct Impostazioni {
    pub dischi: Vec<String>,
    /// (gruppo, percorso)
    pub gruppi: Vec<(String, String)>,
    /// Cartelle che "Libera spazio" non deve mai proporre.
    pub protette: Vec<String>,
    pub ordine: Ordine,
    pub ordine_gruppi: (usize, bool),
}

/// Piccole note di servizio (ultimo avvio, esito della configurazione), accanto alle impostazioni.
pub fn scrivi_nota(nome: &str, testo: &str) {
    let p = file_impostazioni().with_file_name(nome);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, testo);
}
pub fn file_impostazioni() -> PathBuf {
    let b = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    b.join("DiskWren").join("impostazioni.json")
}

impl Default for Impostazioni {
    fn default() -> Self {
        // i gruppi partono dal più pesante
        Impostazioni { dischi: vec![], gruppi: vec![], protette: vec![], ordine: Ordine::default(), ordine_gruppi: (1, false) }
    }
}

fn colonna(v: &serde_json::Value) -> Option<Colonna> {
    let n = v.as_str()?;
    Colonna::TUTTE.into_iter().find(|c| c.salvata() == n)
}

impl Impostazioni {
    pub fn carica() -> Self {
        let mut i = Impostazioni::default();
        let Ok(t) = std::fs::read_to_string(file_impostazioni()) else { return i };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return i };
        for d in v["dischi"].as_array().into_iter().flatten() {
            i.dischi.extend(d.as_str().map(String::from));
        }
        for g in v["gruppi"].as_array().into_iter().flatten() {
            if let (Some(n), Some(p)) = (g["nome"].as_str(), g["percorso"].as_str()) {
                i.gruppi.push((n.into(), p.into()));
            }
        }
        for d in v["protette"].as_array().into_iter().flatten() {
            i.protette.extend(d.as_str().map(String::from));
        }
        let o = &v["ordine"];
        if let Some(per) = colonna(&o["per"]) {
            let poi = colonna(&o["poi"]).map(|c| (c, o["poi_cresce"].as_bool().unwrap_or(c.cresce_di_solito())));
            i.ordine = Ordine {
                per,
                cresce: o["cresce"].as_bool().unwrap_or(per.cresce_di_solito()),
                poi,
                cartelle_prima: o["cartelle_prima"].as_bool().unwrap_or(false),
            };
        }
        if let (Some(k), Some(c)) = (v["ordine_gruppi"]["colonna"].as_u64().filter(|k| *k < 6), v["ordine_gruppi"]["cresce"].as_bool()) {
            i.ordine_gruppi = (k as usize, c);
        }
        i
    }
    pub fn salva(&self) -> std::io::Result<()> {
        let f = file_impostazioni();
        std::fs::create_dir_all(f.parent().unwrap())?;
        let g: Vec<_> = self.gruppi.iter().map(|(n, p)| serde_json::json!({"nome": n, "percorso": p})).collect();
        let t = serde_json::to_string_pretty(&serde_json::json!({
            "dischi": self.dischi,
            "gruppi": g,
            "protette": self.protette,
            "ordine": {
                "per": self.ordine.per.salvata(),
                "cresce": self.ordine.cresce,
                "poi": self.ordine.poi.map(|p| p.0.salvata()),
                "poi_cresce": self.ordine.poi.map(|p| p.1),
                "cartelle_prima": self.ordine.cartelle_prima,
            },
            "ordine_gruppi": {"colonna": self.ordine_gruppi.0, "cresce": self.ordine_gruppi.1},
        }))?;
        // si scrive a parte e si sostituisce, così un'interruzione non rovina le impostazioni
        let tmp = f.with_extension("nuovo");
        std::fs::write(&tmp, t)?;
        std::fs::rename(tmp, f)
    }
}

/// Stato del Cestino di un disco.
#[derive(Clone, Copy, Default, Debug)]
pub struct StatoCestino {
    pub usato: u64,
    pub capienza: u64,
    pub disattivato: bool,
}

/// Cestino finto con lo stesso formato di quello di Windows: serve solo alle prove.
#[cfg(any(not(windows), feature = "prova"))]
mod finto {
    use super::*;
    pub struct Com;
    impl Com {
        pub fn avvia() -> Self {
            Com
        }
    }
    pub fn cestina(p: &str) -> Result<(), String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let da = reale(p);
        let c = reale(&format!("{}\\$Recycle.Bin\\S-1-5-21-prova", &p[..2]));
        std::fs::create_dir_all(&c).map_err(|e| e.to_string())?;
        let est = if da.is_dir() { String::new() } else { da.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default() };
        let id = format!("{:x}{:03}{est}", crate::ricerca::adesso() & 0xFFFF_FFFF, N.fetch_add(1, Ordering::Relaxed));
        let w: Vec<u16> = p.encode_utf16().chain([0]).collect();
        let mut b = vec![];
        b.extend(2u64.to_le_bytes());
        b.extend(0u64.to_le_bytes());
        b.extend(crate::ricerca::adesso().to_le_bytes());
        b.extend((w.len() as u32).to_le_bytes());
        b.extend(w.iter().flat_map(|c| c.to_le_bytes()));
        std::fs::rename(&da, c.join(format!("$R{id}"))).map_err(|e| e.to_string())?;
        std::fs::write(c.join(format!("$I{id}")), b).map_err(|e| e.to_string())
    }
    pub fn stato_cestino(_: &str) -> StatoCestino {
        StatoCestino { usato: 0, capienza: 50 << 30, disattivato: false }
    }
}
#[cfg(any(not(windows), feature = "prova"))]
pub use finto::*;

#[cfg(all(windows, not(feature = "prova")))]
mod vero {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize};
    use windows_sys::Win32::UI::Shell::{SHFILEOPSTRUCTW, SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW};
    use winreg::{RegKey, enums::*};

    fn largo(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain([0]).collect()
    }
    /// COM attivo per la durata dell'operazione, nel thread che la esegue.
    pub struct Com(bool);
    impl Com {
        pub fn avvia() -> Self {
            Com(unsafe { CoInitializeEx(std::ptr::null(), 2) } >= 0)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }

    pub fn cestina(p: &str) -> Result<(), String> {
        let mut da = largo(p);
        if da.len() > 259 {
            return Err("the path is too long for the Windows Recycle Bin".into());
        }
        da.push(0); // l'elenco finisce con due zeri
        // annullabile, senza finestre, ma con avviso se il file verrebbe distrutto;
        // 0x2000: non trascina con sé la cartella collegata a una pagina .html
        const FLAG: u16 = 0x40 | 0x10 | 0x4 | 0x400 | 0x4000 | 0x2000;
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = 3; // FO_DELETE
        op.pFrom = da.as_ptr();
        op.fFlags = FLAG;
        let r = unsafe { SHFileOperationW(&mut op) };
        match (r, op.fAnyOperationsAborted) {
            (0, 0) => Ok(()),
            (0, _) => Err("cancelled by Windows".into()),
            (32 | 33 | 5 | 0x78, _) => Err("is in use by an open program, or permission is missing".into()),
            (c, _) => Err(format!("Windows returned error {c:#x}")),
        }
    }

    pub fn stato_cestino(disco: &str) -> StatoCestino {
        let rad = largo(&format!("{disco}\\"));
        let mut q: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
        q.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
        unsafe { SHQueryRecycleBinW(rad.as_ptr(), &mut q) };
        let mut s = StatoCestino { usato: q.i64Size.max(0) as u64, ..Default::default() };
        let mut g = [0u16; 64];
        if unsafe { GetVolumeNameForVolumeMountPointW(rad.as_ptr(), g.as_mut_ptr(), 64) } != 0 {
            let g = String::from_utf16_lossy(&g);
            if let (Some(a), Some(b)) = (g.find('{'), g.find('}')) {
                let k = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{}", &g[a..=b]);
                if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(k) {
                    s.capienza = k.get_value::<u32, _>("MaxCapacity").unwrap_or(0) as u64 * 1048576;
                    s.disattivato = k.get_value::<u32, _>("NukeOnDelete").unwrap_or(0) != 0;
                }
            }
        }
        if s.capienza == 0 {
            // valore non dichiarato: stima prudente, il 3% del disco
            s.capienza = unita().into_iter().find(|u| u.nome.eq_ignore_ascii_case(disco)).map_or(0, |u| u.totale / 100 * 3);
        }
        s
    }
}
#[cfg(all(windows, not(feature = "prova")))]
pub use vero::*;

#[cfg(all(windows, not(feature = "prova")))]
pub fn reale(p: &str) -> PathBuf {
    PathBuf::from(p)
}
/// Nelle prove "C:\\x" sta dentro la cartella indicata da TT_RADICE.
#[cfg(any(not(windows), feature = "prova"))]
pub fn reale(p: &str) -> PathBuf {
    match std::env::var("TT_RADICE") {
        Ok(r) if p.as_bytes().get(1) == Some(&b':') => PathBuf::from(format!("{r}{}", p[2..].replace('\\', "/"))),
        _ => PathBuf::from(p),
    }
}

#[cfg(windows)]
mod w {
    use super::*;
    use crate::gruppi::{Installato, Luoghi, vdf};
    use crate::mft::{DalSistema, Fonte, LeggiA, SOLO_RECORD, ripara};
    use crate::vivo::{self, Evento, Volume};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_FILE_RECORD, FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0};
    use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
    use winreg::RegKey;
    use winreg::enums::*;

    fn largo(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }
    fn da_largo(b: &[u16]) -> String {
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }

    pub fn unita() -> Vec<Unita> {
        let mut out = vec![];
        let m = unsafe { GetLogicalDrives() };
        for k in 0..26u8 {
            if m >> k & 1 == 0 {
                continue;
            }
            let nome = format!("{}:", (b'A' + k) as char);
            let rad = largo(format!("{nome}\\"));
            // 2 = rimovibile, 3 = fisso
            if !matches!(unsafe { GetDriveTypeW(rad.as_ptr()) }, 2 | 3) {
                continue;
            }
            let (mut et, mut fs) = ([0u16; 261], [0u16; 261]);
            let (mut tot, mut lib) = (0u64, 0u64);
            unsafe {
                if GetVolumeInformationW(rad.as_ptr(), et.as_mut_ptr(), 261, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), fs.as_mut_ptr(), 261) == 0 {
                    continue; // lettore vuoto o disco bloccato
                }
                GetDiskFreeSpaceExW(rad.as_ptr(), std::ptr::null_mut(), &mut tot, &mut lib);
            }
            out.push(Unita { nome, etichetta: da_largo(&et), fs: da_largo(&fs), totale: tot, libero: lib });
        }
        out
    }

    pub fn messaggio(t: &str, errore: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
        let (t, c) = (largo(t), largo("DiskWren"));
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x1_0000 | if errore { 0x10 } else { 0x40 }) }; // 0x10000 = in primo piano
    }

    pub fn amministratore() -> bool {
        unsafe { IsUserAnAdmin() != 0 }
    }

    /// Chiede a Windows di riaprire il programma con i permessi per leggere la MFT.
    pub fn riavvia_amministratore(argomento: &str) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let (v, e, a) = (largo("runas"), largo(&exe), largo(argomento));
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), v.as_ptr(), e.as_ptr(), a.as_ptr(), std::ptr::null(), 1) };
        r as usize > 32
    }

    pub fn aggiungi_disco(ix: &mut Indice, u: &Unita, av: &(dyn Fn(u64, u64) + Sync)) -> Option<String> {
        let mut nota = None;
        if u.fs.eq_ignore_ascii_case("NTFS") && amministratore() {
            // FILE_SHARE_READ | WRITE | DELETE: non si blocca il lavoro di nessuno
            let f = std::fs::OpenOptions::new().read(true).share_mode(7).open(format!(r"\\.\{}", u.nome));
            match f.and_then(|f| ix.aggiungi_mft(&u.nome, &f, av)) {
                Ok(()) => return None,
                Err(e) => nota = Some(format!("{}: fast reading failed ({e}), using the normal scan", u.nome)),
            }
        }
        ix.aggiungi_cartelle(&u.nome, Path::new(&format!("{}\\", u.nome)), &|n| av(n, 0));
        nota
    }

    /// Un volume NTFS aperto in sola lettura per seguirne i cambiamenti (vedi `vivo`).
    pub struct VolumeVivo {
        f: std::fs::File,
        /// La cartella principale: serve ad aprire un file dal suo numero.
        radice: std::fs::File,
        nome: String,
        giornale: u64,
        posizione: i64,
        cluster: u64,
        volume: u64,
        record: usize,
    }
    /// Chiede qualcosa al volume; `out` è fatto di u64 perché Windows lo vuole allineato.
    fn chiedi<T>(f: &std::fs::File, codice: u32, dati: Option<&T>, out: &mut [u64]) -> std::io::Result<usize> {
        use std::os::windows::io::AsRawHandle;
        let (p, n) = dati.map_or((std::ptr::null(), 0), |d| (std::ptr::from_ref(d).cast(), size_of::<T>() as u32));
        let mut scritti = 0;
        let ok = unsafe {
            windows_sys::Win32::System::IO::DeviceIoControl(f.as_raw_handle(), codice, p, n, out.as_mut_ptr().cast(), size_of_val(out) as u32, &mut scritti, std::ptr::null_mut())
        };
        if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(scritti as usize) }
    }
    /// Una cartella aperta solo per farvi riferimento.
    pub fn apri_cartella(p: &str) -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).share_mode(7).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p)
    }
    /// Numero NTFS di un file aperto: record e sequenza.
    pub fn numero(f: &std::fs::File) -> std::io::Result<u64> {
        use std::os::windows::io::AsRawHandle;
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64)
    }
    /// Nomi e pesi di un file dal suo numero. Si aprono solo gli attributi, non il contenuto:
    /// non cambia nessuna data, non scarica nulla dal cloud e non blocca chi lo sta usando.
    pub fn dal_numero(radice: &std::fs::File, rif: u64, cluster: u64) -> std::io::Result<DalSistema> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Wdk::Storage::FileSystem::{FileHardLinkInformation, NtQueryInformationFile};
        let id = FILE_ID_DESCRIPTOR { dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32, Type: FileIdType, Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: rif as i64 } };
        let h = unsafe { OpenFileById(radice.as_raw_handle(), &id, FILE_READ_ATTRIBUTES, 7, std::ptr::null(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT) };
        if h == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let f = unsafe { std::fs::File::from_raw_handle(h) };
        // Le risposte sono elenchi di righe, ognuna con la distanza dalla prossima. Il posto si
        // allarga finché ci stanno tutte (un file ha al massimo 1024 nomi).
        let intere = |chiedi: &dyn Fn(&mut [u64]) -> Option<std::io::Result<()>>| {
            let mut b = vec![0u64; 1024];
            loop {
                match chiedi(&mut b) {
                    Some(r) => return r.map(|_| byte(&b, b.len() * 8)),
                    None if b.len() < 1 << 20 => b = vec![0; b.len() * 4],
                    None => return Err(std::io::ErrorKind::InvalidData.into()),
                }
            }
        };
        let righe = |b: &[u8], mut o: usize| {
            let mut v = vec![];
            while let Some(r) = b.get(o..) {
                v.push(r.to_vec());
                match r.get(..4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes) {
                    Some(n) if n > 0 => o += n as usize,
                    _ => break,
                }
            }
            v
        };
        let u32a = |b: &[u8], o: usize| b.get(o..o + 4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes);
        let u64a = |b: &[u8], o: usize| b.get(o..o + 8).and_then(|x| x.try_into().ok()).map(u64::from_le_bytes);
        let testo = |b: &[u8], o: usize, n: usize| b.get(o..o + n).map(|x| String::from_utf16_lossy(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()));

        // FILE_LINKS_INFORMATION: quanti a 4, righe da 8 (cartella a 8, caratteri a 16, nome a 20)
        let b = intere(&|b| {
            let mut io = Default::default();
            match unsafe { NtQueryInformationFile(f.as_raw_handle(), &mut io, b.as_mut_ptr().cast(), size_of_val(b) as u32, FileHardLinkInformation) } as u32 {
                0 => Some(Ok(())),
                0x8000_0005 | 0xC000_0004 | 0xC000_0023 => None,
                s => Some(Err(std::io::Error::other(format!("NTSTATUS {s:#x}")))),
            }
        })?;
        let quanti = u32a(&b, 4).unwrap_or(0) as usize;
        let nomi: Vec<_> = righe(&b, 8).iter().take(quanti).filter_map(|r| Some((u64a(r, 8)?, testo(r, 20, u32a(r, 16)? as usize * 2)?))).collect();
        if nomi.len() != quanti {
            return Err(std::io::ErrorKind::InvalidData.into());
        }

        // FILE_STREAM_INFO: byte del nome a 4, dimensione a 8, spazio a 16, nome a 24
        let b = intere(&|b| {
            if unsafe { GetFileInformationByHandleEx(f.as_raw_handle(), FileStreamInfo, b.as_mut_ptr().cast(), size_of_val(b) as u32) } != 0 {
                return Some(Ok(()));
            }
            let e = std::io::Error::last_os_error();
            match e.raw_os_error() {
                Some(38) => Some(Ok(())), // nessun flusso: è una cartella
                Some(122 | 234) => None,
                _ => Some(Err(e)),
            }
        })?;
        let (mut size, mut alloc) = (0, 0);
        for r in righe(&b, 0) {
            let (Some(n), Some(s), Some(a)) = (u32a(&r, 4), u64a(&r, 8), u64a(&r, 16)) else { continue };
            if testo(&r, 24, n as usize).as_deref() == Some("::$DATA") {
                size = s;
            }
            // un contenuto piccolo sta dentro la MFT e non occupa cluster
            if a % cluster == 0 {
                alloc += a;
            }
        }
        Ok((nomi, size, alloc))
    }
    fn byte(b: &[u64], n: usize) -> Vec<u8> {
        b.iter().flat_map(|x| x.to_ne_bytes()).take(n).collect()
    }
    impl VolumeVivo {
        /// Va aperto prima di leggere il disco: segna da dove cominciano i cambiamenti.
        /// None = non è NTFS, mancano i permessi o Windows non tiene il journal.
        pub fn apri(u: &Unita) -> Option<Self> {
            if !u.fs.eq_ignore_ascii_case("NTFS") || !amministratore() {
                return None;
            }
            let f = std::fs::OpenOptions::new().read(true).share_mode(7).open(format!(r"\\.\{}", u.nome)).ok()?;
            let mut b = [0u64; 32];
            // NTFS_VOLUME_DATA_BUFFER: settori a 8, byte per settore a 40, per cluster a 44, per record a 48
            let n = chiedi::<()>(&f, FSCTL_GET_NTFS_VOLUME_DATA, None, &mut b).ok()?;
            let v = byte(&b, n);
            let u32a = |o: usize| v.get(o..o + 4).and_then(|x| x.try_into().ok()).map(u32::from_le_bytes);
            let (settore, cluster, record) = (u32a(40)? as u64, u32a(44)? as u64, u32a(48)? as usize);
            let volume = b[1].checked_mul(settore)?;
            // USN_JOURNAL_DATA: numero del journal a 0, prossima posizione a 16
            chiedi::<()>(&f, FSCTL_QUERY_USN_JOURNAL, None, &mut b).ok().filter(|n| *n >= 24)?;
            let mut v = VolumeVivo { f, radice: apri_cartella(&format!("{}\\", u.nome)).ok()?, nome: u.nome.clone(), giornale: b[0], posizione: b[2] as i64, cluster, volume, record };
            // Si riparte da un po' prima: ciò che è appena cambiato può non essere ancora scritto nella
            // MFT che stiamo per leggere. Le righe del journal non scavalcano mai i 4096 byte.
            let prima = v.posizione.saturating_sub(1 << 20).max(b[1] as i64 + 4095) & !4095;
            if prima < v.posizione && v.leggi_giornale(prima, &mut vec![0; 8192]).is_ok() {
                v.posizione = prima;
            }
            Some(v)
        }
    }
    impl VolumeVivo {
        fn leggi_giornale(&self, da: i64, b: &mut [u64]) -> std::io::Result<usize> {
            let q = READ_USN_JOURNAL_DATA_V0 { StartUsn: da, ReasonMask: vivo::UTILI, ReturnOnlyOnClose: 0, Timeout: 0, BytesToWaitFor: 0, UsnJournalID: self.giornale };
            chiedi(&self.f, FSCTL_READ_USN_JOURNAL, Some(&q), b)
        }
    }
    impl LeggiA for VolumeVivo {
        fn leggi_a(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.f.leggi_a(off, buf)
        }
    }
    impl Fonte for VolumeVivo {
        fn misure(&self) -> (u64, u64) {
            (self.cluster, self.volume)
        }
        fn dal_sistema(&self, rif: u64) -> Option<DalSistema> {
            dal_numero(&self.radice, rif, self.cluster).ok()
        }
        fn record(&self, n: u64) -> std::io::Result<Option<Vec<u8>>> {
            // risposta: riferimento (8 byte), lunghezza (4), record
            let mut b = vec![0u64; (12 + self.record).div_ceil(8)];
            let k = match chiedi(&self.f, FSCTL_GET_NTFS_FILE_RECORD, Some(&n), &mut b) {
                Ok(k) => k,
                // oltre la fine della MFT
                Err(e) if matches!(e.raw_os_error(), Some(38 | 87)) => return Ok(None),
                Err(e) => return Err(e),
            };
            // se il record è libero Windows dà quello in uso subito prima
            if b[0] & SOLO_RECORD != n || k < 12 + self.record {
                return Ok(None);
            }
            let mut r = byte(&b, 12 + self.record).split_off(12);
            ripara(&mut r);
            Ok(Some(r))
        }
    }
    impl Volume for VolumeVivo {
        fn nuovi(&mut self) -> std::io::Result<Vec<Evento>> {
            let mut out = vec![];
            let mut b = vec![0u64; 8192];
            loop {
                let n = self.leggi_giornale(self.posizione, &mut b)?;
                let (poi, e) = vivo::eventi(&byte(&b, n));
                let fine = e.is_empty() && poi <= self.posizione;
                self.posizione = self.posizione.max(poi);
                out.extend(e);
                if fine || n <= 8 {
                    return Ok(out);
                }
            }
        }
        fn spazio(&self) -> Option<(u64, u64)> {
            let (mut tot, mut lib) = (0u64, 0u64);
            let r = largo(format!("{}\\", self.nome));
            (unsafe { GetDiskFreeSpaceExW(r.as_ptr(), std::ptr::null_mut(), &mut tot, &mut lib) } != 0).then(|| (tot - lib.min(tot), tot))
        }
    }

    /// Sposta un file o una cartella sullo stesso disco. Se a destinazione c'è già qualcosa
    /// è Windows stesso a rifiutare: non può sovrascrivere nemmeno per una coincidenza.
    pub fn sposta_file(da: &str, a: &str) -> Result<(), String> {
        let (d, a) = (largo(reale(da)), largo(reale(a)));
        if a.len() > 248 {
            return Err("the new path would be too long".into());
        }
        // solo 0x8 (attendi la scrittura): né 0x1 (sovrascrivi) né 0x2 (copia su un altro disco)
        if unsafe { MoveFileExW(d.as_ptr(), a.as_ptr(), 0x8) } != 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        Err(match e.raw_os_error() {
            Some(80 | 183) => "the destination already has something with the same name".into(),
            Some(5 | 32 | 33) => "is in use by an open program, or permission is missing".into(),
            Some(17) => "the destination is on another drive".into(),
            _ => e.to_string(),
        })
    }
    /// Un altro programma tiene aperto il file?
    pub fn in_uso(p: &str) -> bool {
        // si chiede l'uso esclusivo, senza leggere nulla
        std::fs::OpenOptions::new().read(true).share_mode(0).open(reale(p)).is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
    }
    /// OneDrive e simili: il contenuto non è sul disco.
    pub fn solo_nel_cloud(m: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x0040_1000 != 0
    }

    // Si passa sempre da Esplora file: così un programma aperto da qui non eredita
    // i permessi di amministratore di DiskWren.
    fn esplora(arg: String) -> std::io::Result<()> {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        std::process::Command::new(format!(r"{win}\explorer.exe")).raw_arg(arg).spawn().map(|_| ())
    }
    pub fn apri(p: &str) -> std::io::Result<()> {
        std::fs::symlink_metadata(p)?;
        esplora(format!("\"{p}\""))
    }
    pub fn apri_cestino() -> std::io::Result<()> {
        esplora("shell:RecycleBinFolder".into())
    }

    const TASK: &str = "DiskWren_Admin";
    /// Argomento con cui parte la copia protetta: chi lo riceve non si rilancia mai più.
    pub const DA_OPERAZIONE: &str = "--task";
    fn nel_menu(nome: &str) -> String {
        std::env::var("APPDATA").unwrap_or_default() + r"\Microsoft\Windows\Start Menu\Programs\" + nome
    }
    /// L'unico collegamento nel menu Start.
    fn lnk_admin() -> String {
        nel_menu("DiskWren.lnk")
    }
    /// Il collegamento avvia la nostra operazione? Uno normale fatto dall'utente non conta.
    fn lnk_nostro(p: &str) -> bool {
        let cerca: Vec<u8> = TASK.encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::read(p).is_ok_and(|b| b.windows(cerca.len()).any(|w| w == cerca))
    }
    /// Valore letto dal registro del PC, che un programma senza permessi non può cambiare
    /// (le variabili d'ambiente invece sì).
    fn di_macchina(chiave: &str, nome: &str, alt: &str) -> String {
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(chiave).map(|k| valore(&k, nome)).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| alt.into())
    }
    /// Programma di Windows col percorso completo: col solo nome verrebbe cercato prima
    /// accanto al nostro exe, dove chiunque potrebbe metterne uno finto.
    fn di_windows(p: &str) -> String {
        format!(r"{}\System32\{p}", di_macchina(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "SystemRoot", r"C:\Windows"))
    }
    /// Copia che parte come amministratore. Sta in Program Files perché lì solo un
    /// amministratore può sostituirla: altrove basterebbe scambiare l'exe per averne i permessi.
    fn exe_admin() -> PathBuf {
        PathBuf::from(di_macchina(r"SOFTWARE\Microsoft\Windows\CurrentVersion", "ProgramFilesDir", r"C:\Program Files")).join("DiskWren").join("DiskWren.exe")
    }
    fn exe_messo_da_parte() -> PathBuf {
        exe_admin().with_file_name("DiskWren.old.exe")
    }
    /// La copia protetta è uguale al programma in esecuzione?
    pub fn copia_admin_aggiornata() -> bool {
        let Ok(io) = std::env::current_exe() else { return true };
        let c = exe_admin();
        io == c || matches!((std::fs::read(io), std::fs::read(c)), (Ok(a), Ok(b)) if a == b)
    }
    /// Esegue schtasks senza far comparire la console.
    fn schtasks(arg: &[&str]) -> bool {
        std::process::Command::new(di_windows("schtasks.exe")).args(arg).creation_flags(0x08000000).output().is_ok_and(|o| o.status.success())
    }
    pub fn avvio_admin_configurato() -> bool {
        lnk_nostro(&lnk_admin()) && schtasks(&["/query", "/tn", TASK])
    }
    /// Apre la copia protetta, già come amministratore e senza richieste.
    pub fn apri_come_admin() -> bool {
        schtasks(&["/run", "/tn", TASK])
    }
    /// Crea un'operazione pianificata con privilegi elevati e un collegamento che la
    /// avvia: dopo, l'app parte come amministratore senza richieste. Serve essere
    /// già amministratore (l'utente lo autorizza una volta, elevando prima).
    /// L'esito finisce anche in `admin-setup.txt`, nella cartella delle impostazioni.
    pub fn configura_avvio_admin() -> Result<String, String> {
        let r = crea_avvio_admin();
        scrivi_nota("admin-setup.txt", &match &r { Ok(m) => format!("ok: {m}\n"), Err(e) => format!("error: {e}\n") });
        r
    }
    fn crea_avvio_admin() -> Result<String, String> {
        if !amministratore() {
            return Err("administrator permission is needed".into());
        }
        let io = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe_admin();
        if io != exe {
            std::fs::create_dir_all(exe.parent().unwrap()).map_err(|e| e.to_string())?;
            // un programma aperto non si può sovrascrivere ma si può rinominare: la versione
            // vecchia si mette da parte e la toglie Windows al prossimo riavvio
            let via = exe_messo_da_parte();
            let _ = std::fs::remove_file(&via);
            if in_uso(&exe.to_string_lossy()) && std::fs::rename(&exe, &via).is_ok() {
                unsafe { MoveFileExW(largo(&via).as_ptr(), std::ptr::null(), 0x4) };
            }
            std::fs::copy(&io, &exe).map_err(|e| match e.raw_os_error() {
                Some(5 | 32) => "close DiskWren first, then try again".to_string(),
                _ => format!("copying to {}: {e}", exe.display()),
            })?;
        }
        let q = |s: &str| s.replace('\'', "''"); // testo dentro apici singoli di PowerShell
        let (exe_s, dir) = (q(&exe.to_string_lossy()), q(&exe.parent().unwrap_or(Path::new("")).to_string_lossy()));
        // Permessi: SYSTEM e amministratori tutto, gli altri solo leggere ed eseguire.
        // Senza orario: parte solo dal collegamento. Le impostazioni predefinite non la
        // avvierebbero a batteria, la chiuderebbero dopo 72 ore e le darebbero poca priorità.
        let ps = format!(
            "$ErrorActionPreference='Stop';\
             $c=\"$env:SystemRoot\\System32\\icacls.exe\";\
             & $c '{dir}' /setowner '*S-1-5-32-544' /T /Q | Out-Null; if($LASTEXITCODE){{throw 'folder owner'}};\
             & $c '{exe_s}' /reset /Q | Out-Null; if($LASTEXITCODE){{throw 'program permissions'}};\
             & $c '{dir}' /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' /Q | Out-Null; if($LASTEXITCODE){{throw 'folder permissions'}};\
             $io=[Security.Principal.WindowsIdentity]::GetCurrent().Name;\
             $a=New-ScheduledTaskAction -Execute '{exe_s}' -Argument '{DA_OPERAZIONE}' -WorkingDirectory '{dir}';\
             $p=New-ScheduledTaskPrincipal -UserId $io -LogonType Interactive -RunLevel Highest;\
             $i=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Priority 5 -MultipleInstances Parallel;\
             Register-ScheduledTask -TaskName '{TASK}' -Description 'Opens DiskWren as administrator' -Action $a -Principal $p -Settings $i -Force | Out-Null;\
             $s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk}');\
             $s.TargetPath=\"$env:SystemRoot\\System32\\schtasks.exe\";\
             $s.Arguments='/run /tn {TASK}';\
             $s.IconLocation='{exe_s},0';\
             $s.Description='Opens DiskWren as administrator';\
             $s.WindowStyle=7;\
             $s.Save()",
            lnk = q(&lnk_admin())
        );
        let out = std::process::Command::new(di_windows(r"WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .creation_flags(0x08000000)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() || !avvio_admin_configurato() {
            let _ = togli_avvio_admin(); // niente configurazioni a metà
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok("Done. DiskWren now always opens as administrator, without asking every time.".into())
    }
    /// Toglie operazione, collegamento e copia protetta. true = non è rimasto nulla.
    fn togli_avvio_admin() -> bool {
        schtasks(&["/delete", "/tn", TASK, "/f"]);
        if lnk_nostro(&lnk_admin()) {
            let _ = std::fs::remove_file(lnk_admin());
        }
        // solo i file scritti dall'app; la cartella se ne va se resta vuota
        let exe = exe_admin();
        for p in [exe.clone(), exe_messo_da_parte(), exe.parent().unwrap().into()] {
            let r = if p.is_dir() { std::fs::remove_dir(&p) } else { std::fs::remove_file(&p) };
            if r.is_err() && p.exists() {
                // il programma è aperto (magari è proprio questo): lo toglie Windows al riavvio
                unsafe { MoveFileExW(largo(&p).as_ptr(), std::ptr::null(), 0x4) };
            }
        }
        !lnk_nostro(&lnk_admin()) && !schtasks(&["/query", "/tn", TASK])
    }
    pub fn rimuovi_avvio_admin() -> Result<String, String> {
        if !amministratore() {
            return Err("administrator permission is needed".into());
        }
        if togli_avvio_admin() { Ok(if exe_admin().exists() { "DiskWren no longer opens as administrator. The copy in Program Files is open now and will be removed the next time the PC restarts. The Start menu shortcut is gone too." } else { "DiskWren no longer opens as administrator. The Start menu shortcut is gone too." }.into()) } else { Err("Windows did not remove the scheduled task or the shortcut".into()) }
    }
    pub fn mostra(p: &str) -> std::io::Result<()> {
        std::fs::symlink_metadata(p)?;
        esplora(format!("/select,\"{p}\""))
    }

    /// FILETIME -> "25/12/2026 15:47" nell'ora locale di quel giorno.
    pub fn data_locale(ft: u64) -> String {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::*;
        if ft == 0 {
            return String::new();
        }
        let f = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
        unsafe {
            let (mut u, mut l): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
            if FileTimeToSystemTime(&f, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l) == 0 {
                return String::new();
            }
            format!("{:02}/{:02}/{} {:02}:{:02}", l.wDay, l.wMonth, l.wYear, l.wHour, l.wMinute)
        }
    }

    fn valore(k: &RegKey, n: &str) -> String {
        k.get_value::<String, _>(n).unwrap_or_default().trim().trim_matches('"').trim_end_matches('\\').to_string()
    }
    fn sottochiavi(h: winreg::HKEY, p: &str, vista: u32) -> Vec<RegKey> {
        let Ok(k) = RegKey::predef(h).open_subkey_with_flags(p, KEY_READ | vista) else { return vec![] };
        k.enum_keys().flatten().filter_map(|n| k.open_subkey_with_flags(n, KEY_READ | vista).ok()).collect()
    }
    /// Cartella di un eseguibile citato in una riga di comando o in "DisplayIcon".
    fn cartella_exe(s: &str) -> String {
        let s = s.trim();
        let p = match s.strip_prefix('"') {
            Some(r) => r.split('"').next().unwrap_or(""),
            None => match s.to_lowercase().find(".exe") {
                Some(k) => &s[..k + 4],
                None => "",
            },
        };
        if !p.to_lowercase().ends_with(".exe") || p.to_lowercase().contains("msiexec") {
            return String::new();
        }
        Path::new(p).parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn fonti(imp: &Impostazioni) -> Fonti {
        let v = |n: &str, alt: &str| std::env::var(n).unwrap_or_else(|_| alt.into());
        let casa = v("USERPROFILE", "");
        let luoghi = Luoghi {
            roaming: v("APPDATA", &format!("{casa}\\AppData\\Roaming")),
            local: v("LOCALAPPDATA", &format!("{casa}\\AppData\\Local")),
            programdata: v("ProgramData", r"C:\ProgramData"),
            pf: v("ProgramW6432", &v("ProgramFiles", r"C:\Program Files")),
            pf86: v("ProgramFiles(x86)", r"C:\Program Files (x86)"),
            windows: v("SystemRoot", r"C:\Windows"),
            casa,
        };
        let mut f = Fonti { luoghi, tuoi: imp.gruppi.clone(), ..Default::default() };

        const UN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for (h, vista) in [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, 0)] {
            for k in sottochiavi(h, UN, vista) {
                let nome = valore(&k, "DisplayName");
                if nome.is_empty() || valore(&k, "UninstallString").contains("steam://") {
                    continue;
                }
                f.nomi_installati.push(nome.clone());
                let mut c = valore(&k, "InstallLocation");
                if c.is_empty() {
                    c = cartella_exe(&k.get_value::<String, _>("DisplayIcon").unwrap_or_default());
                }
                if c.is_empty() {
                    c = cartella_exe(&k.get_value::<String, _>("UninstallString").unwrap_or_default());
                }
                if !c.is_empty() {
                    f.installati.push(Installato { nome, cartella: c });
                }
            }
        }

        // Steam
        let mut steam = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam").map(|k| valore(&k, "SteamPath")).unwrap_or_default();
        if steam.is_empty() {
            steam = RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey_with_flags(r"SOFTWARE\Valve\Steam", KEY_READ | KEY_WOW64_32KEY)
                .map(|k| valore(&k, "InstallPath"))
                .unwrap_or_default();
        }
        if !steam.is_empty() {
            let steam = steam.replace('/', "\\");
            let mut lib = vec![steam.clone()];
            for t in [r"steamapps\libraryfolders.vdf", r"config\libraryfolders.vdf"] {
                if let Ok(t) = std::fs::read_to_string(Path::new(&steam).join(t)) {
                    lib.extend(vdf(&t).into_iter().filter(|x| x.0 == "path").map(|x| x.1));
                }
            }
            lib.iter_mut().for_each(|l| *l = l.trim_end_matches('\\').to_lowercase());
            lib.sort();
            lib.dedup();
            for l in lib {
                let apps = format!("{l}\\steamapps");
                for e in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if !n.starts_with("appmanifest_") || !n.ends_with(".acf") {
                        continue;
                    }
                    let Ok(t) = std::fs::read(e.path()) else { continue };
                    let k = vdf(&String::from_utf8_lossy(&t));
                    let g = |c: &str| k.iter().find(|x| x.0 == c).map(|x| x.1.clone()).unwrap_or_default();
                    if !g("installdir").is_empty() {
                        f.steam.push((apps.clone(), g("appid"), g("name"), g("installdir")));
                    }
                }
            }
            f.steam_radice = Some(steam);
        }

        // Epic Games
        let man = format!(r"{}\Epic\EpicGamesLauncher\Data\Manifests", f.luoghi.programdata);
        for e in std::fs::read_dir(man).into_iter().flatten().flatten() {
            if e.path().extension().is_none_or(|x| x != "item") {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
            let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
            if let (Some(n), Some(p)) = (j["DisplayName"].as_str(), j["InstallLocation"].as_str()) {
                f.giochi.push((n.into(), p.replace('/', "\\")));
            }
        }
        // GOG e Ubisoft
        for k in sottochiavi(HKEY_LOCAL_MACHINE, r"SOFTWARE\GOG.com\Games", KEY_WOW64_32KEY) {
            f.giochi.push((valore(&k, "gameName"), valore(&k, "path")));
        }
        for k in sottochiavi(HKEY_LOCAL_MACHINE, r"SOFTWARE\Ubisoft\Launcher\Installs", KEY_WOW64_32KEY) {
            let p = valore(&k, "InstallDir").replace('/', "\\");
            let p = p.trim_end_matches('\\').to_string();
            let n = p.rsplit('\\').next().unwrap_or("").to_string();
            f.giochi.push((n, p));
        }
        f.giochi.retain(|g| !g.0.is_empty() && !g.1.is_empty());
        f
    }
}
#[cfg(windows)]
pub use w::*;

#[cfg(not(windows))]
mod l {
    //! Solo per provare il programma durante lo sviluppo.
    use super::*;
    pub fn unita() -> Vec<Unita> {
        let r = std::env::var("TT_CARTELLA").unwrap_or_else(|_| "/usr".into());
        vec![Unita { nome: r, etichetta: "prova".into(), fs: "prova".into(), totale: 0, libero: 0 }]
    }
    pub fn messaggio(t: &str, _errore: bool) {
        eprintln!("{t}");
    }
    pub fn amministratore() -> bool {
        false
    }
    pub fn riavvia_amministratore(_argomento: &str) -> bool {
        false
    }
    pub fn aggiungi_disco(ix: &mut Indice, u: &Unita, av: &(dyn Fn(u64, u64) + Sync)) -> Option<String> {
        ix.aggiungi_cartelle(&u.nome, std::path::Path::new(&u.nome), &|n| av(n, 0));
        None
    }
    /// Il journal esiste solo su Windows.
    pub enum VolumeVivo {}
    impl VolumeVivo {
        pub fn apri(_: &Unita) -> Option<Self> {
            None
        }
    }
    impl crate::mft::LeggiA for VolumeVivo {
        fn leggi_a(&self, _: u64, _: &mut [u8]) -> std::io::Result<()> {
            match *self {}
        }
    }
    impl crate::mft::Fonte for VolumeVivo {
        fn misure(&self) -> (u64, u64) {
            match *self {}
        }
        fn record(&self, _: u64) -> std::io::Result<Option<Vec<u8>>> {
            match *self {}
        }
    }
    impl crate::vivo::Volume for VolumeVivo {
        fn nuovi(&mut self) -> std::io::Result<Vec<crate::vivo::Evento>> {
            match *self {}
        }
        fn spazio(&self) -> Option<(u64, u64)> {
            match *self {}
        }
    }
    pub fn data_locale(ft: u64) -> String {
        format!("{}", ft / 864_000_000_000)
    }
    pub fn sposta_file(da: &str, a: &str) -> Result<(), String> {
        let (d, a) = (reale(da), reale(a));
        if std::fs::symlink_metadata(&a).is_ok() {
            return Err("the destination already has something with the same name".into());
        }
        std::fs::rename(d, a).map_err(|e| e.to_string())
    }
    pub fn in_uso(_: &str) -> bool {
        false
    }
    pub fn solo_nel_cloud(_: &std::fs::Metadata) -> bool {
        false
    }
    pub fn apri(p: &str) -> std::io::Result<()> {
        eprintln!("apri {p}");
        Ok(())
    }
    pub fn apri_cestino() -> std::io::Result<()> {
        Ok(())
    }
    pub const DA_OPERAZIONE: &str = "--task";
    pub fn avvio_admin_configurato() -> bool {
        false
    }
    pub fn apri_come_admin() -> bool {
        false
    }
    pub fn copia_admin_aggiornata() -> bool {
        true
    }
    pub fn configura_avvio_admin() -> Result<String, String> {
        Err("only on Windows".into())
    }
    pub fn rimuovi_avvio_admin() -> Result<String, String> {
        Ok(String::new())
    }
    pub fn mostra(p: &str) -> std::io::Result<()> {
        eprintln!("mostra {p}");
        Ok(())
    }
    pub fn fonti(imp: &Impostazioni) -> Fonti {
        Fonti { tuoi: imp.gruppi.clone(), ..Default::default() }
    }
}
#[cfg(not(windows))]
pub use l::*;
