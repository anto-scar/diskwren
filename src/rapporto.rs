//! Rapporto di testo con i pesi dei gruppi: `Rapporto.exe` o `DiskWren.exe --rapporto`.
//! Contiene totali e nomi dei gruppi, non l'elenco dei file.
use crate::gruppi::{self, Gruppo};
use crate::indice::*;
use crate::sistema::{self, Impostazioni, Unita};
use std::fmt::Write;
use std::time::Instant;

pub fn crea(imp: &Impostazioni, scelte: &[Unita]) -> String {
    let t = Instant::now();
    let mut ix = Indice::default();
    let mut note = vec![];
    for u in scelte {
        let prima = ix.dischi.len();
        note.extend(sistema::aggiungi_disco(&mut ix, u, &|_, _| {}));
        if let Some(d) = ix.dischi.get_mut(prima) {
            d.totale = u.totale;
            d.usato = u.totale - u.libero.min(u.totale);
        }
    }
    ix.completa();
    let letto = t.elapsed();
    let t = Instant::now();
    let g = gruppi::calcola(&ix, &sistema::fonti(imp));
    let gb = |b: u64| format!("{:.2}", b as f64 / 1073741824.0);
    let mut s = String::new();
    let _ = writeln!(s, "DiskWren {} - report", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(s, "items {} | reading {:.1} s | groups {:.1} s | administrator {}", ix.voci.len(), letto.as_secs_f32(), t.elapsed().as_secs_f32(), sistema::amministratore());
    for d in &ix.dischi {
        let r = &ix.voci[d.radice as usize];
        let _ = writeln!(s, "{} {:?} | scanned {} GB | used {} GB of {} | unreadable {}", d.nome, d.metodo, gb(r.alloc), gb(d.usato), gb(d.totale), d.negate + d.scartati);
    }
    for n in note {
        let _ = writeln!(s, "warning: {n}");
    }
    let _ = writeln!(s, "\nGB: total | program | data | cache | number of files");
    for gr in Gruppo::TUTTI {
        let el: Vec<_> = g.iter().filter(|e| e.gruppo == gr).collect();
        let _ = writeln!(s, "\n== {}: {} GB, {} items", gr.titolo(), gb(el.iter().map(|e| e.peso()).sum()), el.len());
        for e in el.iter().take(60) {
            let _ = writeln!(s, "{}{} | {} | {} | {} | {} | {}", e.nome, if e.incerto { " ?" } else { "" }, gb(e.peso()), gb(e.parti[0]), gb(e.parti[1]), gb(e.parti[2]), e.file);
        }
    }
    s
}

/// Salva `rapporto.txt` accanto al programma.
pub fn salva() -> std::io::Result<std::path::PathBuf> {
    let imp = Impostazioni::carica();
    let scelte: Vec<Unita> = sistema::unita().into_iter().filter(|u| imp.dischi.is_empty() || imp.dischi.contains(&u.nome)).collect();
    let dove = std::env::current_exe()?.with_file_name("report.txt");
    std::fs::write(&dove, crea(&imp, &scelte))?;
    Ok(dove)
}
