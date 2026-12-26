//! Prova completa su file inventati: `ProvaCestino.exe`.
//! Usa il codice vero di "Libera spazio" e il Cestino vero, ma sposta solo i file
//! della cartella `Musica\Prova DiskWren`, e solo se contiene esattamente quelli attesi (se manca, la crea).
use crate::cestino::{self, Operazione, Stato};
use crate::indice::Indice;
use crate::libera::{self, Avanza, Categoria, Proposta};
use crate::sistema::{self, Impostazioni, reale};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Instant;

const TIENI: &str = "foto di prova.png";
const COPIA: &str = "foto di prova (1).png";
const QUASI: &str = "foto quasi uguale.png";
const CARTELLA: &str = "cartella da togliere";
const DENTRO: [&str; 2] = ["due.txt", "uno, con virgola & accento è.txt"];

fn nomi(p: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(reale(p)).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

pub fn esegui(s: &mut String) -> Result<(), String> {
    let imp = Impostazioni::carica();
    let f = sistema::fonti(&imp);
    let l = &f.luoghi;
    let base = format!("{}\\Music\\Prova DiskWren", l.casa);
    let disco = &l.casa[..2];
    macro_rules! riga { ($($a:tt)*) => { let _ = writeln!(s, $($a)*); } }
    macro_rules! verifica { ($c:expr, $t:expr) => { if $c { riga!("OK  {}", $t); } else { return Err(format!("NON VA: {}", $t)); } } }
    riga!("DiskWren {} - prova del Cestino, amministratore: {}", env!("CARGO_PKG_VERSION"), sistema::amministratore());

    let mut attesi = vec![TIENI.to_string(), COPIA.into(), QUASI.into(), CARTELLA.into()];
    attesi.sort();
    if !reale(&base).exists() {
        std::fs::create_dir_all(reale(&format!("{base}\\{CARTELLA}"))).map_err(|e| e.to_string())?;
        for n in [TIENI, COPIA, QUASI].iter().map(|x| x.to_string()).chain(DENTRO.iter().map(|d| format!("{CARTELLA}\\{d}"))) {
            std::fs::write(reale(&format!("{base}\\{n}")), b"").map_err(|e| e.to_string())?;
        }
    }
    verifica!(nomi(&base) == attesi && nomi(&format!("{base}\\{CARTELLA}")) == DENTRO, "la cartella contiene solo i file di prova");
    let leggi = |n: &str| std::fs::read(reale(&format!("{base}\\{n}"))).unwrap_or_default();
    let tutti: Vec<String> = [TIENI, COPIA, QUASI].iter().map(|x| x.to_string()).chain(DENTRO.iter().map(|d| format!("{CARTELLA}\\{d}"))).collect();
    // contenuto inventato: due copie uguali e una con un solo byte diverso a metà
    let foto: Vec<u8> = (0..3_600_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let mut quasi = foto.clone();
    quasi[1_800_000] ^= 1;
    for (n, b) in [(TIENI, &foto), (COPIA, &foto), (QUASI, &quasi)] {
        std::fs::write(reale(&format!("{base}\\{n}")), b).map_err(|e| e.to_string())?;
    }
    for d in DENTRO {
        std::fs::write(reale(&format!("{base}\\{CARTELLA}\\{d}")), format!("File di prova di DiskWren: {d}\n").repeat(100)).map_err(|e| e.to_string())?;
    }
    riga!("OK  creati i file di prova");
    let prima: Vec<Vec<u8>> = tutti.iter().map(|n| leggi(n)).collect();

    cestino::autoprova(&l.local)?;
    riga!("OK  autoprova con il Cestino vero");
    cestino::autoprova_spostamento(&l.local)?;
    riga!("OK  autoprova dello spostamento usato dal riordino");
    let c0 = sistema::stato_cestino(disco);
    riga!("    Cestino di {disco}: usato {} MB, capienza {} MB, disattivato {}", c0.usato >> 20, c0.capienza >> 20, c0.disattivato);

    let t = Instant::now();
    let u = sistema::unita().into_iter().find(|u| u.nome == disco).ok_or("disco non trovato")?;
    let mut ix = Indice::default();
    let nota = sistema::aggiungi_disco(&mut ix, &u, &|_, _| {});
    ix.completa();
    riga!("OK  {} voci lette in {:.1} s ({:?}) {}", ix.voci.len(), t.elapsed().as_secs_f32(), ix.dischi[0].metodo, nota.unwrap_or_default());

    let t = Instant::now();
    let v = libera::cerca(&ix, &f, &imp.protette, disco, &Avanza::default());
    riga!("OK  ricerca in {:.1} s: {} proposte", t.elapsed().as_secs_f32(), v.len());
    let mut m: BTreeMap<(String, Categoria, String), (usize, u64)> = BTreeMap::new();
    for p in &v {
        let e = m.entry((p.utente.clone(), p.cat, format!("{:?}", p.livello))).or_default();
        e.0 += 1;
        e.1 += p.peso;
    }
    for ((u, c, liv), (n, b)) in m {
        riga!("    {u} | {} | {liv} | {n} | {:.2} GB", c.titolo(), b as f64 / 1073741824.0);
    }

    let mie: Vec<Proposta> = v.into_iter().filter(|p| p.percorso.starts_with(&format!("{base}\\"))).collect();
    verifica!(mie.len() == 1 && mie[0].percorso.ends_with(COPIA) && mie[0].tieni.as_deref() == Some(&format!("{base}\\{TIENI}")), "trovato il solo doppione giusto, non quello con un byte diverso");
    let mut scelte = mie;
    let i = ix.trova(&format!("{base}\\{CARTELLA}")).ok_or("cartella di prova non trovata")?;
    scelte.push(libera::scelto(&ix, i, l, &imp.protette)?);
    if let Some(i) = ix.trova(&format!("{}\\Desktop\\Passwords.txt", l.casa)) {
        verifica!(libera::scelto(&ix, i, l, &imp.protette).is_err(), "il file esca sul desktop viene rifiutato");
    }

    let sposta = |x: &[Proposta]| -> Result<Operazione, String> {
        let op = cestino::sposta(x, l, &imp.protette, false, &Avanza::default()).map_err(|e| e.to_string())?;
        if let Some((v, m)) = op.saltate().next() {
            return Err(format!("{} saltato: {m}", v.percorso));
        }
        if op.quante(Stato::NelCestino) != x.len() || op.voci.iter().any(|v| v.nel_cestino.is_none()) {
            return Err(format!("non tutto risulta nel Cestino: {:?}", op.voci));
        }
        Ok(op)
    };
    let mut op = sposta(&scelte)?;
    verifica!(nomi(&base) == [TIENI, QUASI], "copia e cartella spostate, gli altri file sono rimasti");
    let e = cestino::annulla(&mut op);
    verifica!(e.is_empty(), format!("annullamento senza errori {e:?}"));
    verifica!(nomi(&base) == attesi && tutti.iter().map(|n| leggi(n)).collect::<Vec<_>>() == prima, "dopo l'annullamento ogni file è identico a prima");
    let c1 = sistema::stato_cestino(disco);
    verifica!(c1.usato == c0.usato, "il Cestino è tornato com'era");

    let mut op = sposta(&scelte)?;
    let e = cestino::svuota(&mut op);
    verifica!(e.is_empty() && op.quante(Stato::Svuotato) == 2, format!("eliminati per sempre solo i 2 elementi di prova {e:?}"));
    let c2 = sistema::stato_cestino(disco);
    verifica!(c2.usato == c0.usato, "il resto del Cestino non è stato toccato");

    // --- eliminazione diretta, senza Cestino ---
    cestino::autoprova_diretta(&l.local)?;
    riga!("OK  autoprova dell'eliminazione diretta");
    let diretto = format!("{base}\\da eliminare subito.bin");
    std::fs::write(reale(&diretto), b"xyz").map_err(|e| e.to_string())?;
    let mut ixd = Indice::default();
    sistema::aggiungi_disco(&mut ixd, &u, &|_, _| {});
    ixd.completa();
    let p = libera::scelto(&ixd, ixd.trova(&diretto).ok_or("file diretto non trovato")?, l, &imp.protette)?;
    let op = cestino::sposta(&[p], l, &imp.protette, true, &Avanza::default()).map_err(|e| e.to_string())?;
    verifica!(op.quante(Stato::Svuotato) == 1 && !reale(&diretto).exists(), "eliminazione diretta: il file e' stato rimosso senza Cestino");
    let c3 = sistema::stato_cestino(disco);
    verifica!(c3.usato == c0.usato, "l'eliminazione diretta non ha toccato il Cestino");

    // pulizia: ciò che resta della cartella di prova
    let mut ix = Indice::default();
    sistema::aggiungi_disco(&mut ix, &u, &|_, _| {});
    ix.completa();
    let p = libera::scelto(&ix, ix.trova(&base).ok_or("cartella di prova non trovata")?, l, &imp.protette)?;
    let mut op = sposta(&[p])?;
    let e = cestino::svuota(&mut op);
    verifica!(e.is_empty() && !reale(&base).exists(), "cartella di prova rimossa del tutto");
    Ok(())
}
