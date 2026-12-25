//! Misura lettura, ricerca e pesi su un'immagine NTFS o una cartella.
use std::{sync::atomic::AtomicU64, time::Instant};
use diskwren::{gruppi, indice::*, ricerca::*};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut ix = Indice::default();
    let t = Instant::now();
    ix.aggiungi_mft("C:", &std::fs::File::open(&a[0]).unwrap(), &|_, _| {}).unwrap();
    println!("lettura {:?}", t.elapsed());
    let t = Instant::now();
    ix.completa();
    println!("ordinamento {:?} per {} voci", t.elapsed(), ix.voci.len());
    let g = AtomicU64::new(0);
    for (q, c) in [("", Colonna::Nome), ("", Colonna::Dimensione), ("a", Colonna::Nome), ("foto", Colonna::Nome), ("report 123 pdf", Colonna::Percorso), ("*.jpg", Colonna::Nome), ("ext:pdf;jpg size:<1kb", Colonna::Data), ("scuola\\foto", Colonna::Nome), ("foto", Colonna::Tipo), ("inesistentexyz", Colonna::Nome)] {
        let q2 = Query::nuova(q);
        let mut m: Vec<_> = (0..7).map(|_| { let t = Instant::now(); let n = cerca(&ix, &q2, &Ordine::solo(c, true), 0, &g).unwrap().len(); (t.elapsed(), n) }).collect();
        m.sort();
        println!("{q:24} {c:?}: {:?} ({} risultati)", m[3].0, m[3].1);
    }
    let t = Instant::now();
    let r = gruppi::calcola(&ix, &gruppi::Fonti::default());
    println!("pesi {:?}, {} elementi", t.elapsed(), r.len());
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    println!("{}", s.lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS")).collect::<Vec<_>>().join(" "));
}
