#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! DiskWren: ricerca file, peso dei gruppi e recupero di spazio.
mod finestra;
mod tabella;
mod vista_libera;
mod vista_riordina;

fn main() {
    for (arg, togli) in [("--configura-admin", false), ("--rimuovi-admin", true)] {
        if std::env::args().any(|a| a == arg) {
            configura_admin(arg, togli);
            return;
        }
    }
    let chiesto = std::env::args().any(|a| a == "--rapporto" || a == "--report");
    let nome = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|n| n.to_string_lossy().to_lowercase()));
    if nome.as_deref() == Some("provacestino") {
        prova();
        return;
    }
    if chiesto || nome.is_some_and(|n| n.starts_with("rapporto")) {
        rapporto(chiesto);
        return;
    }
    if std::env::args().any(|a| a == "--live-test") {
        prova_vivo();
        return;
    }
    if passa_ad_admin() {
        return;
    }
    segna_avvio();
    let avvia = std::env::args().any(|a| a == "--avvia");
    let da_operazione = std::env::args().any(|a| a == diskwren::sistema::DA_OPERAZIONE);
    let mut vp = eframe::egui::ViewportBuilder::default().with_title("DiskWren").with_inner_size([1180.0, 720.0]).with_min_inner_size([720.0, 420.0]);
    if let Ok(i) = eframe::icon_data::from_png_bytes(include_bytes!("../risorse/icona.png")) {
        vp = vp.with_icon(i);
    }
    let opz = eframe::NativeOptions { viewport: vp, centered: true, ..Default::default() };
    let r = eframe::run_native("DiskWren", opz, Box::new(move |cc| Ok(Box::new(finestra::App::nuova(cc, avvia, da_operazione)))));
    if let Err(e) = r {
        // senza console l'errore passerebbe inosservato
        diskwren::sistema::messaggio(&format!("Could not open the window: {e}"), true);
    }
}

/// Aperto come `ProvaCestino.exe`: prova su file inventati, esito in `prova.txt`.
fn prova() {
    let mut s = String::new();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| diskwren::prova::esegui(&mut s)));
    s += &match r {
        Ok(Ok(())) => "\nTUTTO BENE\n".to_string(),
        Ok(Err(e)) => format!("\nINTERROTTA: {e}\n"),
        Err(_) => "\nERRORE INTERNO\n".into(),
    };
    if let Ok(p) = std::env::current_exe() {
        let _ = std::fs::write(p.with_file_name("prova.txt"), s);
    }
}

/// `--live-test`: prova dell'indice in tempo reale su file inventati, esito in `live-test.txt`.
fn prova_vivo() {
    use diskwren::sistema;
    if !sistema::amministratore() {
        if !sistema::riavvia_amministratore("--live-test") {
            sistema::messaggio("Administrator permission is needed for this test. Nothing was done.", true);
        }
        return;
    }
    sistema::messaggio("The live test starts when you press OK. It takes one or two minutes and shows no window: wait for the second message.", false);
    let mut s = String::new();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| diskwren::prova_vivo::esegui(&mut s)));
    let bene = matches!(r, Ok(Ok(())));
    s += &match r {
        Ok(Ok(())) => "\nTUTTO BENE\n".to_string(),
        Ok(Err(e)) => format!("\nNON VA: {e}\n"),
        Err(_) => "\nERRORE INTERNO\n".into(),
    };
    let f = std::env::current_exe().map(|p| p.with_file_name("live-test.txt")).unwrap_or_default();
    match std::fs::write(&f, s) {
        Ok(()) => sistema::messaggio(&format!("Live test {}. Details:\n{}", if bene { "passed" } else { "FAILED" }, f.display()), !bene),
        Err(e) => sistema::messaggio(&format!("Could not write the result: {e}"), true),
    }
}

/// Se l'avvio come amministratore è configurato, da qualunque exe si parta si finisce nella
/// copia protetta. true = se ne occupa lei, questo processo può chiudersi.
fn passa_ad_admin() -> bool {
    use diskwren::sistema;
    let ha = |a: &str| std::env::args().any(|x| x == a);
    if ha("--update-admin") && sistema::amministratore() {
        // siamo già elevati: si aggiorna la copia e si passa a lei
        return match sistema::configura_avvio_admin() {
            Ok(_) => sistema::apri_come_admin(),
            Err(e) => {
                sistema::messaggio(&format!("Could not update the protected copy: {e}"), true);
                false
            }
        };
    }
    // chi è partito dall'operazione non si rilancia, altrimenti si potrebbe girare all'infinito
    if ha(sistema::DA_OPERAZIONE) || sistema::amministratore() || !sistema::avvio_admin_configurato() {
        return false;
    }
    if sistema::copia_admin_aggiornata() {
        return sistema::apri_come_admin();
    }
    // versione diversa: una conferma di Windows, poi non lo chiede più
    sistema::riavvia_amministratore("--update-admin")
}

/// Scrive accanto alle impostazioni con quali permessi è partito: serve a controllare
/// l'avvio come amministratore senza guardare la finestra.
fn segna_avvio() {
    use diskwren::{ricerca, sistema};
    let t = format!("admin={}\nquando={}\nversione={}\n", sistema::amministratore(), sistema::data_locale(ricerca::adesso()), env!("CARGO_PKG_VERSION"));
    sistema::scrivi_nota("ultimo-avvio.txt", &t);
}

/// Configura o toglie l'avvio come amministratore: se non lo è ancora, si rilancia
/// elevato una volta (l'utente conferma), poi agisce su operazione e collegamento.
fn configura_admin(arg: &str, togli: bool) {
    use diskwren::sistema;
    if !sistema::amministratore() {
        if !sistema::riavvia_amministratore(arg) {
            sistema::messaggio("Administrator permission is needed (only once). Nothing was changed.", true);
        }
        return;
    }
    match if togli { sistema::rimuovi_avvio_admin() } else { sistema::configura_avvio_admin() } {
        Ok(m) => sistema::messaggio(&m, false),
        Err(e) => sistema::messaggio(&format!("Failed: {e}"), true),
    }
}

/// Aperto come `Rapporto.exe` o con `--rapporto`: scrive il rapporto e lo dice con un messaggio.
fn rapporto(gia_rilanciato: bool) {
    use diskwren::{rapporto, sistema};
    if !gia_rilanciato && !sistema::amministratore() && sistema::riavvia_amministratore("--rapporto") {
        return; // continua la copia con i permessi
    }
    match std::panic::catch_unwind(rapporto::salva) {
        Ok(Ok(p)) => sistema::messaggio(&format!("Report ready:\n{}", p.display()), false),
        Ok(Err(e)) => sistema::messaggio(&format!("Report not saved: {e}"), true),
        Err(_) => sistema::messaggio("The report failed because of an internal error.", true),
    }
}
