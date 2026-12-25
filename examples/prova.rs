//! prova mft <immagine> [query...]   |  prova cartelle <dir> [query...]
use std::sync::atomic::AtomicU64;
use std::time::Instant;
use diskwren::{indice::*, ricerca::*};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut ix = Indice::default();
    let t = Instant::now();
    if a[0] == "mft" {
        ix.aggiungi_mft("C:", &std::fs::File::open(&a[1]).unwrap(), &|_, _| {}).unwrap();
    } else {
        ix.aggiungi_cartelle("C:", std::path::Path::new(&a[1]), &|_| {});
    }
    let l = t.elapsed();
    let t = Instant::now();
    ix.completa();
    eprintln!("letti {} in {:?}, ordinati in {:?}, scartati {}", ix.voci.len(), l, t.elapsed(), ix.dischi[0].scartati);
    if a.len() == 2 {
        for &i in &ix.ordine {
            let v = &ix.voci[i as usize];
            println!("{}|{}|{}|{}|{}|{}", ix.percorso(i), v.dir() as u8, v.size, v.alloc, v.mtime, v.flag);
        }
    }
    let g = AtomicU64::new(0);
    for q in &a[2..] {
        let t = Instant::now();
        let r = cerca(&ix, &Query::nuova(q), &Ordine::default(), 0, &g).unwrap();
        println!("«{q}» {} risultati in {:?}", r.len(), t.elapsed());
        for i in r.iter().take(3) {
            println!("    {}", ix.percorso(*i));
        }
    }
}
