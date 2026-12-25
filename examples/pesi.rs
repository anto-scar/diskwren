//! Analizza i dischi e stampa i gruppi: serve per le prove. `pesi [C: D: ...]`
use diskwren::{gruppi, indice::*, sistema};
fn main() {
    let scelti: Vec<String> = std::env::args().skip(1).collect();
    println!("amministratore: {}", sistema::amministratore());
    let mut ix = Indice::default();
    for u in sistema::unita() {
        println!("{u:?}");
        if scelti.is_empty() || scelti.contains(&u.nome) {
            println!("{:?}", sistema::aggiungi_disco(&mut ix, &u, &|_, _| {}));
        }
    }
    ix.completa();
    for d in &ix.dischi {
        let r = &ix.voci[d.radice as usize];
        println!("{} {:?} voci {} peso {} negate {} scartati {}", d.nome, d.metodo, ix.voci.len(), r.alloc, d.negate, d.scartati);
    }
    let f = sistema::fonti(&sistema::Impostazioni::carica());
    let g = gruppi::calcola(&ix, &f);
    let mb = |x: u64| (x as f64 / 1048576.0 * 10.0).round() / 10.0;
    for e in &g {
        println!("{:?} | {} | prog {} dati {} cache {} | file {}{}", e.gruppo, e.nome, mb(e.parti[0]), mb(e.parti[1]), mb(e.parti[2]), e.file, if e.incerto { " ?" } else { "" });
    }
    let tot: u64 = g.iter().map(|e| e.peso()).sum();
    let att: u64 = ix.ordine.iter().map(|&i| &ix.voci[i as usize]).filter(|v| !v.dir()).map(|v| v.alloc).sum();
    println!("somma gruppi {tot}, somma file {att}, uguali: {}", tot == att);
}
