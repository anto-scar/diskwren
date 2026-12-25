//! Anteprima del riordino, in sola lettura: `cargo run --release --example riordino -- [desktop|downloads|documents|pictures|videos] tipo data`
use diskwren::indice::Indice;
use diskwren::riordino::{self, Criterio, Luogo, Scelta};
use diskwren::sistema::{self, Impostazioni};

fn main() {
    let mut v: Vec<String> = std::env::args().skip(1).collect();
    let luogo = v.first().and_then(|x| Luogo::TUTTI.into_iter().find(|l| l.titolo().eq_ignore_ascii_case(x)));
    if luogo.is_some() {
        v.remove(0);
    }
    let c = |k: usize| v.get(k).and_then(|x| Criterio::TUTTI.into_iter().find(|c| format!("{c:?}").eq_ignore_ascii_case(x)));
    let s = Scelta { per: c(0).unwrap_or(Criterio::Consigliato), poi: c(1), mesi: false };
    let imp = Impostazioni::carica();
    let l = sistema::fonti(&imp).luoghi;
    let mut ix = Indice::default();
    let u = sistema::unita().into_iter().find(|u| l.casa.starts_with(&u.nome)).expect("disco dell'utente");
    sistema::aggiungi_disco(&mut ix, &u, &|_, _| {});
    ix.completa();
    let p = riordino::proponi(&ix, &l, &imp.protette, luogo.unwrap_or(Luogo::Desktop), &s).expect("proposta");
    println!("{s:?}: {} elementi, {} da spostare, {} da decidere, {} restano", p.icone(), p.sposta.len(), p.decidi.len(), p.restano.len());
    println!("cartelle nuove: {:?}", riordino::cartelle_nuove(&ix, p.sposta.iter()));
    for x in &p.sposta {
        println!("SPOSTA {:?} {}{} -> {} | {}", x.livello, x.nome(), if x.dir { "\\" } else { "" }, x.cartella(), x.motivo);
    }
    for (t, v) in [("DECIDI", &p.decidi), ("RESTA ", &p.restano)] {
        for x in v {
            println!("{t} {}{} | {}", x.percorso.rsplit('\\').next().unwrap_or(""), if x.dir { "\\" } else { "" }, x.motivo);
        }
    }
}
