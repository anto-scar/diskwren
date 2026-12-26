use crate::tabella::{self, RIGA, Verso, freccia, icona, testo};
use eframe::egui::{self, *};
use crate::vista_libera::Libera;
use crate::vista_riordina::Riordina;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use diskwren::gruppi::{self, Elemento, Gruppo};
use diskwren::indice::*;
use diskwren::ricerca::{self, Colonna, Ordine, Query};
use diskwren::sistema::{self, Impostazioni, Unita, VolumeVivo};
use diskwren::vivo::{self, Motore, Notizia, Vivo, Volume};

enum Msg {
    Avanza(String, u64, u64),
    Pronto(Arc<Indice>, Vec<String>, Duration, Option<Box<Motore>>),
    /// Dal filo che segue i dischi, col suo numero: quelli vecchi non contano più.
    Vivo(u64, Notizia),
    Trovati(u64, Vec<u32>, Duration),
    Gruppi(u64, Vec<Elemento>),
    Errore(String),
}
struct Richiesta {
    turno: u64,
    testo: String,
    ord: Ordine,
    ix: Arc<Indice>,
}
#[derive(PartialEq, Clone, Copy)]
enum Vista {
    Dischi,
    Cerca,
    Gruppi,
    Libera,
    Riordina,
}
enum Azione {
    Apri(u32),
    Mostra(u32),
}

const FILTRI: &[(&str, &str)] = &[
    ("Everything", ""),
    ("Folders", "folder: "),
    ("Documents", "ext:pdf;doc;docx;odt;rtf;txt;md;xls;xlsx;ods;csv;ppt;pptx;odp;epub "),
    ("Pictures", "ext:jpg;jpeg;png;gif;bmp;webp;heic;tif;tiff;psd;svg;raw;cr2;nef;arw;dng;avif "),
    ("Videos", "ext:mp4;mkv;avi;mov;wmv;webm;m4v;flv;mpg;mpeg "),
    ("Audio", "ext:mp3;flac;wav;ogg;m4a;aac;wma;opus "),
    ("Archives", "ext:zip;rar;7z;tar;gz;xz;bz2;iso;cab "),
    ("Programs", "ext:exe;msi;bat;cmd;ps1;lnk;appx;msix "),
];

const AIUTO: &str = "How to search\n\
    sea photo          contains both words\n\
    photo | video      contains one or the other\n\
    photo !old         leaves out a word\n\
    \"sea photo\"        exact text\n\
    *.pdf   img_??     asterisk and question mark\n\
    ext:pdf;docx       file type\n\
    size:>1gb          size (also size:10mb..50mb)\n\
    dm:7   dm:>365     changed in the last 7 days / over a year ago\n\
    file:   folder:    only files or only folders\n\
    downloads\\photo    also searches in the path";

pub struct App {
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    tx_ric: Sender<Richiesta>,
    ultima: Arc<AtomicU64>,
    turno: u64,
    turno_gruppi: u64,
    imp: Impostazioni,
    unita: Vec<(Unita, bool)>,
    admin: bool,
    avvio_admin: bool,
    /// La copia in Program Files è uguale a questo programma.
    copia_ok: bool,
    vista: Vista,
    lavoro: Option<(String, u64, u64, Instant)>,
    ix: Option<Arc<Indice>>,
    note: Vec<String>,
    t_indice: Duration,
    testo: String,
    filtro: usize,
    /// Ordine in uso; quello scelto dall'utente è salvato in `imp`.
    ord: Ordine,
    risultati: Vec<u32>,
    t_ricerca: Duration,
    attesa: bool,
    scelta: Option<usize>,
    scroll: f64,
    quote: [f32; 2],
    fuoco: bool,
    gruppi: Option<Vec<Elemento>>,
    aperti: HashSet<Gruppo>,
    scroll_g: f64,
    scelta_g: Option<usize>,
    nuovo_gruppo: Option<(u32, String)>,
    libera: Libera,
    riordina: Riordina,
    errore: Option<(String, Instant)>,
    vivo: Option<Vivo>,
    turno_vivo: u64,
    /// Tutti i dischi dell'indice si aggiornano da soli.
    tutto_vivo: bool,
    /// Indice aggiornato: prima ci si rifà la ricerca, poi si cambiano insieme indice ed elenco.
    prossimo: Option<Arc<Indice>>,
    in_ricerca: Option<Arc<Indice>>,
    pronto: Option<(Arc<Indice>, Vec<u32>, Duration)>,
    /// Quando si è dovuto rileggere tutto perché il journal non bastava più.
    perso: Option<Instant>,
    da_rileggere: bool,
    /// I pesi dei gruppi sono di un indice precedente.
    gruppi_vecchi: bool,
    gruppi_in_corso: bool,
    gruppi_pronti: Option<Vec<Elemento>>,
    t_gruppi: Instant,
    /// Gruppo ed elemento scelti, per ritrovarli dopo un aggiornamento.
    voce_g: Option<(Gruppo, String)>,
    ritrova_g: bool,
    /// Tentativi rimasti per portare la finestra in primo piano.
    davanti: u8,
}

pub fn peso(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut k) = (b as f64, 0);
    while v >= 1023.95 && k < 4 {
        v /= 1024.0;
        k += 1;
    }
    if k == 0 { format!("{b} B") } else { format!("{:.*} {}", if v >= 100.0 { 0 } else { 1 }, v, U[k]) }
}
pub fn migliaia(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}
fn durata(d: Duration) -> String {
    if d.as_millis() < 1000 { format!("{} ms", d.as_millis().max(1)) } else { format!("{:.1} s", d.as_secs_f32()) }
}

/// Titolo di una colonna; la freccia dell'ordine sta attaccata al suo testo.
fn titolo_colonna(ui: &Ui, q: Rect, t: &str, a_destra: bool, ordine: Option<bool>, sopra: bool) {
    let v = ui.visuals();
    let col = if ordine.is_some() || sopra { v.strong_text_color() } else { v.weak_text_color() };
    let f = FontId::proportional(13.5);
    if let Some(su) = ordine {
        let l = ui.painter().layout_no_wrap(t.into(), f.clone(), col).size().x;
        let x = if a_destra { q.max.x - 6.0 - l - 9.0 } else { q.min.x + 4.0 + l + 9.0 };
        freccia(ui, pos2(x, q.center().y), if su { Verso::Su } else { Verso::Giu }, col);
    }
    testo(ui, q, t, col, a_destra, f);
}

fn verso(ui: &mut Ui, c: Colonna, su: &mut bool) {
    let t = match (c, *su) {
        (Colonna::Nome | Colonna::Percorso | Colonna::Tipo, true) => "A to Z",
        (Colonna::Nome | Colonna::Percorso | Colonna::Tipo, false) => "Z to A",
        (Colonna::Data | Colonna::Creato, true) => "oldest first",
        (Colonna::Data | Colonna::Creato, false) => "newest first",
        (_, true) => "smallest first",
        (_, false) => "largest first",
    };
    if ui.button(t).on_hover_text("Click to reverse").clicked() {
        *su = !*su;
    }
}
fn menu_ordine(ui: &mut Ui, id: &str, c: &mut Colonna, su: &mut bool) {
    let prima = *c;
    ComboBox::from_id_salt(id).selected_text(c.titolo()).height(420.0).show_ui(ui, |ui| {
        for x in Colonna::TUTTE {
            ui.selectable_value(c, x, x.titolo());
        }
    });
    if *c != prima {
        *su = c.cresce_di_solito();
    }
    verso(ui, *c, su);
}

fn caratteri(ctx: &Context) {
    let win = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut f = FontDefinitions::default();
    // Segoe UI per primo; gli altri servono per giapponese, cinese, coreano e simboli.
    for (k, file) in ["segoeui.ttf", "seguisym.ttf", "YuGothM.ttc", "msyh.ttc", "malgun.ttf"].iter().enumerate() {
        let Ok(b) = std::fs::read(format!("{win}\\Fonts\\{file}")) else { continue };
        f.font_data.insert(file.to_string(), Arc::new(FontData::from_owned(b)));
        let v = f.families.get_mut(&FontFamily::Proportional).unwrap();
        if k == 0 { v.insert(0, file.to_string()) } else { v.push(file.to_string()) }
    }
    ctx.set_fonts(f);
}

impl App {
    pub fn nuova(cc: &eframe::CreationContext<'_>, avvia: bool, davanti: bool) -> Self {
        let ctx = cc.egui_ctx.clone();
        caratteri(&ctx);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = vec2(8.0, 6.0);
            s.spacing.button_padding = vec2(10.0, 5.0);
            for f in s.text_styles.values_mut() {
                f.size += 1.0;
            }
        });
        let (tx, rx) = channel();
        let (tx_ric, rx_ric) = channel::<Richiesta>();
        let ultima = Arc::new(AtomicU64::new(0));
        let (t2, u2) = (tx.clone(), ultima.clone());
        std::thread::spawn(move || {
            while let Ok(mut r) = rx_ric.recv() {
                while let Ok(n) = rx_ric.try_recv() {
                    r = n; // interessa solo l'ultima
                }
                let t = Instant::now();
                if let Some(v) = ricerca::cerca(&r.ix, &Query::nuova(&r.testo), &r.ord, r.turno, &u2) {
                    let _ = t2.send(Msg::Trovati(r.turno, v, t.elapsed()));
                    ctx.request_repaint();
                }
            }
        });
        let imp = Impostazioni::carica();
        let unita: Vec<_> = sistema::unita().into_iter().map(|u| { let s = imp.dischi.is_empty() || imp.dischi.contains(&u.nome); (u, s) }).collect();
        let ord = imp.ordine;
        let mut a = App {
            rx, tx, tx_ric, ultima, turno: 0, turno_gruppi: 0, imp, unita, admin: sistema::amministratore(), avvio_admin: sistema::avvio_admin_configurato(), copia_ok: sistema::copia_admin_aggiornata(), vista: Vista::Dischi, lavoro: None,
            ix: None, note: vec![], t_indice: Duration::ZERO, testo: String::new(), filtro: 0, ord,
            risultati: vec![], t_ricerca: Duration::ZERO, attesa: false, scelta: None, scroll: 0.0, quote: [0.36, 0.40], fuoco: false,
            gruppi: None, aperti: HashSet::from([Gruppo::Tuoi, Gruppo::Giochi]), scroll_g: 0.0, scelta_g: None, nuovo_gruppo: None, libera: Libera::nuova(), riordina: Riordina::nuova(), errore: None, vivo: None, turno_vivo: 0, tutto_vivo: false, prossimo: None, in_ricerca: None, pronto: None, perso: None, da_rileggere: false, gruppi_vecchi: false, gruppi_in_corso: false, gruppi_pronti: None, t_gruppi: Instant::now(), voce_g: None, ritrova_g: false, davanti: if davanti { 10 } else { 0 },
        };
        if avvia {
            a.avvia(&cc.egui_ctx);
        }
        a
    }

    /// Windows apre dietro le altre le finestre dei programmi avviati da un'operazione
    /// pianificata, cioè la nostra: all'avvio si chiede di passare davanti, poi mai più.
    fn porta_davanti(&mut self, ctx: &egui::Context) {
        if self.davanti == 0 {
            return;
        }
        if ctx.input(|i| i.viewport().focused == Some(true)) {
            self.davanti = 0;
            return;
        }
        self.davanti -= 1;
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn salva(&mut self) {
        if let Err(e) = self.imp.salva() {
            self.avvisa(format!("Settings not saved: {e}"));
        }
    }
    fn avvisa(&mut self, s: String) {
        self.errore = Some((s, Instant::now()));
    }

    fn avvia(&mut self, ctx: &Context) {
        // lo spazio libero può essere cambiato dall'ultima volta
        for n in sistema::unita() {
            if let Some(u) = self.unita.iter_mut().find(|u| u.0.nome == n.nome) {
                u.0 = n;
            }
        }
        let scelti: Vec<Unita> = self.unita.iter().filter(|u| u.1).map(|u| u.0.clone()).collect();
        if scelti.is_empty() || self.lavoro.is_some() {
            return;
        }
        self.imp.dischi = scelti.iter().map(|u| u.nome.clone()).collect();
        self.salva();
        self.lascia_vivo();
        self.lavoro = Some((scelti[0].nome.clone(), 0, 0, Instant::now()));
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut ix = Indice::default();
                let mut note = vec![];
                let mut volumi: Vec<(u8, Box<dyn Volume>)> = vec![];
                // l'aggiornamento della barra arriva da più thread: basta ogni 60 ms
                let ultimo = Mutex::new(Instant::now());
                for u in &scelti {
                    let _ = tx.send(Msg::Avanza(u.nome.clone(), 0, 0));
                    let av = |a: u64, b: u64| {
                        let mut l = ultimo.lock().unwrap();
                        if l.elapsed().as_millis() > 60 {
                            *l = Instant::now();
                            let _ = tx.send(Msg::Avanza(u.nome.clone(), a, b));
                            ctx.request_repaint();
                        }
                    };
                    let prima = ix.dischi.len();
                    // prima di leggere: ciò che cambia durante la lettura è già nel journal
                    let volume = VolumeVivo::apri(u);
                    note.extend(sistema::aggiungi_disco(&mut ix, u, &av));
                    if let Some(d) = ix.dischi.get_mut(prima) {
                        d.totale = u.totale;
                        d.usato = u.totale - u.libero.min(u.totale);
                        if let Some(v) = volume.filter(|_| d.metodo == Metodo::Mft) {
                            volumi.push((prima as u8, Box::new(v)));
                        }
                    }
                }
                let _ = tx.send(Msg::Avanza("Sorting".into(), 0, 0));
                ctx.request_repaint();
                ix.completa();
                let origine = std::mem::take(&mut ix.origine);
                let ix = Arc::new(ix);
                let motore = (!volumi.is_empty()).then(|| Box::new(Motore::nuovo(ix.clone(), origine, volumi)));
                (ix, note, motore)
            }));
            let _ = tx.send(match r {
                Ok((ix, note, motore)) => Msg::Pronto(ix, note, t.elapsed(), motore),
                Err(_) => Msg::Errore("Reading the drives stopped because of an internal error.".into()),
            });
            ctx.request_repaint();
        });
    }

    fn cerca(&mut self) {
        let Some(ix) = self.ix.clone() else { return };
        // l'aggiornamento in arrivo aveva la ricerca di prima: si rifà subito dopo questa
        if let Some(ix) = self.in_ricerca.take().or_else(|| self.pronto.take().map(|p| p.0)) {
            self.prossimo = Some(ix);
        }
        self.attesa = true;
        self.chiedi(ix);
    }
    fn chiedi(&mut self, ix: Arc<Indice>) {
        self.turno += 1;
        self.ultima.store(self.turno, Ordering::Relaxed);
        let testo = format!("{}{}", FILTRI[self.filtro].1, self.testo);
        let _ = self.tx_ric.send(Richiesta { turno: self.turno, testo, ord: self.ord, ix });
    }

    /// Smette di seguire i dischi: quello che è in arrivo non vale più.
    fn lascia_vivo(&mut self) {
        self.vivo = None;
        self.turno_vivo += 1;
        self.tutto_vivo = false;
        (self.prossimo, self.in_ricerca, self.pronto) = (None, None, None);
        self.da_rileggere = false;
    }

    /// Gli elenchi si possono cambiare senza che un clic finisca sulla riga sbagliata?
    fn tranquillo(&self, ctx: &Context) -> bool {
        self.nuovo_gruppo.is_none() && !Popup::is_any_open(ctx) && ctx.input(|i| i.viewport().minimized != Some(true) && !i.pointer.any_down() && i.pointer.time_since_last_click() > 0.6)
    }

    /// Mostra gli aggiornamenti arrivati dal disco senza spostare ciò che l'utente guarda.
    fn rinfresca(&mut self, ctx: &Context) {
        if self.lavoro.is_some() {
            return;
        }
        if self.da_rileggere && !self.libera.occupata() && !self.libera.finestra_aperta() && !self.riordina.occupata() && !self.riordina.in_anteprima() {
            self.avvia(ctx);
            return;
        }
        let tranquillo = self.tranquillo(ctx);
        if let Some((ix, v, d)) = self.pronto.take_if(|_| tranquillo) {
            (self.scroll, self.scelta) = tabella::riaggancia(&self.risultati, &v, self.scroll, self.scelta);
            (self.ix, self.risultati, self.t_ricerca) = (Some(ix), v, d);
            self.gruppi_vecchi = true;
            if let Some(v) = &self.vivo {
                v.ricevuto();
            }
        }
        if !self.attesa && let Some(ix) = self.prossimo.take() {
            self.in_ricerca = Some(ix.clone());
            self.chiedi(ix);
        }
        if let Some(g) = self.gruppi_pronti.take_if(|_| tranquillo || self.gruppi.is_none()) {
            self.gruppi = Some(g);
            self.ritrova_g = true;
        }
        // i pesi si rifanno solo se si guardano, e non più di una volta ogni 10 secondi
        if self.vista == Vista::Gruppi && self.gruppi_vecchi && !self.gruppi_in_corso {
            let eta = self.t_gruppi.elapsed();
            if eta.as_secs() >= 10 {
                if eta.as_secs() >= 300 {
                    self.gruppi = None; // troppo vecchi anche per mostrarli nel frattempo
                }
                self.ripesa(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs(10) - eta);
            }
        }
        if self.pronto.is_some() || self.gruppi_pronti.is_some() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    fn pesa(&mut self, ctx: &Context) {
        self.gruppi = None;
        self.scelta_g = None;
        self.voce_g = None;
        self.ripesa(ctx);
    }
    /// Come `pesa`, ma intanto restano visibili i pesi di prima.
    fn ripesa(&mut self, ctx: &Context) {
        let Some(ix) = self.ix.clone() else { return };
        self.turno_gruppi += 1;
        self.gruppi_pronti = None;
        self.gruppi_vecchi = false;
        self.gruppi_in_corso = true;
        self.t_gruppi = Instant::now();
        let (t, tx, imp, ctx) = (self.turno_gruppi, self.tx.clone(), self.imp.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gruppi::calcola(&ix, &sistema::fonti(&imp))));
            let _ = tx.send(r.map(|g| Msg::Gruppi(t, g)).unwrap_or_else(|_| Msg::Errore("Could not calculate the groups.".into())));
            ctx.request_repaint();
        });
    }

    fn ricevi(&mut self, ctx: &Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Avanza(n, a, b) => {
                    if let Some(l) = &mut self.lavoro {
                        (l.0, l.1, l.2) = (n, a, b);
                    }
                }
                Msg::Pronto(ix, note, t, motore) => {
                    self.lavoro = None;
                    self.ix = Some(ix);
                    self.note = note;
                    self.t_indice = t;
                    if let Some(m) = motore {
                        self.tutto_vivo = m.dischi() == self.ix.as_ref().map_or(0, |ix| ix.dischi.len());
                        let (n, tx, ctx) = (self.turno_vivo, self.tx.clone(), ctx.clone());
                        self.vivo = Some(vivo::segui(*m, vivo::PAUSA, move |x| {
                            let _ = tx.send(Msg::Vivo(n, x));
                            ctx.request_repaint();
                        }));
                    }
                    self.risultati.clear();
                    self.scelta = None;
                    if let Some(ix) = &self.ix {
                        self.riordina.indice_nuovo(ix, &self.imp);
                    }
                    if self.vista == Vista::Dischi {
                        self.vista = Vista::Cerca;
                        self.fuoco = true;
                    }
                    self.cerca();
                    self.pesa(ctx);
                }
                Msg::Vivo(n, x) if n == self.turno_vivo => match x {
                    Notizia::Nuovo(ix) => self.prossimo = Some(ix),
                    Notizia::Perso(e) => {
                        self.lascia_vivo();
                        // una volta può capitare; se si ripete subito, rileggere non serve
                        if self.perso.is_none_or(|t| t.elapsed().as_secs() > 60) {
                            self.da_rileggere = true;
                        } else {
                            self.note.push(format!("Automatic refresh is off, press F5 to refresh: {e}"));
                        }
                        self.perso = Some(Instant::now());
                    }
                    Notizia::Fermo => {
                        self.lascia_vivo();
                        self.note.push("Automatic refresh stopped because of an internal error: press F5 to refresh.".into());
                    }
                },
                Msg::Trovati(t, v, d) if t == self.turno && self.in_ricerca.is_some() => {
                    self.pronto = self.in_ricerca.take().map(|ix| (ix, v, d));
                }
                Msg::Trovati(t, v, d) if t == self.turno => {
                    self.risultati = v;
                    self.t_ricerca = d;
                    self.attesa = false;
                    self.scroll = 0.0;
                    self.scelta = None;
                }
                Msg::Gruppi(t, g) if t == self.turno_gruppi => {
                    self.gruppi_in_corso = false;
                    self.gruppi_pronti = Some(g);
                }
                Msg::Errore(e) => {
                    self.lavoro = None;
                    self.gruppi_in_corso = false;
                    self.avvisa(e);
                }
                _ => {}
            }
        }
    }

    fn esegui(&mut self, a: Azione) {
        let Some(ix) = &self.ix else { return };
        let (i, solo_mostra) = match a {
            Azione::Apri(i) => (i, false),
            Azione::Mostra(i) => (i, true),
        };
        let p = ix.percorso(i);
        // una cartella si apre; di un file si mostra la posizione, a meno che non sia chiesto di aprirlo
        let r = if solo_mostra { sistema::mostra(&p) } else { sistema::apri(&p) };
        if let Err(e) = r {
            let perche = if e.kind() == std::io::ErrorKind::NotFound { "no longer exists: press F5 to refresh".to_string() } else { e.to_string() };
            self.avvisa(format!("{p}: {perche}"));
        }
    }
    fn doppio_clic(&mut self, i: u32) {
        let dir = self.ix.as_ref().is_some_and(|x| x.voci[i as usize].dir());
        self.esegui(if dir { Azione::Apri(i) } else { Azione::Mostra(i) });
    }

    fn barra(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let c = self.ix.is_some();
            for (v, t) in [(Vista::Cerca, "Search"), (Vista::Gruppi, "Group sizes"), (Vista::Libera, "Free up space"), (Vista::Riordina, "Tidy up"), (Vista::Dischi, "Drives")] {
                if ui.add_enabled(c || v == Vista::Dischi, Button::selectable(self.vista == v, t)).clicked() {
                    self.vista = v;
                    self.fuoco = v == Vista::Cerca;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if c && ui.add_enabled(self.lavoro.is_none() && !self.libera.occupata() && !self.riordina.occupata(), Button::new("Refresh (F5)")).clicked() {
                    self.avvia(ui.ctx());
                }
                if let Some((n, a, b, t)) = &self.lavoro {
                    let s = if *b > 0 { format!("{n} {}%", a * 100 / b) } else if *a > 0 { format!("{n} {} items", migliaia(*a)) } else { n.clone() };
                    ui.label(format!("{s} · {} s", t.elapsed().as_secs()));
                    ui.spinner();
                }
            });
        });
        ui.add_space(2.0);
    }

    fn configura_admin(&mut self) {
        if self.admin {
            let m = match sistema::configura_avvio_admin() { Ok(m) => m, Err(e) => format!("Failed: {e}") };
            self.avvisa(m);
        } else if sistema::riavvia_amministratore("--configura-admin") {
            self.avvisa("Confirm the administrator request in the Windows prompt.".into());
        } else {
            self.avvisa("Setup cancelled.".into());
        }
        self.avvio_admin = sistema::avvio_admin_configurato();
        self.copia_ok = sistema::copia_admin_aggiornata();
    }

    fn dischi(&mut self, ui: &mut Ui) {
        ui.add_space(18.0);
        ui.heading("Which drives do you want to scan?");
        ui.label("Scanning only reads. Files are moved only from \"Free up space\" and \"Tidy up\", after you confirm.");
        ui.add_space(8.0);
        for (u, s) in &mut self.unita {
            ui.horizontal(|ui| {
                let et = if u.etichetta.is_empty() { "Local disk" } else { &u.etichetta };
                ui.add_sized([230.0, 26.0], |ui: &mut Ui| ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.checkbox(s, format!("{}  {et} ({})", u.nome, u.fs))).inner);
                if u.totale > 0 {
                    let us = u.totale - u.libero.min(u.totale);
                    ui.add(ProgressBar::new(us as f32 / u.totale as f32).desired_width(260.0).text(format!("{} free of {}", peso(u.libero), peso(u.totale))));
                }
            });
        }
        ui.add_space(8.0);
        let ok = self.unita.iter().any(|u| u.1) && self.lavoro.is_none();
        ui.horizontal(|ui| {
            if ui.add_enabled(ok, Button::new(RichText::new("Start scan").strong())).clicked() {
                self.avvia(ui.ctx());
            }
            if self.lavoro.is_some() {
                ui.spinner();
                ui.label("Reading…");
            }
        });
        ui.add_space(14.0);
        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(RichText::new("Always open as administrator").strong());
            if self.avvio_admin {
                ui.label("Set up. DiskWren always opens as administrator, without asking.");
                if !self.copia_ok {
                    ui.label("The copy that runs as administrator is a different version.");
                    if ui.button("Update the copy").clicked() {
                        self.configura_admin();
                    }
                }
                if ui.button("Remove").clicked() {
                    if self.admin {
                        let m = match sistema::rimuovi_avvio_admin() { Ok(m) => m, Err(e) => format!("Failed: {e}") };
                        self.avvisa(m);
                    } else if sistema::riavvia_amministratore("--rimuovi-admin") {
                        self.avvisa("Confirm the administrator request in the Windows prompt.".into());
                    } else {
                        self.avvisa("Removal cancelled.".into());
                    }
                    self.avvio_admin = sistema::avvio_admin_configurato();
                }
            } else {
                ui.label("DiskWren can always open as administrator without asking every time. You only need to confirm once.");
                if ui.button("Set up").clicked() {
                    self.configura_admin();
                }
            }
        });
        if !self.admin && self.unita.iter().any(|u| u.0.fs.eq_ignore_ascii_case("NTFS")) {
            ui.group(|ui| {
                ui.label(RichText::new("Fast reading is off").strong());
                ui.label("With administrator permission the index of NTFS drives is read directly, which is much faster.\nProtected folders are visible too, so sizes are complete.");
                if ui.button("Restart as administrator").clicked() {
                    self.imp.dischi = self.unita.iter().filter(|u| u.1).map(|u| u.0.nome.clone()).collect();
                    self.salva();
                    if sistema::riavvia_amministratore("--avvia") {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    } else {
                        self.avvisa("Restart cancelled: continuing without administrator permission.".into());
                    }
                }
            });
        }
    }

    fn vista_cerca(&mut self, ui: &mut Ui) {
        let Some(ix) = self.ix.clone() else { return };
        // le frecce e Invio agiscono sull'elenco anche mentre si scrive
        let mut mossa = 0i64;
        let (mut invio, mut copia) = (false, false);
        let libero = self.nuovo_gruppo.is_none();
        if libero {
            ui.input_mut(|i| {
                for (t, d) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, 20), (Key::PageUp, -20)] {
                    while i.consume_key(Modifiers::NONE, t) {
                        mossa += d;
                    }
                }
                invio = i.consume_key(Modifiers::NONE, Key::Enter);
                copia = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::C);
            });
        }
        let r = ui.add(TextEdit::singleline(&mut self.testo).hint_text("Type the name of a file or folder").desired_width(f32::INFINITY).margin(vec2(10.0, 7.0)).font(FontId::proportional(16.0)));
        let r = r.on_hover_text_at_pointer(RichText::new(AIUTO).monospace());
        if self.fuoco {
            r.request_focus();
            self.fuoco = false;
        }
        let mut nuova = r.changed();
        ui.horizontal_wrapped(|ui| {
            for (k, (n, _)) in FILTRI.iter().enumerate() {
                if ui.selectable_label(self.filtro == k, *n).clicked() {
                    self.filtro = k;
                    nuova = true;
                }
            }
        });
        let mut ord = self.ord;
        ui.horizontal(|ui| {
            ui.label("Sort by");
            menu_ordine(ui, "ord1", &mut ord.per, &mut ord.cresce);
            ui.label("then by");
            let mut due = ord.poi.map(|p| p.0);
            ComboBox::from_id_salt("ord2").selected_text(due.map_or("nothing", |c| c.titolo())).height(420.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut due, None, "nothing");
                for c in Colonna::TUTTE.into_iter().filter(|c| *c != ord.per) {
                    ui.selectable_value(&mut due, Some(c), c.titolo());
                }
            });
            if due != ord.poi.map(|p| p.0) {
                ord.poi = due.map(|c| (c, c.cresce_di_solito()));
            }
            if let Some((c, su)) = &mut ord.poi {
                verso(ui, *c, su);
            }
            ui.checkbox(&mut ord.cartelle_prima, "Folders first");
        });
        // intestazione
        let (tr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let largo = tr.width() - 13.0;
        let (lk, ld, lt) = (70.0, 116.0, 140.0);
        let flex = (largo - lk - ld - lt).max(200.0);
        let somma = self.quote[0] + self.quote[1];
        let ln = flex * self.quote[0] / somma;
        let larg = [ln, flex - ln, lk, ld, lt];
        let colonne = move |r: Rect| {
            let mut x = r.min.x;
            larg.map(|w| {
                let q = Rect::from_min_max(pos2(x, r.min.y), pos2(x + w, r.max.y));
                x += w;
                q
            })
        };
        // la colonna del peso e quella della data mostrano ciò per cui si ordina
        let usa = |c: Colonna| ord.per == c || ord.poi.is_some_and(|p| p.0 == c);
        let col_peso = if usa(Colonna::Spazio) && ord.per != Colonna::Dimensione { Colonna::Spazio } else { Colonna::Dimensione };
        let col_data = if usa(Colonna::Creato) && ord.per != Colonna::Data { Colonna::Creato } else { Colonna::Data };
        for (k, (q, c)) in colonne(tr).into_iter().zip([Colonna::Nome, Colonna::Percorso, Colonna::Tipo, col_peso, col_data]).enumerate() {
            let h = ui.interact(q.shrink2(vec2(4.0, 0.0)), ui.scope_id().with(("col", k)), Sense::click());
            let t = match c {
                Colonna::Data => "Modified",
                Colonna::Creato => "Created",
                c => c.titolo(),
            };
            titolo_colonna(ui, q, t, k == 3, (ord.per == c).then_some(ord.cresce), h.hovered());
            if h.clicked() {
                ord.cresce = if ord.per == c { !ord.cresce } else { c.cresce_di_solito() };
                ord.per = c;
            }
        }
        if ord.poi.is_some_and(|p| p.0 == ord.per) {
            ord.poi = None;
        }
        if ord != self.ord {
            self.ord = ord;
            self.imp.ordine = ord;
            self.salva();
            nuova = true;
        }
        let bordo = Rect::from_center_size(pos2(tr.min.x + ln, tr.center().y), vec2(8.0, 24.0));
        let b = ui.interact(bordo, ui.scope_id().with("bordo"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        if b.dragged() {
            let f = ((ln + b.drag_delta().x) / flex).clamp(0.12, 0.88);
            self.quote = [f, 1.0 - f];
        }
        ui.painter().hline(tr.x_range(), tr.max.y, ui.visuals().widgets.noninteractive.bg_stroke);
        if nuova {
            self.cerca();
        }

        let n = self.risultati.len();
        let vis = ((ui.available_height() / RIGA) as usize).max(1);
        if mossa != 0 && n > 0 {
            let s = match self.scelta {
                None => 0,
                Some(s) => (s as i64 + mossa).clamp(0, n as i64 - 1) as usize,
            };
            self.scelta = Some(s);
            self.scroll = self.scroll.clamp((s as f64 + 1.0 - vis as f64).max(0.0), s as f64);
        }
        let ris = &self.risultati;
        let v = ui.visuals().clone();
        let scelta = self.scelta;
        let e = tabella::mostra(ui, "ris", n, &mut self.scroll, self.scelta, |ui, k, r| {
            let i = ris[k];
            let x = &ix.voci[i as usize];
            let c = colonne(r);
            icona(ui, Rect::from_min_size(c[0].min, vec2(24.0, RIGA)), x.dir(), v.weak_text_color());
            let f = FontId::proportional(14.0);
            testo(ui, c[0].with_min_x(c[0].min.x + 22.0), ix.nome(i), v.strong_text_color(), false, f.clone());
            testo(ui, c[1], &ix.cartella(i), if scelta == Some(k) { v.text_color() } else { v.weak_text_color() }, false, f.clone());
            let est = std::str::from_utf8(ricerca::estensione(ix.minuscolo(i))).unwrap_or("");
            testo(ui, c[2], if x.dir() { "folder" } else { est }, v.weak_text_color(), false, f.clone());
            testo(ui, c[3], &peso(if col_peso == Colonna::Spazio { x.alloc } else { x.size }), v.text_color(), true, f.clone());
            testo(ui, c[4].with_min_x(c[4].min.x + 10.0), &sistema::data_locale(if col_data == Colonna::Creato { x.ctime } else { x.mtime }), v.text_color(), false, f);
        });
        if n == 0 && !self.attesa {
            ui.painter().text(e.risposta.rect.center_top() + vec2(0.0, 40.0), Align2::CENTER_CENTER, "No results", FontId::proportional(16.0), ui.visuals().weak_text_color());
        }
        if (e.risposta.clicked() || e.risposta.secondary_clicked()) && e.sotto.is_some() {
            self.scelta = e.sotto;
        }
        let scelto = self.scelta.and_then(|s| self.risultati.get(s).copied());
        if let (true, Some(k)) = (e.risposta.double_clicked(), e.sotto) {
            self.doppio_clic(self.risultati[k]);
        } else if let (true, Some(i)) = (invio, scelto) {
            self.esegui(Azione::Apri(i));
        }
        if let (true, Some(i)) = (copia, scelto) {
            ui.ctx().copy_text(ix.percorso(i));
        }
        if let Some(i) = scelto {
            e.risposta.context_menu(|ui| self.menu(ui, &ix, i));
        }
    }

    fn aggiungi_libera(&mut self, ix: &Indice, i: u32) {
        let m = match self.libera.aggiungi(ix, i, &self.imp) {
            Ok(m) => m,
            Err(m) => format!("Not added: {m}."),
        };
        self.avvisa(m);
    }

    fn menu(&mut self, ui: &mut Ui, ix: &Indice, i: u32) {
        if ui.button("Open").clicked() {
            self.esegui(Azione::Apri(i));
            ui.close();
        }
        if ui.button("Show in File Explorer").clicked() {
            self.esegui(Azione::Mostra(i));
            ui.close();
        }
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(ix.percorso(i));
            ui.close();
        }
        ui.separator();
        if ui.button("Add to Free up space").clicked() {
            self.aggiungi_libera(ix, i);
            ui.close();
        }
        if ix.voci[i as usize].dir() && ui.button("Never suggest").on_hover_text("Free up space and Tidy up will ignore this folder").clicked() {
            let p = ix.percorso(i);
            if !self.imp.protette.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                self.imp.protette.push(p.clone());
                self.salva();
            }
            self.avvisa(format!("Protected folder: {p}"));
            ui.close();
        }
        if ui.button("Put in a group…").clicked() {
            self.nuovo_gruppo = Some((i, String::new()));
            ui.close();
        }
    }

    fn vista_gruppi(&mut self, ui: &mut Ui) {
        let Some(ix) = self.ix.clone() else { return };
        let Some(g) = self.gruppi.take() else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label("Calculating sizes…");
            });
            return;
        };
        let ric: u64 = g.iter().map(|e| e.peso()).sum();
        let us: u64 = ix.dischi.iter().map(|d| d.usato).sum();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} scanned", peso(ric))).strong());
            if us > 0 {
                ui.label(format!("of {} used on the chosen drives.", peso(us)));
                // non può succedere: se succede il conteggio è sbagliato e va detto
                if ric > us + us / 50 && ix.dischi.iter().all(|d| d.metodo == Metodo::Mft) {
                    ui.colored_label(ui.visuals().warn_fg_color, "Sizes add up to more than the used space: something was counted wrong.");
                }
                if us > ric {
                    let r = ui.label(RichText::new(format!("{} unaccounted for", peso(us - ric))).underline());
                    r.on_hover_text("Space Windows marks as used but that doesn't belong to a readable file:\ndisk structures, folder indexes, restore points, folders without read permission.");
                }
            }
        });
        ui.label(RichText::new("Double-click opens the folder, right-click shows the files. A ? means the name comes only from the folder, so it may be wrong.").weak());
        const COL_G: [&str; 6] = ["Name", "Size", "Program", "Data", "Cache", "Number of files"];
        let (mut kg, mut su) = self.imp.ordine_gruppi;
        ui.horizontal(|ui| {
            ui.label("Sort by");
            let prima = kg;
            ComboBox::from_id_salt("ordg").selected_text(COL_G[kg]).height(420.0).show_ui(ui, |ui| {
                for (k, n) in COL_G.iter().enumerate() {
                    ui.selectable_value(&mut kg, k, *n);
                }
            });
            if kg != prima {
                su = kg == 0;
            }
            if ui.button(if kg == 0 { if su { "A to Z" } else { "Z to A" } } else if su { "smallest first" } else { "largest first" }).clicked() {
                su = !su;
            }
        });
        // righe: gruppi e, se aperti, i loro elementi
        enum R {
            G(Gruppo, u64, usize),
            E(usize),
        }
        let valore = |k: &[usize], c: usize| -> u64 {
            k.iter().map(|&i| match c {
                2..=4 => g[i].parti[c - 2],
                5 => g[i].file,
                _ => g[i].peso(),
            }).sum()
        };
        let confronta = |a: (&str, u64), b: (&str, u64)| {
            let o = if kg == 0 { a.0.to_lowercase().cmp(&b.0.to_lowercase()) } else { a.1.cmp(&b.1) };
            if su { o } else { o.reverse() }.then_with(|| a.0.cmp(b.0))
        };
        let mut blocchi: Vec<(Gruppo, Vec<usize>)> =
            Gruppo::TUTTI.into_iter().map(|gr| (gr, (0..g.len()).filter(|&k| g[k].gruppo == gr).collect::<Vec<_>>())).filter(|b| !b.1.is_empty()).collect();
        blocchi.sort_by(|a, b| confronta((a.0.titolo(), valore(&a.1, kg)), (b.0.titolo(), valore(&b.1, kg))));
        let mut righe = vec![];
        for (gr, mut el) in blocchi {
            righe.push(R::G(gr, valore(&el, 1), el.len()));
            if self.aperti.contains(&gr) {
                el.sort_by(|&a, &b| confronta((&g[a].nome, valore(&[a], kg)), (&g[b].nome, valore(&[b], kg))));
                righe.extend(el.into_iter().map(R::E));
            }
        }
        if std::mem::take(&mut self.ritrova_g) {
            self.scelta_g = self.voce_g.as_ref().and_then(|(gr, n)| righe.iter().position(|r| matches!(r, R::E(k) if g[*k].gruppo == *gr && g[*k].nome == *n)));
        }
        let massimo = righe.iter().map(|r| if let R::G(_, p, _) = r { *p } else { 0 }).max().unwrap_or(1).max(1);
        let (tr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let colonne = |r: Rect, largo: f32| {
            let fisse = [90.0, 150.0, 90.0, 90.0, 90.0, 90.0];
            let ln = (largo - fisse.iter().sum::<f32>()).max(160.0);
            let mut x = r.min.x;
            let mut out = vec![];
            for w in std::iter::once(ln).chain(fisse) {
                out.push(Rect::from_min_max(pos2(x, r.min.y), pos2(x + w, r.max.y)));
                x += w;
            }
            out
        };
        let largo = tr.width() - 13.0;
        for (k, (q, t)) in colonne(tr, largo).into_iter().zip(["Name", "Size", "", "Program", "Data", "Cache", "Files"]).enumerate() {
            if k == 2 {
                continue; // barre
            }
            let c = if k > 2 { k - 1 } else { k };
            let h = ui.interact(q.shrink2(vec2(4.0, 0.0)), ui.scope_id().with(("colg", k)), Sense::click());
            titolo_colonna(ui, q, t, k > 0, (kg == c).then_some(su), h.hovered());
            if h.clicked() {
                su = if kg == c { !su } else { c == 0 };
                kg = c;
            }
        }
        // `righe` è già pronta con l'ordine vecchio: il cambio si vede al disegno successivo
        let nuovo_ordine = (kg, su) != self.imp.ordine_gruppi;
        ui.painter().hline(tr.x_range(), tr.max.y, ui.visuals().widgets.noninteractive.bg_stroke);
        let v = ui.visuals().clone();
        let aperti = &self.aperti;
        let e = tabella::mostra(ui, "gruppi", righe.len(), &mut self.scroll_g, self.scelta_g, |ui, k, r| {
            let c = colonne(r, largo);
            let f = FontId::proportional(14.0);
            let barra = |ui: &Ui, p: u64, col: Color32| {
                let b = c[2].shrink2(vec2(10.0, 7.5));
                ui.painter().rect_filled(b.with_max_x(b.min.x + b.width() * (p as f64 / massimo as f64) as f32), 2.0, col);
            };
            match &righe[k] {
                R::G(gr, p, n) => {
                    freccia(ui, pos2(c[0].min.x + 12.0, c[0].center().y), if aperti.contains(gr) { Verso::Giu } else { Verso::Destra }, v.weak_text_color());
                    let s = format!("{}  ({})", gr.titolo(), migliaia(*n as u64));
                    testo(ui, c[0].with_min_x(c[0].min.x + 22.0), &s, v.strong_text_color(), false, FontId::proportional(15.0));
                    testo(ui, c[1], &peso(*p), v.strong_text_color(), true, FontId::proportional(15.0));
                    barra(ui, *p, v.selection.bg_fill);
                }
                R::E(i) => {
                    let x = &g[*i];
                    let nome = if x.incerto { format!("{}  ?", x.nome) } else { x.nome.clone() };
                    testo(ui, c[0].with_min_x(c[0].min.x + 26.0), &nome, v.text_color(), false, f.clone());
                    testo(ui, c[1], &peso(x.peso()), v.text_color(), true, f.clone());
                    barra(ui, x.peso(), v.selection.bg_fill.gamma_multiply(0.6));
                    if matches!(x.gruppo, Gruppo::Giochi | Gruppo::App | Gruppo::Progetti) {
                        for (q, p) in c[3..6].iter().zip(x.parti) {
                            testo(ui, *q, &if p > 0 { peso(p) } else { "–".into() }, v.weak_text_color(), true, f.clone());
                        }
                    }
                    testo(ui, c[6], &migliaia(x.file), v.weak_text_color(), true, f);
                }
            }
        });
        let mut togli = None;
        if (e.risposta.clicked() || e.risposta.secondary_clicked()) && e.sotto.is_some() {
            self.scelta_g = e.sotto;
            self.voce_g = e.sotto.and_then(|k| if let R::E(k) = &righe[k] { Some((g[*k].gruppo, g[*k].nome.clone())) } else { None });
        }
        if let (true, Some(R::G(gr, ..))) = (e.risposta.clicked(), e.sotto.map(|k| &righe[k])) {
            if !self.aperti.remove(gr) {
                self.aperti.insert(*gr);
            }
            self.scelta_g = None;
        }
        if let (true, Some(R::E(k))) = (e.risposta.double_clicked(), e.sotto.map(|k| &righe[k]))
            && let Some(c) = g[*k].cartella
        {
            self.doppio_clic(c);
        }
        let sel = self.scelta_g.and_then(|k| righe.get(k)).and_then(|r| if let R::E(k) = r { Some(&g[*k]) } else { None });
        if let Some(x) = sel {
            let r = e.risposta.clone();
            r.context_menu(|ui| {
                if let Some(c) = x.cartella {
                    if ui.button("Open the folder").clicked() {
                        self.doppio_clic(c);
                        ui.close();
                    }
                    if ui.button("See the files in search").clicked() {
                        self.testo = if ix.voci[c as usize].dir() { format!("\"{}\\\"", ix.percorso(c).trim_end_matches('\\')) } else { format!("\"{}\"", ix.nome(c)) };
                        self.filtro = 0;
                        self.ord = Ordine::solo(Colonna::Dimensione, false);
                        self.vista = Vista::Cerca;
                        self.fuoco = true;
                        self.cerca();
                        ui.close();
                    }
                    if ui.button("Add to Free up space").clicked() {
                        self.aggiungi_libera(&ix, c);
                        ui.close();
                    }
                    if x.gruppo != Gruppo::Tuoi && ui.button("Put in a group…").clicked() {
                        self.nuovo_gruppo = Some((c, String::new()));
                        ui.close();
                    }
                }
                if x.gruppo == Gruppo::Tuoi && ui.button("Remove this group (files stay where they are)").clicked() {
                    togli = Some(x.nome.clone());
                    ui.close();
                }
            });
        }
        self.gruppi = Some(g);
        if nuovo_ordine {
            self.imp.ordine_gruppi = (kg, su);
            self.scelta_g = None;
            self.salva();
            ui.ctx().request_repaint();
        }
        if let Some(n) = togli {
            self.imp.gruppi.retain(|x| x.0 != n);
            self.salva();
            self.pesa(ui.ctx());
        }
    }

    fn finestra_gruppo(&mut self, ctx: &Context) {
        let Some((i, mut nome)) = self.nuovo_gruppo.take() else { return };
        let Some(ix) = self.ix.clone() else { return };
        let mut esistenti: Vec<String> = self.imp.gruppi.iter().map(|g| g.0.clone()).collect();
        esistenti.sort();
        esistenti.dedup();
        let (mut ok, mut chiudi) = (false, false);
        let m = Modal::new(Id::unique("gruppo")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Put in a group");
            ui.label(RichText::new(ix.percorso(i)).weak());
            ui.horizontal_wrapped(|ui| {
                for g in &esistenti {
                    if ui.button(g).clicked() {
                        nome = g.clone();
                        ok = true;
                    }
                }
            });
            let r = ui.add(TextEdit::singleline(&mut nome).hint_text("Group name, for example Switch").desired_width(f32::INFINITY));
            if !r.has_focus() && !r.lost_focus() {
                r.request_focus();
            }
            ok |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.label("This only changes the count: the file stays where it is.");
            ui.horizontal(|ui| {
                ok |= ui.add_enabled(!nome.trim().is_empty(), Button::new("Save")).clicked();
                chiudi = ui.button("Cancel").clicked();
            });
        });
        if ok && !nome.trim().is_empty() {
            let p = ix.percorso(i);
            self.imp.gruppi.retain(|g| !g.1.eq_ignore_ascii_case(&p));
            self.imp.gruppi.push((nome.trim().into(), p));
            self.salva();
            self.pesa(ctx);
        } else if !chiudi && !m.should_close() {
            self.nuovo_gruppo = Some((i, nome));
        }
    }

    fn stato(&mut self, ui: &mut Ui) {
        if self.errore.as_ref().is_some_and(|e| e.1.elapsed().as_secs() > 8) {
            self.errore = None;
        }
        ui.horizontal(|ui| {
            if let Some((e, _)) = &self.errore {
                ui.colored_label(ui.visuals().warn_fg_color, e);
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                return;
            }
            let Some(ix) = &self.ix else {
                return;
            };
            if self.vista == Vista::Cerca {
                ui.label(format!("{} results in {}", migliaia(self.risultati.len() as u64), durata(self.t_ricerca)));
                ui.separator();
            }
            ui.label(format!("{} files and folders read in {}", migliaia(ix.ordine.len() as u64), durata(self.t_indice)));
            ui.separator();
            let rapidi = ix.dischi.iter().filter(|d| d.metodo == Metodo::Mft).count();
            ui.label(if rapidi == ix.dischi.len() { "fast reading" } else if rapidi > 0 { "fast reading on some drives only" } else { "normal reading" });
            ui.separator();
            if self.tutto_vivo {
                ui.label("updates by itself").on_hover_text("New, moved and deleted files appear within a few seconds");
            } else {
                ui.label("press F5 to refresh").on_hover_text("The list updates by itself only on NTFS drives, when DiskWren runs as administrator");
            }
            let neg: u64 = ix.dischi.iter().map(|d| d.negate + d.scartati).sum();
            if neg > 0 {
                ui.separator();
                ui.label(format!("{} unreadable folders or items", migliaia(neg)));
            }
            if !self.note.is_empty() {
                ui.separator();
                ui.colored_label(ui.visuals().warn_fg_color, if self.note.len() == 1 { "1 warning".to_string() } else { format!("{} warnings", self.note.len()) }).on_hover_text(self.note.join("\n"));
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.porta_davanti(&ctx);
        self.ricevi(&ctx);
        self.libera.ricevi();
        self.riordina.ricevi();
        if (self.libera.rileggi || self.riordina.rileggi) && self.lavoro.is_none() {
            // l'elenco dei file è cambiato: si rilegge da solo
            self.libera.rileggi = false;
            self.riordina.rileggi = false;
            match &self.vivo {
                Some(v) if self.tutto_vivo => v.subito(),
                _ => self.avvia(&ctx),
            }
        }
        self.rinfresca(&ctx);
        if self.ix.is_some() && self.nuovo_gruppo.is_none() && !self.libera.occupata() && !self.libera.finestra_aperta() && !self.riordina.occupata() && !self.riordina.finestra_aperta() {
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.avvia(&ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F)) {
                self.vista = Vista::Cerca;
                self.fuoco = true;
            }
        }
        egui::Panel::top("alto").show(ui, |ui| self.barra(ui));
        egui::Panel::bottom("basso").show(ui, |ui| self.stato(ui));
        egui::CentralPanel::default().show(ui, |ui| match self.vista {
            Vista::Dischi => {
                ScrollArea::vertical().show(ui, |ui| self.dischi(ui));
            }
            Vista::Cerca => self.vista_cerca(ui),
            Vista::Gruppi => self.vista_gruppi(ui),
            Vista::Libera => {
                if let Some(ix) = self.ix.clone()
                    && self.libera.mostra(ui, &ix, &mut self.imp)
                {
                    self.salva();
                }
            }
            Vista::Riordina => {
                if let Some(ix) = self.ix.clone()
                    && self.riordina.mostra(ui, &ix, &mut self.imp)
                {
                    self.salva();
                }
            }
        });
        self.finestra_gruppo(&ctx);
        if self.lavoro.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}
