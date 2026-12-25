//! Prove di "Libera spazio" su un finto disco C:, con il Cestino finto.
//! Su Windows: `cargo prova` (cioè `cargo test --features prova`).
#![cfg(any(not(windows), feature = "prova"))]
use std::fs;
use diskwren::cestino::{self, Stato};
use diskwren::libera::{self, *};

mod comune;
use comune::*;

fn cerca(t: &Finto) -> Vec<Proposta> {
    libera::cerca(&t.indice(), &t.fonti(), &[], "C:", &Avanza::default())
}
fn ha<'a>(v: &'a [Proposta], fine: &str) -> Option<&'a Proposta> {
    v.iter().find(|p| p.percorso.ends_with(fine))
}

#[test]
fn trova_solo_il_giusto() {
    let t = Finto::nuovo("trova");
    let a = "Users/marco";
    let tmp = format!("{a}/AppData/Local/Temp");
    t.f(&format!("{tmp}/vecchio.tmp"), &pieno(1, 5000), 30);
    t.f(&format!("{tmp}/recente.tmp"), &pieno(1, 5000), 2);
    t.f(&format!("{tmp}/misto/vecchio.bin"), &pieno(1, 5000), 90);
    t.f(&format!("{tmp}/misto/nuovo.bin"), &pieno(1, 5000), 1);
    t.f(&format!("{tmp}/segreti/chiavi.kdbx"), &pieno(1, 5000), 90);
    t.f(&format!("{tmp}/repo/.git/HEAD"), &pieno(1, 5000), 90);
    t.f(&format!("{tmp}/estratto/a/b.bin"), &pieno(1, 5000), 90);
    t.f("Users/giulia/AppData/Local/Temp/di_giulia.tmp", &pieno(1, 9000), 30);
    // cache: vera (vicini di Chromium), generica, app dello Store
    t.f(&format!("{a}/AppData/Roaming/discord/Local Storage/x"), b"dati", 90);
    t.f(&format!("{a}/AppData/Roaming/discord/Cache/f_1"), &pieno(1, 9000), 1);
    t.f(&format!("{a}/AppData/Roaming/AppStrana/Cache/importante.db"), &pieno(1, 9000), 90);
    t.f(&format!("{a}/AppData/Local/Packages/WhatsApp_x/LocalCache/chat.db"), &pieno(1, 9000), 90);
    t.f(&format!("{a}/AppData/Local/D3DSCache/s"), &pieno(1, 9000), 1);
    t.f(&format!("{a}/Downloads/film.mkv.crdownload"), &pieno(1, 9000), 20);
    t.f(&format!("{a}/Downloads/in corso.crdownload"), &pieno(1, 9000), 0);
    t.f(&format!("{a}/Desktop/Passwords.txt"), &pieno(1, 9000), 500);
    // doppioni
    let foto = pieno(7, 3 * MB);
    t.f(&format!("{a}/Pictures/mare.jpg"), &foto, 300);
    t.f(&format!("{a}/Downloads/mare (1).jpg"), &foto, 10);
    let mut quasi = foto.clone();
    quasi[MB] ^= 1; // stessa dimensione, stessi estremi, un byte diverso al centro
    t.f(&format!("{a}/Downloads/quasi.jpg"), &quasi, 10);
    let mus = pieno(9, 2 * MB);
    t.f(&format!("{a}/Music/a.mp3"), &mus, 300);
    t.f(&format!("{a}/Documents/progetto audio/a.mp3"), &mus, 100);
    let jar = pieno(5, 2 * MB);
    t.f(&format!("{a}/Desktop/server/mods/m.zip"), &jar, 100);
    t.f(&format!("{a}/Desktop/client/mods/m.zip"), &jar, 100);
    t.f("Users/giulia/Pictures/mare.jpg", &foto, 200);
    let v = cerca(&t);
    let nomi: Vec<_> = v.iter().map(|p| p.percorso.as_str()).collect();
    for si in ["vecchio.tmp", "Temp\\estratto", "di_giulia.tmp", "discord\\Cache", "D3DSCache", "film.mkv.crdownload", "mare (1).jpg", "progetto audio\\a.mp3"] {
        assert!(ha(&v, si).is_some(), "manca {si}: {nomi:#?}");
    }
    for no in ["recente.tmp", "Temp\\misto", "Temp\\segreti", "Temp\\repo", "AppStrana\\Cache", "LocalCache", "in corso.crdownload", "Passwords.txt", "quasi.jpg", "m.zip", "Pictures\\mare.jpg", "Music\\a.mp3"] {
        assert!(ha(&v, no).is_none(), "non doveva esserci {no}");
    }
    assert_eq!(v.len(), 8, "{nomi:#?}");
    assert_eq!(ha(&v, "di_giulia.tmp").unwrap().utente, "giulia");
    assert_eq!(ha(&v, "mare (1).jpg").unwrap().tieni.as_deref(), Some("C:\\Users\\marco\\Pictures\\mare.jpg"));
    assert_eq!(ha(&v, "mare (1).jpg").unwrap().livello, Livello::Verde);
    assert_eq!(ha(&v, "progetto audio\\a.mp3").unwrap().livello, Livello::Giallo);
    // mai preselezionati: file di Ale e gialli
    let s = preseleziona(&v, "marco", None, false);
    for (p, s) in v.iter().zip(&s) {
        assert_eq!(*s, p.utente == "marco" && p.livello == Livello::Verde, "{}", p.percorso);
    }
    let s = preseleziona(&v, "marco", Some(1), true);
    assert_eq!(s.iter().filter(|x| **x).count(), 1, "deve fermarsi all'obiettivo");
}

#[test]
fn giro_completo_e_annullamento() {
    let t = Finto::nuovo("giro");
    let a = "Users/marco";
    t.f(&format!("{a}/AppData/Local/Temp/dir/uno.bin"), &pieno(1, 5000), 30);
    t.f(&format!("{a}/AppData/Local/Temp/due è, & strano.tmp"), &pieno(2, 5000), 30);
    t.f(&format!("{a}/AppData/Local/D3DSCache/s"), &pieno(3, 5000), 1);
    let foto = pieno(7, 3 * MB);
    t.f(&format!("{a}/Pictures/x.png"), &foto, 300);
    t.f(&format!("{a}/Pictures/x - Copia.png"), &foto, 10);
    cestino::autoprova("C:\\Users\\marco\\AppData\\Local").unwrap();
    assert!(!fs::read_dir(t.p(&format!("{a}/AppData/Local"))).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("prova")), "l'autoprova non ha pulito");
    let l = t.fonti().luoghi;
    let v = cerca(&t);
    assert_eq!(v.len(), 4);
    let mut op = cestino::sposta(&v, &l, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 4, "{op:#?}");
    assert!(op.voci.iter().all(|v| v.nel_cestino.is_some()));
    assert!(!t.p(&format!("{a}/Pictures/x - Copia.png")).exists() && t.p(&format!("{a}/Pictures/x.png")).exists());
    // la cache è stata ricreata dal programma: non va sovrascritta
    t.f(&format!("{a}/AppData/Local/D3DSCache/nuovo"), b"n", 0);
    let e = cestino::annulla(&mut op);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].contains("D3DSCache"));
    assert_eq!(fs::read(t.p(&format!("{a}/Pictures/x - Copia.png"))).unwrap(), foto);
    assert_eq!(fs::read(t.p(&format!("{a}/AppData/Local/Temp/dir/uno.bin"))).unwrap(), pieno(1, 5000));
    assert!(t.p(&format!("{a}/AppData/Local/Temp/due è, & strano.tmp")).exists());
    assert_eq!(fs::read(t.p(&format!("{a}/AppData/Local/D3DSCache/nuovo"))).unwrap(), b"n");
    // un altro file già nel Cestino, non messo da noi, deve sopravvivere allo svuotamento
    let c = t.p("$Recycle.Bin/S-1-5-21-prova");
    fs::write(c.join("$Raltro.txt"), b"mio").unwrap();
    let e = cestino::svuota(&mut op);
    assert!(e.is_empty(), "{e:?}");
    assert!(c.join("$Raltro.txt").exists());
    assert_eq!(fs::read_dir(&c).unwrap().count(), 1);
    // il registro su disco dice la stessa cosa
    let s = cestino::storico();
    assert_eq!((s[0].quante(Stato::Ripristinato), s[0].quante(Stato::Svuotato)), (3, 1));
}

#[test]
fn ricontrolla_prima_di_agire() {
    let t = Finto::nuovo("cambi");
    let a = "Users/marco";
    let foto = pieno(7, 3 * MB);
    for n in ["a", "b", "c"] {
        let mut x = foto.clone();
        x[10] = n.as_bytes()[0];
        t.f(&format!("{a}/Pictures/{n}.png"), &x, 300);
        t.f(&format!("{a}/Downloads/{n}.png"), &x, 10);
    }
    t.f(&format!("{a}/AppData/Local/Temp/d/uno.bin"), &pieno(1, 5000), 30);
    t.f(&format!("{a}/AppData/Local/Temp/l/uno.bin"), &pieno(1, 5000), 30);
    t.f("Fuori/prezioso.bin", b"prezioso", 30);
    let v = cerca(&t);
    assert_eq!(v.len(), 5, "{v:#?}");
    // a: modificato dopo; b: sparita la copia da tenere; d: arrivato un file nuovo; l: ora è un collegamento
    t.f(&format!("{a}/Downloads/a.png"), &pieno(1, 3 * MB), 0);
    fs::remove_file(t.p(&format!("{a}/Pictures/b.png"))).unwrap();
    t.f(&format!("{a}/AppData/Local/Temp/d/nuovo.bin"), b"x", 0);
    fs::remove_dir_all(t.p(&format!("{a}/AppData/Local/Temp/l"))).unwrap();
    collega(&t.p("Fuori"), &t.p(&format!("{a}/AppData/Local/Temp/l")));
    let op = cestino::sposta(&v, &t.fonti().luoghi, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 1, "{op:#?}");
    assert_eq!(op.saltate().count(), 4);
    assert!(!t.p(&format!("{a}/Downloads/c.png")).exists());
    assert!(t.p(&format!("{a}/Downloads/a.png")).exists() && t.p(&format!("{a}/Downloads/b.png")).exists() && t.p("Fuori/prezioso.bin").exists());
}

#[test]
fn collegamento_in_mezzo_al_percorso() {
    let t = Finto::nuovo("rimando");
    t.f("Users/marco/Desktop/cart/x.bin", b"12345", 30);
    t.f("Altrove/cart/x.bin", b"12345", 30);
    let ix = t.indice();
    let l = t.fonti().luoghi;
    let p = libera::scelto(&ix, ix.trova("C:\\Users\\marco\\Desktop\\cart\\x.bin").unwrap(), &l, &[]).unwrap();
    fs::remove_dir_all(t.p("Users/marco/Desktop")).unwrap();
    collega(&t.p("Altrove"), &t.p("Users/marco/Desktop"));
    let op = cestino::sposta(&[p], &l, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 0, "{op:#?}");
    assert!(t.p("Altrove/cart/x.bin").exists());
}

#[test]
fn una_copia_resta_sempre() {
    let t = Finto::nuovo("copia");
    let foto = pieno(7, 3 * MB);
    t.f("Users/marco/Pictures/vacanza/x.png", &foto, 300);
    t.f("Users/marco/Downloads/x.png", &foto, 10);
    let l = t.fonti().luoghi;
    let mut v = cerca(&t);
    assert_eq!(v.len(), 1);
    // l'utente aggiunge a mano la cartella con la copia da tenere
    let ix = t.indice();
    v.push(libera::scelto(&ix, ix.trova("C:\\Users\\marco\\Pictures\\vacanza").unwrap(), &l, &[]).unwrap());
    let op = cestino::sposta(&v, &l, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 1, "{op:#?}");
    assert!(t.p("Users/marco/Downloads/x.png").exists());
}

#[test]
fn protezioni() {
    let t = Finto::nuovo("prot");
    let l = t.fonti().luoghi;
    let prot = ["C:\\Users\\marco\\Desktop\\Foto Nonna".to_string()];
    let v = |p: &str, c: Categoria| vietato(p, c, &l, &prot).is_some();
    use Categoria::*;
    for p in [
        "C:", "C:\\", "C:\\Users", "C:\\Users\\marco", "C:\\Users\\giulia", "C:\\Users\\marco\\Desktop", "C:\\Users\\marco\\Downloads",
        "C:\\Windows\\System32\\x.dll", "C:\\windows", "C:\\Program Files\\App", "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Gioco", "C:\\ProgramData\\x",
        "C:\\Claude\\DiskWren\\src", "C:\\pagefile.sys", "C:\\$Recycle.Bin\\S-1\\$R1", "C:\\Users\\marco\\AppData\\Local\\Google", "C:\\Users\\marco\\.ssh\\config",
        "C:\\Users\\marco\\Desktop\\Passwords.txt", "C:\\Users\\marco\\Documents\\db.KDBX", "C:\\Users\\marco\\OneDrive\\x.pdf", "C:\\Users\\marco\\Saved Games\\x",
        "C:\\Users\\marco\\Desktop\\srv\\saves\\mondo", "C:\\Users\\marco\\curseforge\\minecraft", "C:\\Users\\marco\\vm\\d.vhdx", "C:\\Users\\marco\\Desktop\\Foto Nonna",
        "C:\\Users\\marco\\Desktop\\Foto Nonna\\1.jpg", "C:\\Users\\marco\\Desktop\\..\\..\\..\\Windows\\x", "\\\\?\\C:\\Users\\marco\\x\\y", "C:\\Users\\marco\\x\\\\y", "C:\\Users\\marco\\Desktop\\a.",
        "C:\\Users\\marco\\Documents\\ledger recovery phrase.txt", "C:\\Users\\marco\\Desktop\\backup-codes.txt",
        "C:\\Users\\marco\\ntuser.dat", "relativo\\x", "C:\\Users\\marco\\Desktop\\x:flusso", "D:\\SteamLibrary\\steamapps\\common\\X",
    ] {
        assert!(v(p, Scelti), "doveva essere vietato: {p}");
        for c in [Temporanei, Cache, Doppioni, DownloadInterrotti] {
            assert!(v(p, c), "doveva essere vietato: {p} {c:?}");
        }
    }
    // ammessi
    assert!(!v("C:\\Users\\marco\\.lmstudio\\models", Scelti));
    assert!(!v("C:\\Users\\marco\\Downloads\\film.mkv", Scelti));
    assert!(!v("D:\\Vecchi backup", Scelti));
    assert!(!v("C:\\Users\\marco\\AppData\\Local\\Temp\\x", Temporanei));
    assert!(!v("C:\\Program Files (x86)\\Steam\\steamapps\\shadercache\\730", Cache));
    // la categoria non basta: il posto deve essere quello giusto
    assert!(v("C:\\Users\\marco\\Documents\\tesi.docx", Temporanei));
    assert!(v("C:\\Users\\marco\\AppData\\Local\\Temp", Temporanei));
    assert!(v("C:\\Users\\marco\\Documents\\cache", Cache));
    assert!(v("C:\\Users\\marco\\AppData\\Local\\Packages\\W\\LocalCache", Cache));
    assert!(v("C:\\Program Files (x86)\\Steam\\steamapps\\shadercache", Cache));
    assert!(v("C:\\Users\\marco\\Downloads\\film.mkv", DownloadInterrotti));
    assert_eq!(utente("C:\\Users\\giulia\\Downloads\\x"), "giulia");
    assert_eq!(utente("C:\\Users\\Public\\x"), CONDIVISI);
    // una cartella scelta a mano che contiene cose delicate
    t.f("Users/marco/Desktop/roba/interno/id.pem", b"x", 10);
    t.f("Users/marco/Desktop/codice/.git/HEAD", b"x", 10);
    let ix = t.indice();
    for p in ["roba", "codice"] {
        assert!(libera::scelto(&ix, ix.trova(&format!("C:\\Users\\marco\\Desktop\\{p}")).unwrap(), &l, &[]).is_err(), "{p}");
    }
}

const DL: &str = "Users/marco/Downloads";

#[test]
fn installer_gia_usati() {
    let t = Finto::nuovo("installer");
    let x = pieno(1, 9000);
    t.f(&format!("{DL}/GitHubDesktopSetup-x64.exe"), &x, 40);
    t.f(&format!("{DL}/Twinkle.Tray.v1.17.2.exe"), &x, 40);
    // non installato, recente, in una sottocartella, di un altro utente, nome generico
    t.f(&format!("{DL}/Sconosciuto-setup.exe"), &x, 40);
    t.f(&format!("{DL}/GitHubDesktopSetup.exe"), &x, 20);
    t.f(&format!("{DL}/portatile/Twinkle.Tray.exe"), &x, 40);
    t.f("Users/giulia/Downloads/GitHubDesktopSetup.exe", &x, 40);
    t.f(&format!("{DL}/setup.exe"), &x, 40);
    let mut f = t.fonti();
    f.nomi_installati = vec!["GitHub Desktop".into(), "Twinkle Tray 1.17.2".into(), "Setup".into()];
    let v = libera::cerca(&t.indice(), &f, &[], "C:", &Avanza::default());
    let nomi: Vec<_> = v.iter().map(|p| p.percorso.as_str()).collect();
    assert_eq!(v.len(), 2, "{nomi:#?}");
    assert!(ha(&v, "GitHubDesktopSetup-x64.exe").unwrap().motivo.contains("GitHub Desktop"));
    assert!(ha(&v, "Twinkle.Tray.v1.17.2.exe").is_some());
    assert!(v.iter().all(|p| p.cat == Categoria::Installer && p.livello == Livello::Giallo));
    assert!(preseleziona(&v, "marco", None, false).iter().all(|s| !s), "mai scelti da soli");
    // senza l'elenco dei programmi non si propone nulla
    assert!(cerca(&t).is_empty());
}

#[test]
fn archivi_gia_estratti() {
    let t = Finto::nuovo("estratti");
    let (a, b) = (pieno(1, 5000), pieno(2, 7000));
    let z = |nome: &str, file: &[(&str, &[u8])], giorni: u64| t.f(&format!("{DL}/{nome}.zip"), &zip(file), giorni);
    // estratto in una cartella col nome dell'archivio
    z("foto", &[("a.bin", &a), ("sotto/", b""), ("sotto/è.bin", &b)], 40);
    // scaricato due volte; la cartella è quella contenuta nello zip
    z("gioco (1)", &[("gioco/a.bin", &a), ("gioco/b.bin", &b)], 40);
    // no: manca un file, dimensione diversa, recente, percorsi che escono, zip rovinato
    z("manca", &[("a.bin", &a), ("b.bin", &b)], 40);
    z("diverso", &[("a.bin", &a)], 40);
    z("recente", &[("a.bin", &a)], 5);
    z("furbo", &[("../foto/a.bin", &a)], 40);
    t.f(&format!("{DL}/rovinato.zip"), &pieno(3, 9000), 40);
    let f = |n: &str, d: &[u8]| t.f(&format!("{DL}/{n}"), d, 40);
    f("foto/a.bin", &a);
    f("foto/sotto/è.bin", &b);
    f("gioco/a.bin", &a);
    f("gioco/b.bin", &b);
    f("manca/a.bin", &a);
    f("diverso/a.bin", &a[1..]);
    f("recente/a.bin", &a);
    f("furbo/a.bin", &a);
    f("rovinato/a.bin", &a);
    let v = cerca(&t);
    let nomi: Vec<_> = v.iter().map(|p| p.percorso.as_str()).collect();
    assert_eq!(v.len(), 2, "{nomi:#?}");
    assert!(v.iter().all(|p| p.cat == Categoria::Estratti && p.livello == Livello::Giallo));
    assert_eq!(ha(&v, "foto.zip").unwrap().tieni.as_deref(), Some("C:\\Users\\marco\\Downloads\\foto"));
    assert_eq!(ha(&v, "gioco (1).zip").unwrap().tieni.as_deref(), Some("C:\\Users\\marco\\Downloads\\gioco"));
    // andata e ritorno
    let l = t.fonti().luoghi;
    let mut op = cestino::sposta(&v, &l, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 2, "{op:#?}");
    assert!(!t.p(&format!("{DL}/foto.zip")).exists() && t.p(&format!("{DL}/foto/sotto/è.bin")).exists());
    assert!(cestino::annulla(&mut op).is_empty());
    assert!(t.p(&format!("{DL}/foto.zip")).exists());
}

#[test]
fn archivio_resta_se_la_cartella_non_basta() {
    let t = Finto::nuovo("nonbasta");
    let a = pieno(1, 5000);
    for n in ["cambiato", "scelto", "buono"] {
        t.f(&format!("{DL}/{n}.zip"), &zip(&[("a.bin", &a)]), 40);
        t.f(&format!("{DL}/{n}/a.bin"), &a, 40);
    }
    let l = t.fonti().luoghi;
    let mut v = cerca(&t);
    assert_eq!(v.len(), 3, "{v:#?}");
    // stessa dimensione, un solo byte diverso: solo il CRC se ne accorge
    let mut x = a.clone();
    x[2500] ^= 1;
    t.f(&format!("{DL}/cambiato/a.bin"), &x, 40);
    // l'utente sceglie anche un file della cartella estratta: qualcosa deve restare
    let ix = t.indice();
    v.push(libera::scelto(&ix, ix.trova("C:\\Users\\marco\\Downloads\\scelto\\a.bin").unwrap(), &l, &[]).unwrap());
    let op = cestino::sposta(&v, &l, &[], false, &Avanza::default()).unwrap();
    assert!(!t.p(&format!("{DL}/buono.zip")).exists(), "{op:#?}");
    assert!(t.p(&format!("{DL}/cambiato.zip")).exists(), "{op:#?}");
    assert!(t.p(&format!("{DL}/scelto.zip")).exists(), "{op:#?}");
}

#[test]
fn installer_ed_estratti_solo_al_loro_posto() {
    let t = Finto::nuovo("posto");
    let l = t.fonti().luoghi;
    let v = |p: &str, c: Categoria| vietato(p, c, &l, &["C:\\Users\\marco\\Downloads\\mio.zip".to_string()]).is_some();
    use Categoria::*;
    assert!(!v("C:\\Users\\marco\\Downloads\\x.exe", Installer) && !v("C:\\Users\\marco\\Downloads\\x.msi", Installer));
    assert!(!v("C:\\Users\\marco\\Desktop\\x.zip", Estratti));
    assert!(!v("C:\\Users\\marco\\Downloads\\x.7z", Estratti) && !v("C:\\Users\\marco\\Downloads\\X.RAR", Estratti));
    for p in ["C:\\Users\\marco\\Downloads\\app\\x.exe", "C:\\Users\\marco\\Desktop\\x.exe", "C:\\Windows\\x.exe", "C:\\Program Files\\A\\x.exe", "C:\\Users\\marco\\Downloads\\x.pdf"] {
        assert!(v(p, Installer), "{p}");
    }
    for p in ["C:\\Users\\marco\\Documents\\x.zip", "C:\\Users\\marco\\Downloads\\a\\x.zip", "C:\\Users\\marco\\Downloads\\mio.zip", "C:\\Users\\marco\\Downloads\\password.zip", "C:\\Users\\marco\\Downloads\\x.exe"] {
        assert!(v(p, Estratti), "{p}");
    }
}

/// Contenuto degli archivi in `tests/dati`, fatti con WinRAR 7 e con il `tar` di Windows.
fn gioco() -> Vec<(&'static str, Vec<u8>)> {
    vec![("leggimi.txt", "riga di prova\n".repeat(60).into_bytes()), ("sotto/perché.txt", b"contenuto inventato".to_vec()), ("vuoto.txt", vec![])]
}
/// Un .rar vecchio formato (fino alla versione 4), che WinRAR 7 non crea più.
fn rar4(file: &[(&str, &[u8])], flag_file: u16) -> Vec<u8> {
    let crc = |b: &[u8]| {
        let mut c = diskwren::archivio::Crc::default();
        c.aggiungi(b);
        c.valore()
    };
    let blocco = |tipo: u8, flag: u16, corpo: &[u8]| {
        let mut b = vec![tipo];
        b.extend(flag.to_le_bytes());
        b.extend((corpo.len() as u16 + 7).to_le_bytes());
        b.extend(corpo);
        let mut out = (crc(&b) as u16).to_le_bytes().to_vec();
        out.extend(b);
        out
    };
    let mut out = b"Rar!\x1A\x07\x00".to_vec();
    out.extend(blocco(0x73, 0, &[0; 6]));
    for (nome, dati) in file {
        let mut c = vec![];
        c.extend((dati.len() as u32).to_le_bytes());
        c.extend((dati.len() as u32).to_le_bytes());
        c.push(2);
        c.extend(crc(dati).to_le_bytes());
        c.extend([0, 0, 0, 0, 29, 0x30]);
        c.extend((nome.len() as u16).to_le_bytes());
        c.extend(32u32.to_le_bytes());
        c.extend(nome.as_bytes());
        out.extend(blocco(0x74, 0x8000 | flag_file, &c));
        out.extend(*dati);
    }
    out.extend(blocco(0x7B, 0x4000, &[]));
    out
}

#[test]
fn legge_7z_e_rar() {
    let t = Finto::nuovo("formati");
    let a = pieno(1, 5000);
    let r4 = rar4(&[("gioco\\a.bin", &a), ("gioco\\b.txt", b"ciao")], 0);
    let veri: [(&str, &[u8]); 2] = [("rar5.rar", include_bytes!("dati/rar5.rar")), ("set.7z", include_bytes!("dati/set.7z"))];
    let elenco = |n: &str, d: &[u8]| {
        t.f(&format!("{DL}/{n}"), d, 40);
        diskwren::archivio::elenco(&format!("C:\\Users\\marco\\Downloads\\{n}"))
    };
    for (n, d) in veri {
        let mut v: Vec<_> = elenco(n, d).unwrap_or_else(|| panic!("{n}")).into_iter().map(|x| (x.nome, x.size)).collect();
        v.sort();
        let giusto: Vec<_> = gioco().into_iter().map(|(k, c)| (format!("gioco\\{}", k.replace('/', "\\")), c.len() as u64)).collect();
        assert_eq!(v, giusto, "{n}");
    }
    let v = elenco("quattro.rar", &r4).unwrap();
    assert_eq!(v.iter().map(|x| (x.nome.as_str(), x.size)).collect::<Vec<_>>(), [("gioco\\a.bin", 5000), ("gioco\\b.txt", 4)]);
    // elenco cifrato; senza CRC32; a cavallo di più parti; con password; percorsi che escono
    assert!(elenco("cifrato.rar", include_bytes!("dati/cifrato.rar")).is_none());
    assert!(elenco("blake.rar", include_bytes!("dati/blake.rar")).is_none());
    for f in [1, 2, 4] {
        assert!(elenco("x.rar", &rar4(&[("a.bin", &a)], f)).is_none(), "{f}");
    }
    assert!(elenco("x.rar", &rar4(&[("..\\a.bin", &a)], 0)).is_none());
    // tagliati o rovinati in qualunque punto: mai un blocco, mai un elenco più corto del vero
    let corto = rar4(&[("a.txt", b"uno"), ("b.txt", b"due")], 0);
    for (n, d) in [veri[0], veri[1], ("corto.rar", &corto)] {
        let tutti = elenco(n, d).unwrap().len();
        for k in 0..d.len() {
            let mut x = d.to_vec();
            x[k] ^= 0x41;
            for y in [&x[..], &d[..k]] {
                if let Some(v) = diskwren::archivio::leggi(&mut std::io::Cursor::new(y), y.len() as u64) {
                    assert_eq!(v.len(), tutti, "{n} {k}");
                }
            }
        }
    }
}

#[test]
fn sette_zip_e_rar_gia_estratti() {
    let t = Finto::nuovo("estratti7");
    let a = pieno(1, 5000);
    t.f(&format!("{DL}/nuovo.rar"), include_bytes!("dati/rar5.rar"), 40);
    t.f(&format!("{DL}/set.7z"), include_bytes!("dati/set.7z"), 40);
    t.f(&format!("{DL}/vecchio.rar"), &rar4(&[("a.bin", &a)], 0), 40);
    // uno estratto dentro una cartella col suo nome, l'altro nella cartella che contiene
    for (k, c) in gioco() {
        t.f(&format!("{DL}/gioco/{k}"), &c, 40);
        t.f(&format!("{DL}/set/gioco/{k}"), &c, 40);
    }
    t.f(&format!("{DL}/vecchio/a.bin"), &a, 40);
    let v = cerca(&t);
    let nomi: Vec<_> = v.iter().map(|p| (p.percorso.as_str(), p.tieni.as_deref())).collect();
    assert_eq!(v.len(), 3, "{nomi:#?}");
    assert!(v.iter().all(|p| p.cat == Categoria::Estratti && p.livello == Livello::Giallo));
    // un byte diverso dopo l'analisi: quel .7z resta
    let mut x = gioco()[0].1.clone();
    x[400] ^= 1;
    t.f(&format!("{DL}/set/gioco/leggimi.txt"), &x, 40);
    let mut op = cestino::sposta(&v, &t.fonti().luoghi, &[], false, &Avanza::default()).unwrap();
    assert_eq!(op.quante(Stato::NelCestino), 2, "{op:#?}");
    assert!(t.p(&format!("{DL}/set.7z")).exists());
    assert!(cestino::annulla(&mut op).is_empty());
    assert!(t.p(&format!("{DL}/nuovo.rar")).exists() && t.p(&format!("{DL}/vecchio.rar")).exists());
}

#[test]
fn impostazioni_salvate_in_italiano_valgono_ancora() {
    use diskwren::ricerca::Colonna;
    use diskwren::sistema::{self, Impostazioni};
    let t = Finto::nuovo("impostazioni");
    let f = sistema::file_impostazioni();
    assert!(f.starts_with(&t.r));
    fs::create_dir_all(f.parent().unwrap()).unwrap();
    fs::write(&f, r#"{"dischi":["C:"],"protette":["C:\\X"],"ordine":{"per":"Data di modifica","cresce":false,"poi":"Dimensione","poi_cresce":true}}"#).unwrap();
    for _ in 0..2 {
        let i = Impostazioni::carica();
        assert_eq!(i.protette, ["C:\\X"]);
        assert!(matches!(i.ordine.per, Colonna::Data) && matches!(i.ordine.poi, Some((Colonna::Dimensione, true))));
        i.salva().unwrap(); // e il secondo giro rilegge ciò che ha scritto la versione inglese
    }
    assert!(Colonna::TUTTE.iter().all(|c| c.titolo() != c.salvata()));
}
