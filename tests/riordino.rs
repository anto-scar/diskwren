//! Prove del riordino di Desktop, Download, Documenti, Immagini e Video su un finto disco C:.
//! Su Windows: `cargo prova` (cioè `cargo test --features prova`).
#![cfg(any(not(windows), feature = "prova"))]
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use diskwren::cestino::{self, Operazione, Stato};
use diskwren::libera::{Avanza, Livello};
use diskwren::riordino::{self, *};
mod comune;
use comune::*;

const D: &str = "Users/marco/Desktop";
const DL: &str = "Users/marco/Downloads";
const DOC: &str = "Users/marco/Documents";

fn scelta(per: Criterio) -> Scelta {
    Scelta { per, poi: None, mesi: true }
}
/// Le cartelle standard dell'utente, che su un PC vero ci sono sempre.
fn finto(n: &str) -> Finto {
    let t = Finto::nuovo(n);
    for c in ["Desktop", "Downloads", "Documents", "Pictures", "Videos", "Music"] {
        fs::create_dir_all(t.p(&format!("Users/marco/{c}"))).unwrap();
    }
    t
}
fn piano(t: &Finto, s: Scelta) -> Piano {
    piano_di(t, Luogo::Desktop, s)
}
fn piano_di(t: &Finto, l: Luogo, s: Scelta) -> Piano {
    riordino::proponi(&t.indice(), &t.fonti().luoghi, &[], l, &s).unwrap()
}
/// Cartella proposta per un elemento, relativa a quella dell'utente.
fn va<'a>(p: &'a Piano, nome: &str) -> Option<&'a str> {
    p.sposta.iter().find(|s| s.nome() == nome).map(|s| s.cartella().strip_prefix("C:\\Users\\marco\\").unwrap())
}
fn perche<'a>(v: &'a [Fermo], nome: &str) -> &'a str {
    v.iter().find(|f| f.percorso.ends_with(&format!("\\{nome}"))).map_or("NON C'È", |f| &f.motivo)
}
fn esegui(t: &Finto, p: &[Spostamento]) -> Operazione {
    cestino::riordina(p, &t.fonti().luoghi, &[], &Avanza::default()).unwrap()
}
/// Tutto ciò che c'è sotto una cartella: percorso -> contenuto (le cartelle senza).
fn foto(t: &Finto) -> BTreeMap<String, Option<Vec<u8>>> {
    fn giro(r: &Path, p: &Path, m: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            let q = e.path();
            let n = q.strip_prefix(r).unwrap().to_string_lossy().replace('\\', "/");
            if q.is_dir() {
                m.insert(n, None);
                giro(r, &q, m);
            } else {
                m.insert(n, Some(fs::read(&q).unwrap()));
            }
        }
    }
    let mut m = BTreeMap::new();
    giro(&t.r, &t.p("Users"), &mut m);
    m
}

#[test]
fn consigliato_segue_i_criteri() {
    let t = finto("consigliato");
    let f = |n: &str, g: u64| t.f(&format!("{D}/{n}"), n.as_bytes(), g);
    f("Gioco.lnk", 900);
    f("sito.url", 900);
    f("desktop.ini", 900);
    f("nuovo.pdf", 3);
    // R2: la cartella c'è già, anche con un altro nome, e basta un file solo
    t.f(&format!("{DOC}/Università/vecchio.pdf"), b"x", 500);
    f("appunti fisica.pdf", 40);
    // R3: tre file dello stesso argomento fanno una cartella nuova
    for n in ["fattura gas.pdf", "Fattura_luce.pdf", "bolletta-acqua.pdf"] {
        f(n, 40);
    }
    // argomento con un file solo: si passa al tipo
    f("ricetta torta.docx", 40);
    // R4 e R5
    f("disegno.png", 40);
    for k in 1..=3 {
        f(&format!("Screenshot {k}.png"), 40);
    }
    f("canzone.mp3", 40);
    // R6
    for k in 1..=3 {
        f(&format!("relazione {k}.docx"), 800);
    }
    f("installa.exe", 400);
    f("strano.xyz", 400);
    f("Passwords.txt", 400);
    let p = piano(&t, scelta(Criterio::Consigliato));
    assert_eq!(va(&p, "appunti fisica.pdf"), Some("Documents\\Università"));
    for n in ["fattura gas.pdf", "Fattura_luce.pdf", "bolletta-acqua.pdf"] {
        assert_eq!(va(&p, n), Some("Documents\\Invoices"), "{n}");
    }
    assert_eq!(va(&p, "ricetta torta.docx"), Some("Documents"));
    assert_eq!(va(&p, "disegno.png"), Some("Pictures"));
    let s = va(&p, "Screenshot 1.png").unwrap();
    assert!(s.starts_with("Pictures\\Screenshots\\20") && s.len() == "Pictures\\Screenshots\\2026-12".len(), "{s}");
    assert_eq!(va(&p, "canzone.mp3"), Some("Music"));
    assert!(va(&p, "relazione 1.docx").unwrap().starts_with("Documents\\Archive"), "{p:#?}");
    assert_eq!(perche(&p.restano, "Gioco.lnk"), "Shortcut");
    assert_eq!(perche(&p.restano, "sito.url"), "Shortcut");
    assert!(perche(&p.restano, "nuovo.pdf").contains("14 days"));
    assert!(perche(&p.restano, "Passwords.txt").contains("password"));
    assert!(perche(&p.decidi, "installa.exe").contains("rogram"));
    assert!(perche(&p.decidi, "strano.xyz").contains("Unknown file type"));
    assert_eq!(p.icone(), 19, "tutto tranne desktop.ini deve comparire una volta sola");
    assert!(p.sposta.iter().all(|s| s.livello == Livello::Verde && !s.motivo.is_empty()));
}

#[test]
fn limiti_delle_cartelle_nuove() {
    let t = finto("limiti");
    for (n, g) in [("a.pdf", 40), ("b.pdf", 400), ("c.pdf", 800), ("d.zip", 40), ("e.zip", 41)] {
        t.f(&format!("{D}/{n}"), b"x", g);
    }
    // tre anni diversi: nessun anno arriva a 3 file, e "Per data" da sola non ha senso
    let p = piano(&t, Scelta { per: Criterio::Data, poi: None, mesi: false });
    assert!(va(&p, "c.pdf").is_none());
    assert!(perche(&p.decidi, "c.pdf").contains("fewer than 3"), "{p:#?}");
    // due archivi non bastano per la cartella Archivi
    let p = piano(&t, scelta(Criterio::Tipo));
    assert!(perche(&p.decidi, "d.zip").contains("fewer than 3"));
    assert_eq!(va(&p, "a.pdf"), Some("Documents"));
    // se c'è già, sì
    fs::create_dir_all(t.p(&format!("{DOC}/archivi"))).unwrap();
    let p = piano(&t, scelta(Criterio::Tipo));
    assert_eq!(va(&p, "d.zip"), Some("Documents\\archivi"));
    // un omonimo a destinazione: decide l'utente
    t.f(&format!("{DOC}/A.PDF"), b"altro", 40);
    let p = piano(&t, scelta(Criterio::Tipo));
    assert!(perche(&p.decidi, "a.pdf").contains("same name"));
}

#[test]
fn ogni_criterio_e_combinazioni() {
    let t = finto("criteri");
    for k in 0..3 {
        t.f(&format!("{D}/foto{k}.png"), b"x", 40);
        t.f(&format!("{D}/testo{k}.pdf"), b"x", 40);
        t.f(&format!("{D}/fattura{k}.pdf"), b"x", 800);
    }
    assert_eq!(va(&piano(&t, scelta(Criterio::Dimensione)), "foto1.png"), Some("Documents\\By size\\Small"));
    let p = piano(&t, scelta(Criterio::Uso));
    assert_eq!(va(&p, "foto1.png"), Some("Documents\\Recent"));
    assert!(va(&p, "fattura1.pdf").unwrap().starts_with("Documents\\Archive\\20"));
    let p = piano(&t, scelta(Criterio::Data));
    assert!(va(&p, "testo1.pdf").unwrap().starts_with("Documents\\By date\\20"));
    let p = piano(&t, scelta(Criterio::Argomento));
    assert_eq!(va(&p, "fattura1.pdf"), Some("Documents\\Invoices"));
    assert_eq!(perche(&p.decidi, "foto1.png"), "No criterion matches");
    let c = |per, poi| piano(&t, Scelta { per, poi: Some(poi), mesi: false });
    let p = c(Criterio::Tipo, Criterio::Data);
    assert!(va(&p, "foto1.png").unwrap().starts_with("Pictures\\20"), "{p:#?}");
    // senza argomento vale il secondo criterio
    let p = c(Criterio::Argomento, Criterio::Tipo);
    assert_eq!(va(&p, "fattura1.pdf"), Some("Documents\\Invoices\\Documents"));
    assert_eq!(va(&p, "foto1.png"), Some("Pictures"));
    // qualunque scelta: mai più di 3 livelli nuovi, mai cartelle nuove per meno di 3 file
    let ix = t.indice();
    for per in Criterio::SEMPLICI {
        for poi in Criterio::SEMPLICI {
            let p = c(per, poi);
            assert_eq!(p.icone(), 9);
            for n in cartelle_nuove(&ix, p.sposta.iter()) {
                let q = p.sposta.iter().filter(|s| format!("{}\\", s.cartella()).starts_with(&format!("{n}\\"))).count();
                assert!(q >= MINIMO_CARTELLA, "{per:?}+{poi:?}: {n} per {q}");
                assert!(n.split('\\').count() <= 4 + LIVELLI_NUOVI, "{n}");
            }
        }
    }
}

#[test]
fn cartelle_intere_o_ferme() {
    let t = finto("cartelle");
    for k in 0..4 {
        t.f(&format!("{D}/Vacanza al mare/{k}.jpg"), b"x", 40);
        t.f(&format!("{D}/recente/{k}.jpg"), b"x", 40);
        t.f(&format!("{D}/mista/{k}.{}", ["jpg", "pdf", "zip", "mp3"][k]), b"x", 40);
    }
    t.f(&format!("{D}/recente/ieri.jpg"), b"x", 1);
    t.f(&format!("{D}/app/src/main.rs"), b"x", 400);
    t.f(&format!("{D}/app/Cargo.toml"), b"x", 400);
    t.f(&format!("{D}/raccolta/altro/.git/HEAD"), b"x", 400);
    t.f(&format!("{D}/server/saves/mondo.dat"), b"x", 400);
    t.f(&format!("{D}/portatile/prog.exe"), b"x", 400);
    t.f(&format!("{D}/chiavi/id.pem"), b"x", 400);
    t.f(&format!("{D}/Scuola/tema.docx"), b"x", 400);
    t.f(&format!("{D}/compiti.pdf"), b"x", 400);
    let p = piano(&t, scelta(Criterio::Consigliato));
    assert_eq!(va(&p, "Vacanza al mare"), Some("Pictures"));
    assert_eq!(p.sposta.iter().find(|s| s.dir).unwrap().livello, Livello::Giallo, "le cartelle non partono selezionate");
    assert!(perche(&p.restano, "recente").contains("14 days"));
    assert!(perche(&p.restano, "app").contains("project") && perche(&p.restano, "raccolta").contains("project"));
    assert!(perche(&p.restano, "server").contains("saves"));
    assert!(perche(&p.restano, "chiavi").contains("Protected"));
    assert!(perche(&p.decidi, "portatile").contains("rogram"));
    assert!(perche(&p.decidi, "mista").contains("No criterion"));
    // la cartella Scuola sul Desktop è quella giusta: resta lì e riceve i compiti
    assert_eq!(va(&p, "compiti.pdf"), Some("Desktop\\Scuola"));
    assert!(perche(&p.restano, "Scuola").contains("right folder"));
    // cartelle protette dall'utente: né da spostare né come destinazione
    let prot = ["C:\\Users\\marco\\Desktop\\Vacanza al mare".to_string(), "C:\\Users\\marco\\Desktop\\Scuola".into()];
    let q = riordino::proponi(&t.indice(), &t.fonti().luoghi, &prot, Luogo::Desktop, &scelta(Criterio::Consigliato)).unwrap();
    assert!(perche(&q.restano, "Vacanza al mare").contains("you protected"));
    assert_eq!(va(&q, "compiti.pdf"), Some("Documents"));
    // spostata e rimessa a posto intera
    let prima = foto(&t);
    let cart: Vec<Spostamento> = p.sposta.iter().filter(|s| s.dir).cloned().collect();
    let mut op = esegui(&t, &cart);
    assert_eq!(op.quante(Stato::Spostato), 1, "{op:#?}");
    assert!(t.p("Users/marco/Pictures/Vacanza al mare/3.jpg").exists());
    assert!(cestino::annulla(&mut op).is_empty());
    assert_eq!(foto(&t), prima);
}

#[test]
fn giro_completo_e_annullamento() {
    let t = finto("giro");
    for n in ["fattura è, & strana.pdf", "fattura 2.pdf", "fattura 3.pdf", "musica.mp3"] {
        t.f(&format!("{D}/{n}"), n.as_bytes(), 40);
    }
    cestino::autoprova_spostamento("C:\\Users\\marco\\AppData\\Local").unwrap();
    t.f("Users/marco/AppData/Local/x", b"x", 1);
    assert_eq!(fs::read_dir(t.p("Users/marco/AppData/Local")).unwrap().count(), 1, "l'autoprova non ha pulito");
    let prima = foto(&t);
    let p = piano(&t, scelta(Criterio::Consigliato));
    assert_eq!(foto(&t), prima, "la proposta non deve toccare nulla");
    assert_eq!(cartelle_nuove(&t.indice(), p.sposta.iter()), ["C:\\Users\\marco\\Documents\\Invoices"]);
    let mut op = esegui(&t, &p.sposta);
    assert_eq!((op.quante(Stato::Spostato), op.create.len()), (4, 1), "{op:#?}");
    assert_eq!(fs::read(t.p(&format!("{DOC}/Invoices/fattura è, & strana.pdf"))).unwrap(), "fattura è, & strana.pdf".as_bytes());
    assert_eq!(fs::read_dir(t.p(D)).unwrap().count(), 0);
    // il registro riletto dal disco basta per annullare, e non si mescola con Libera spazio
    assert!(cestino::storico().is_empty());
    let mut letto = cestino::storico_riordini().remove(0);
    assert_eq!(letto.quante(Stato::Spostato), 4);
    assert!(cestino::annulla(&mut letto).is_empty());
    assert_eq!(foto(&t), prima, "dopo l'annullamento tutto è com'era, anche le cartelle");
    // annullare due volte non fa danni
    assert!(cestino::annulla(&mut op).len() == 4 && foto(&t) == prima);
}

#[test]
fn annulla_non_sovrascrive() {
    let t = finto("annulla");
    for k in 1..=3 {
        t.f(&format!("{D}/fattura {k}.pdf"), b"vecchio", 40);
    }
    let mut op = esegui(&t, &piano(&t, scelta(Criterio::Consigliato)).sposta);
    // intanto l'utente ha creato un omonimo sul Desktop e messo un suo file nella cartella nuova
    t.f(&format!("{D}/fattura 1.pdf"), b"nuovo", 0);
    t.f(&format!("{DOC}/Invoices/mio.pdf"), b"mio", 0);
    let e = cestino::annulla(&mut op);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(fs::read(t.p(&format!("{D}/fattura 1.pdf"))).unwrap(), b"nuovo");
    assert_eq!(fs::read(t.p(&format!("{DOC}/Invoices/fattura 1.pdf"))).unwrap(), b"vecchio");
    assert_eq!(fs::read(t.p(&format!("{DOC}/Invoices/mio.pdf"))).unwrap(), b"mio");
    // tolto l'omonimo, il resto si annulla al secondo tentativo
    fs::remove_file(t.p(&format!("{D}/fattura 1.pdf"))).unwrap();
    assert!(cestino::annulla(&mut op).is_empty());
    assert_eq!(fs::read(t.p(&format!("{D}/fattura 1.pdf"))).unwrap(), b"vecchio");
}

#[test]
fn ricontrolla_prima_di_spostare() {
    let t = finto("ricontrolla");
    for n in ["cambiato", "sparito", "omonimo", "buono"] {
        t.f(&format!("{D}/{n}.pdf"), b"x", 40);
    }
    t.f(&format!("{D}/album/1.jpg"), b"x", 40);
    let p = piano(&t, scelta(Criterio::Tipo)).sposta;
    assert_eq!(p.len(), 5);
    t.f(&format!("{D}/cambiato.pdf"), b"diverso", 0);
    fs::remove_file(t.p(&format!("{D}/sparito.pdf"))).unwrap();
    t.f(&format!("{DOC}/omonimo.pdf"), b"altro", 40);
    t.f(&format!("{D}/album/2.jpg"), b"x", 0);
    let op = esegui(&t, &p);
    assert_eq!((op.quante(Stato::Spostato), op.saltate().count()), (1, 4), "{op:#?}");
    assert!(t.p(&format!("{DOC}/buono.pdf")).exists());
    assert_eq!(fs::read(t.p(&format!("{DOC}/omonimo.pdf"))).unwrap(), b"altro");
    assert!(t.p(&format!("{D}/omonimo.pdf")).exists() && t.p(&format!("{D}/album/2.jpg")).exists());
}

#[test]
fn proposte_manomesse_rifiutate() {
    // anche se una proposta fosse sbagliata, `cestino` non la esegue
    let t = finto("manomesse");
    t.f(&format!("{D}/a.pdf"), b"x", 40);
    t.f("Windows/x.txt", b"x", 40);
    t.f("Altrove/tieni", b"x", 40);
    fs::create_dir_all(t.p("Users/giulia/Documents")).unwrap();
    collega(&t.p("Altrove"), &t.p(&format!("{DOC}/finta")));
    let buona = piano(&t, scelta(Criterio::Tipo)).sposta.remove(0);
    for d in [
        "C:\\Windows\\a.pdf", "C:\\Program Files\\a.pdf", "C:\\Claude\\a.pdf", "C:\\Users\\marco\\AppData\\a.pdf", "C:\\Users\\giulia\\Documents\\a.pdf",
        "D:\\a\\a.pdf", "C:\\Users\\marco\\Documents\\b.pdf", "C:\\Users\\marco\\Documents\\..\\a.pdf", "C:\\Users\\marco\\Documents\\finta\\a.pdf",
        "C:\\Users\\marco\\Desktop\\a.pdf",
    ] {
        let op = esegui(&t, &[Spostamento { destinazione: d.into(), ..buona.clone() }]);
        assert_eq!(op.quante(Stato::Spostato), 0, "{d}: {op:#?}");
        assert!(t.p(&format!("{D}/a.pdf")).exists(), "{d}");
    }
    let op = esegui(&t, &[Spostamento { percorso: "C:\\Windows\\x.txt".into(), destinazione: "C:\\Users\\marco\\Documents\\x.txt".into(), ..buona }]);
    assert_eq!(op.quante(Stato::Spostato), 0);
    assert_eq!(fs::read_dir(t.p("Altrove")).unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn file_aperto_non_si_sposta() {
    let t = finto("open");
    t.f(&format!("{D}/a.pdf"), b"x", 40);
    let p = piano(&t, scelta(Criterio::Tipo)).sposta;
    let aperto = fs::File::open(t.p(&format!("{D}/a.pdf"))).unwrap();
    let op = esegui(&t, &p);
    assert!(op.saltate().next().is_some_and(|x| x.1.contains("open")), "{op:#?}");
    drop(aperto);
}

#[test]
fn annulla_rifiuta_un_registro_manomesso() {
    let t = finto("registro");
    t.f(&format!("{D}/a.pdf"), b"x", 40);
    t.f("Windows/System32/vero.dll", b"vero", 40);
    let mut op = esegui(&t, &piano(&t, scelta(Criterio::Tipo)).sposta);
    let buona = op.voci[0].clone();
    for (da, a) in [
        (buona.destinazione.clone().unwrap(), "C:\\Windows\\System32\\finto.dll".to_string()),
        ("C:\\Windows\\System32\\vero.dll".into(), buona.percorso.clone()),
    ] {
        op.voci[0].destinazione = Some(da);
        op.voci[0].percorso = a;
        assert_eq!(cestino::annulla(&mut op).len(), 1);
    }
    assert_eq!(fs::read_dir(t.p("Windows/System32")).unwrap().count(), 1);
    op.voci[0] = buona;
    assert!(cestino::annulla(&mut op).is_empty() && t.p(&format!("{D}/a.pdf")).exists());
}

#[test]
fn download_segue_le_sue_regole() {
    let t = finto("download");
    let f = |n: &str, g: u64| t.f(&format!("{DL}/{n}"), n.as_bytes(), g);
    f("recente.pdf", 3);
    f("film.mkv.crdownload", 40);
    f("setup-esempio.exe", 40);
    f("altro.msi", 40);
    // E6: accanto c'è già la cartella estratta
    f("foto mare.zip", 40);
    f("Foto Mare/1.jpg", 40);
    f("codice.tar.gz", 40);
    f("codice (1).zip", 40);
    f("codice/leggimi.txt", 40);
    for k in 1..=3 {
        f(&format!("pacchetto {k}.zip"), 40);
    }
    f("relazione.docx", 40);
    f("sfondo.png", 40);
    f("bolletta.pdf", 40);
    f("fatture/vecchia.pdf", 40);
    // ciò che è sul Desktop non c'entra
    t.f(&format!("{D}/scrivania.pdf"), b"x", 40);
    let p = piano_di(&t, Luogo::Download, scelta(Criterio::Consigliato));
    assert!(perche(&p.restano, "recente.pdf").contains("14 days"));
    assert!(perche(&p.restano, "film.mkv.crdownload").contains("Incomplete"));
    assert!(perche(&p.decidi, "setup-esempio.exe").contains("Installer") && perche(&p.decidi, "altro.msi").contains("Installer"));
    assert!(perche(&p.decidi, "foto mare.zip").contains("already be extracted"), "{p:#?}");
    assert!(perche(&p.decidi, "codice.tar.gz").contains("already be extracted") && perche(&p.decidi, "codice (1).zip").contains("already be extracted"));
    assert_eq!(va(&p, "pacchetto 2.zip"), Some("Documents\\Compressed files"));
    assert_eq!(va(&p, "relazione.docx"), Some("Documents"));
    assert_eq!(va(&p, "sfondo.png"), Some("Pictures"));
    // una cartella adatta dentro Download vale, e resta dov'è
    assert_eq!(va(&p, "bolletta.pdf"), Some("Downloads\\fatture"));
    assert!(perche(&p.restano, "fatture").contains("right folder"));
    assert_eq!(p.icone(), 16);
    assert!(p.sposta.iter().all(|s| Luogo::di(&s.percorso) == Some(Luogo::Download)));
    // andata e ritorno
    let prima = foto(&t);
    let mut op = esegui(&t, &p.sposta);
    assert_eq!(op.quante(Stato::Spostato), p.sposta.len(), "{op:#?}");
    assert!(t.p(&format!("{DOC}/Compressed files/pacchetto 1.zip")).exists() && t.p(&format!("{D}/scrivania.pdf")).exists());
    assert!(cestino::annulla(&mut op).is_empty());
    assert_eq!(foto(&t), prima);
}

#[test]
fn dal_desktop_non_si_finisce_in_download() {
    let t = finto("passaggio");
    t.f(&format!("{DL}/Fatture/x.pdf"), b"x", 40);
    t.f(&format!("{D}/bolletta.pdf"), b"x", 40);
    assert_eq!(va(&piano(&t, scelta(Criterio::Consigliato)), "bolletta.pdf"), Some("Documents"));
}

#[test]
fn documenti_solo_file_sciolti() {
    let t = finto("documenti");
    let f = |n: &str, g: u64| t.f(&format!("{DOC}/{n}"), n.as_bytes(), g);
    for k in 1..=3 {
        f(&format!("fattura {k}.pdf"), 40);
    }
    f("compiti.docx", 40);
    f("Scuola/vecchio.docx", 40);
    f("relazione.docx", 40);
    f("recente.docx", 3);
    f("gatto.png", 40);
    f("password.txt", 40);
    f("prova.xyz", 40);
    // cartelle dell'utente: anche se piene di foto, o vuote, non si toccano
    f("Gite/1.jpg", 40);
    fs::create_dir_all(t.p(&format!("{DOC}/Vuota"))).unwrap();
    // sul Desktop c'è una cartella adatta, ma da Documenti non ci si torna
    t.f(&format!("{D}/Ricette/x.txt"), b"x", 40);
    f("ricetta torta.docx", 40);
    let p = piano_di(&t, Luogo::Documenti, scelta(Criterio::Consigliato));
    assert_eq!(va(&p, "fattura 2.pdf"), Some("Documents\\Invoices"));
    assert_eq!(va(&p, "compiti.docx"), Some("Documents\\Scuola"));
    assert_eq!(va(&p, "gatto.png"), Some("Pictures"));
    for n in ["relazione.docx", "ricetta torta.docx"] {
        assert!(perche(&p.restano, n).contains("Already in the right folder"), "{n}: {p:#?}");
    }
    for n in ["Scuola", "Gite", "Vuota"] {
        assert!(perche(&p.restano, n).contains("Your folder"), "{n}: {p:#?}");
    }
    assert!(perche(&p.restano, "recente.docx").contains("14 days"));
    assert!(perche(&p.restano, "password.txt").contains("Protected"));
    assert!(perche(&p.decidi, "prova.xyz").contains("Unknown file type"));
    assert_eq!((p.icone(), p.sposta.len()), (13, 5));
    // qualunque criterio si scelga, nessuna cartella si muove
    for c in Criterio::TUTTI {
        for l in [Luogo::Documenti, Luogo::Immagini, Luogo::Video] {
            assert!(piano_di(&t, l, scelta(c)).sposta.iter().all(|s| !s.dir && Luogo::di(&s.percorso) == Some(l)), "{c:?} {l:?}");
        }
    }
    // andata e ritorno
    let prima = foto(&t);
    let mut op = esegui(&t, &p.sposta);
    assert_eq!(op.quante(Stato::Spostato), 5, "{op:#?}");
    assert!(t.p(&format!("{DOC}/Invoices/fattura 1.pdf")).exists() && t.p("Users/marco/Pictures/gatto.png").exists());
    assert!(cestino::annulla(&mut op).is_empty());
    assert_eq!(foto(&t), prima);
}

#[test]
fn immagini_e_video_si_ordinano_dentro() {
    let t = finto("media");
    let (im, vi) = ("Users/marco/Pictures", "Users/marco/Videos");
    let f = |p: String| t.f(&p, p.as_bytes(), 40);
    for k in 1..=3 {
        f(format!("{im}/IMG_2025011{k}.jpg"));
        f(format!("{im}/viaggio roma {k}.jpg"));
        f(format!("{vi}/Screen_Recording_2025021{k}.mp4"));
    }
    f(format!("{im}/sfondo.png"));
    f(format!("{im}/bolletta luce.pdf"));
    f(format!("{vi}/film.mkv"));
    f(format!("{vi}/Captures/x.mp4"));
    // in Documenti c'è una cartella Viaggi, ma le foto restano in Immagini
    f(format!("{DOC}/Viaggi/biglietto.pdf"));
    let p = piano_di(&t, Luogo::Immagini, scelta(Criterio::Consigliato));
    assert_eq!(va(&p, "IMG_20250112.jpg"), Some("Pictures\\Photos\\2025-01"));
    assert_eq!(va(&p, "viaggio roma 1.jpg"), Some("Pictures\\Travel"));
    assert_eq!(va(&p, "bolletta luce.pdf"), Some("Documents"));
    assert!(perche(&p.restano, "sfondo.png").contains("Already in the right folder"), "{p:#?}");
    let v = piano_di(&t, Luogo::Video, scelta(Criterio::Consigliato));
    assert_eq!(va(&v, "Screen_Recording_20250211.mp4"), Some("Videos\\Captures\\2025-02"));
    assert!(perche(&v.restano, "film.mkv").contains("Already in the right folder"));
    assert!(perche(&v.restano, "Captures").contains("Your folder"));
    // per data: dentro Immagini, col mese scritto nel nome e non quello del file
    let d = piano_di(&t, Luogo::Immagini, scelta(Criterio::Data));
    assert_eq!(va(&d, "IMG_20250112.jpg"), Some("Pictures\\2025-01"));
    assert!(va(&d, "viaggio roma 1.jpg").unwrap().starts_with("Pictures\\2"));
    // per tipo: è già tutto a posto, tranne il documento
    let q = piano_di(&t, Luogo::Immagini, scelta(Criterio::Tipo));
    assert_eq!(q.sposta.len(), 1, "{q:#?}");
    let u = piano_di(&t, Luogo::Immagini, scelta(Criterio::Uso));
    assert_eq!(va(&u, "sfondo.png"), Some("Pictures\\Recent"));
    // andata e ritorno
    let prima = foto(&t);
    let mut op = esegui(&t, &p.sposta);
    assert_eq!(op.quante(Stato::Spostato), p.sposta.len(), "{op:#?}");
    assert!(cestino::annulla(&mut op).is_empty());
    assert_eq!(foto(&t), prima);
}

#[test]
fn le_cartelle_italiane_si_riusano() {
    let t = finto("italiane");
    for c in ["Documents/Fatture", "Documents/Giochi", "Documents/Archivi", "Pictures/Foto", "Videos/Registrazioni"] {
        t.f(&format!("Users/marco/{c}/vecchio.txt"), b"x", 40);
    }
    for n in ["bolletta.pdf", "minecraft.pdf", "a.zip", "IMG_20250112.jpg", "registrazione 1.mp4"] {
        t.f(&format!("{D}/{n}"), b"x", 40);
    }
    let p = piano(&t, scelta(Criterio::Consigliato));
    for (n, c) in [("bolletta.pdf", "Documents\\Fatture"), ("minecraft.pdf", "Documents\\Giochi"), ("a.zip", "Documents\\Archivi"), ("IMG_20250112.jpg", "Pictures\\Foto"), ("registrazione 1.mp4", "Videos\\Registrazioni")] {
        assert_eq!(va(&p, n), Some(c), "{p:#?}");
    }
    assert!(cartelle_nuove(&t.indice(), p.sposta.iter()).is_empty());
}
