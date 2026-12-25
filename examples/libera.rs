//! Installer già usati e archivi già estratti, in sola lettura: `cargo run --release --example libera`
use std::sync::atomic::Ordering;
use diskwren::indice::Indice;
use diskwren::libera::{self, Avanza, Categoria};
use diskwren::sistema::{self, Impostazioni};

fn main() {
    let imp = Impostazioni::carica();
    let f = sistema::fonti(&imp);
    let mut ix = Indice::default();
    let u = sistema::unita().into_iter().find(|u| f.luoghi.casa.starts_with(&u.nome)).expect("disco dell'utente");
    sistema::aggiungi_disco(&mut ix, &u, &|_, _| {});
    ix.completa();
    // "ferma" salta solo la ricerca dei doppioni, che è lunga e qui non serve
    let av = Avanza::default();
    av.stop.store(true, Ordering::Relaxed);
    for p in libera::cerca(&ix, &f, &imp.protette, &u.nome, &av) {
        let esito = match (p.cat, &p.tieni) {
            (Categoria::Estratti, Some(c)) if diskwren::archivio::stesso_contenuto(&p.percorso, c) => "contenuto identico",
            (Categoria::Estratti, _) => "CONTENUTO DIVERSO: non verrebbe eliminato",
            (Categoria::Installer, _) => "",
            _ => continue,
        };
        println!("{:>6} MB  {}  | {} {esito}", p.peso >> 20, p.percorso, p.motivo);
    }
}
