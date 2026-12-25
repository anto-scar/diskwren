//! Schermata "Libera spazio": obiettivo, elenco, conferma divisa per utente, annullamento.
use crate::finestra::{migliaia, peso};
use crate::tabella::{self, RIGA, Verso, freccia, icona, testo};
use eframe::egui::*;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use diskwren::cestino::{self, Operazione, Stato};
use diskwren::indice::Indice;
use diskwren::libera::{self, Avanza, CONDIVISI, Categoria, Livello, Proposta};
use diskwren::sistema::{self, Impostazioni, StatoCestino};

const GB: u64 = 1 << 30;
const SCELTE: [u64; 4] = [5, 10, 25, 50];

enum Msg {
    Trovate(u64, Vec<Proposta>),
    Fatto(Result<Operazione, String>),
    Mosso(Operazione, Vec<String>, &'static str),
}
enum Fase {
    Domanda,
    Cerco(Arc<Avanza>),
    Lista,
    Eseguo(Arc<Avanza>),
    Fatto,
}
struct Conferma {
    /// utente -> (incluso, ha dato il permesso)
    utenti: BTreeMap<String, (bool, bool)>,
    cestino: BTreeMap<String, StatoCestino>,
    /// Elimina senza passare dal Cestino (scelto dall'utente, spento all'inizio).
    senza_cestino: bool,
}

pub struct Libera {
    fase: Fase,
    disco: String,
    scelta: usize, // indice in SCELTE, 4 = altro, 5 = più possibile
    altro: String,
    prop: Vec<Proposta>,
    sel: Vec<bool>,
    manuali: Vec<Proposta>,
    aperti: HashSet<(String, Option<Categoria>)>,
    scroll: f64,
    riga: Option<usize>,
    conferma: Option<Conferma>,
    svuota: Option<usize>,
    op: Option<Operazione>,
    storico: Vec<Operazione>,
    errori: Vec<String>,
    turno: u64,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// La finestra principale deve rileggere i dischi.
    pub rileggi: bool,
}

pub fn io() -> String {
    libera::utente(&std::env::var("USERPROFILE").unwrap_or_default())
}
fn di(u: &str) -> String {
    if u == CONDIVISI { "Shared between users".into() } else if u.eq_ignore_ascii_case(&io()) { format!("{u} (you)") } else { u.into() }
}

impl Libera {
    pub fn nuova() -> Self {
        let (tx, rx) = channel();
        Libera {
            fase: Fase::Domanda, disco: String::new(), scelta: 1, altro: String::new(), prop: vec![], sel: vec![], manuali: vec![], aperti: HashSet::new(),
            scroll: 0.0, riga: None, conferma: None, svuota: None, op: None, storico: cestino::storico(), errori: vec![], turno: 0, tx, rx, rileggi: false,
        }
    }
    pub fn occupata(&self) -> bool {
        matches!(self.fase, Fase::Eseguo(_))
    }
    pub fn finestra_aperta(&self) -> bool {
        self.conferma.is_some() || self.svuota.is_some()
    }

    /// Dal menu della ricerca o dei gruppi.
    pub fn aggiungi(&mut self, ix: &Indice, i: u32, imp: &Impostazioni) -> Result<String, String> {
        if self.occupata() {
            return Err("files are being moved, try again shortly".into());
        }
        let p = libera::scelto(ix, i, &sistema::fonti(imp).luoghi, &imp.protette)?;
        if self.manuali.iter().any(|x| x.percorso == p.percorso) {
            return Ok(format!("{} was already in Free up space", p.percorso));
        }
        let m = format!("Added to Free up space: {} ({})", p.percorso, peso(p.peso));
        self.manuali.push(p.clone());
        if !matches!(self.fase, Fase::Cerco(_)) {
            if !matches!(self.fase, Fase::Lista) {
                self.prop.clear();
                self.sel.clear();
                self.disco = p.percorso[..2].to_uppercase();
            }
            self.fase = Fase::Lista;
            self.unisci(vec![p]);
        }
        Ok(m)
    }
    fn unisci(&mut self, nuove: Vec<Proposta>) {
        for p in nuove {
            // una proposta automatica dentro una scelta a mano non va contata due volte
            let base = format!("{}\\", p.percorso.to_lowercase());
            let mut k = 0;
            while k < self.prop.len() {
                let q = self.prop[k].percorso.to_lowercase();
                if q.starts_with(&base) || q == p.percorso.to_lowercase() {
                    self.prop.remove(k);
                    self.sel.remove(k);
                } else {
                    k += 1;
                }
            }
            let q = p.percorso.to_lowercase();
            if self.prop.iter().any(|x| q.starts_with(&format!("{}\\", x.percorso.to_lowercase()))) {
                continue;
            }
            self.aperti.insert((p.utente.clone(), None));
            self.aperti.insert((p.utente.clone(), Some(p.cat)));
            self.prop.push(p);
            self.sel.push(true);
        }
    }
    fn obiettivo(&self) -> Option<u64> {
        match self.scelta {
            k if k < 4 => Some(SCELTE[k] * GB),
            4 => self.altro.trim().replace(',', ".").parse::<f64>().ok().filter(|x| *x > 0.0).map(|x| (x * GB as f64) as u64),
            _ => None,
        }
    }
    fn scelto(&self) -> u64 {
        self.prop.iter().zip(&self.sel).filter(|x| *x.1).map(|x| x.0.peso).sum()
    }

    fn cerca(&mut self, ctx: &Context, ix: &Arc<Indice>, imp: &Impostazioni) {
        self.turno += 1;
        let av = Arc::new(Avanza::default());
        self.fase = Fase::Cerco(av.clone());
        self.errori.clear();
        let (ix, imp, tx, ctx, d, t) = (ix.clone(), imp.clone(), self.tx.clone(), ctx.clone(), self.disco.clone(), self.turno);
        std::thread::spawn(move || {
            let v = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| libera::cerca(&ix, &sistema::fonti(&imp), &imp.protette, &d, &av))).unwrap_or_default();
            let _ = tx.send(Msg::Trovate(t, v));
            ctx.request_repaint();
        });
    }
    fn esegui(&mut self, ctx: &Context, scelte: Vec<Proposta>, senza_cestino: bool, imp: &Impostazioni) {
        let av = Arc::new(Avanza::default());
        self.fase = Fase::Eseguo(av.clone());
        let (tx, ctx, imp) = (self.tx.clone(), ctx.clone(), imp.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let l = sistema::fonti(&imp).luoghi;
                let mut dischi: Vec<String> = scelte.iter().map(|p| p.percorso[..2].to_uppercase()).collect();
                dischi.sort();
                dischi.dedup();
                for d in dischi {
                    // la cartella di prova sta sullo stesso disco dei file da spostare
                    let c = if l.local.to_uppercase().starts_with(&d) { l.local.clone() } else { d };
                    if senza_cestino {
                        cestino::autoprova_diretta(&c)?;
                    } else {
                        cestino::autoprova(&c)?;
                    }
                }
                cestino::sposta(&scelte, &l, &imp.protette, senza_cestino, &av).map_err(|e| format!("Could not write the log, nothing was touched: {e}"))
            }));
            let _ = tx.send(Msg::Fatto(r.unwrap_or_else(|_| Err("Internal error: check the Windows Recycle Bin.".into()))));
            ctx.request_repaint();
        });
    }
    fn muovi(&mut self, ctx: &Context, mut op: Operazione, annulla: bool) {
        self.fase = Fase::Eseguo(Arc::default());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let e = if annulla { cestino::annulla(&mut op) } else { cestino::svuota(&mut op) };
            let _ = tx.send(Msg::Mosso(op, e, if annulla { "put back" } else { "permanently deleted" }));
            ctx.request_repaint();
        });
    }

    pub fn ricevi(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Trovate(t, v) if t == self.turno && matches!(self.fase, Fase::Cerco(_)) => {
                    self.sel = libera::preseleziona(&v, &io(), self.obiettivo(), false);
                    self.prop = v;
                    self.aperti = self.prop.iter().map(|p| (p.utente.clone(), None)).collect();
                    self.scroll = 0.0;
                    self.riga = None;
                    self.fase = Fase::Lista;
                    let m = self.manuali.clone();
                    self.unisci(m);
                }
                Msg::Fatto(r) => {
                    match r {
                        Ok(op) => self.op = Some(op),
                        Err(e) => {
                            self.op = None;
                            self.errori = vec![e];
                        }
                    }
                    self.manuali.clear();
                    self.prop.clear();
                    self.sel.clear();
                    self.fase = Fase::Fatto;
                    self.storico = cestino::storico();
                    self.rileggi = true;
                }
                Msg::Mosso(op, e, cosa) => {
                    self.errori = e;
                    if !self.errori.is_empty() {
                        self.errori.insert(0, format!("Some files were not {cosa}:"));
                    }
                    self.op = Some(op);
                    self.fase = Fase::Fatto;
                    self.storico = cestino::storico();
                    self.rileggi = true;
                }
                _ => {}
            }
        }
    }

    pub fn mostra(&mut self, ui: &mut Ui, ix: &Arc<Indice>, imp: &mut Impostazioni) -> bool {
        let mut salva = false;
        match &self.fase {
            Fase::Domanda => salva = self.domanda(ui, ix, imp),
            Fase::Cerco(av) => {
                let (f, t) = (av.fatti.load(Ordering::Relaxed), av.totale.load(Ordering::Relaxed));
                let av = av.clone();
                ui.add_space(50.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(if t > 0 { "Comparing files that look like duplicates…" } else { "Looking for what can be freed…" });
                    if t > 0 {
                        ui.add(ProgressBar::new(f as f32 / t as f32).desired_width(320.0).text(format!("{} of {}", peso(f.min(t)), peso(t))));
                    }
                    if ui.button("Skip the comparison").on_hover_text("Show what has been found so far").clicked() {
                        av.stop.store(true, Ordering::Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
            Fase::Lista => salva = self.lista(ui, imp),
            Fase::Eseguo(av) => {
                let (f, t) = (av.fatti.load(Ordering::Relaxed), av.totale.load(Ordering::Relaxed));
                let av = av.clone();
                ui.add_space(50.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(if t > 0 { format!("{} of {} items", migliaia(f), migliaia(t)) } else { "Preparing…".into() });
                    if t > 0 && ui.button("Stop").on_hover_text("What is already in the Recycle Bin can be undone").clicked() {
                        av.stop.store(true, Ordering::Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
            Fase::Fatto => self.fatto(ui),
        }
        let ctx = ui.ctx().clone();
        self.finestra_conferma(&ctx, imp);
        self.finestra_svuota(&ctx);
        salva
    }

    fn domanda(&mut self, ui: &mut Ui, ix: &Arc<Indice>, imp: &mut Impostazioni) -> bool {
        let mut salva = false;
        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(12.0);
            ui.heading("How much space do you want to free up?");
            if !ix.dischi.iter().any(|d| d.nome == self.disco) {
                self.disco = ix.dischi[0].nome.clone();
            }
            ui.horizontal(|ui| {
                for d in &ix.dischi {
                    ui.selectable_value(&mut self.disco, d.nome.clone(), format!("{}  {} free", d.nome, peso(d.totale - d.usato.min(d.totale))));
                }
            });
            ui.horizontal(|ui| {
                for (k, g) in SCELTE.iter().enumerate() {
                    ui.selectable_value(&mut self.scelta, k, format!("{g} GB"));
                }
                ui.selectable_value(&mut self.scelta, 5, "As much as possible");
                ui.selectable_value(&mut self.scelta, 4, "Other:");
                let r = ui.add(TextEdit::singleline(&mut self.altro).desired_width(60.0).hint_text("GB"));
                if r.changed() {
                    self.scelta = 4;
                }
            });
            ui.add_space(6.0);
            let ok = self.scelta != 4 || self.obiettivo().is_some();
            if ui.add_enabled(ok, Button::new(RichText::new("Find what to free up").strong())).clicked() {
                self.cerca(ui.ctx(), ix, imp);
            }
            ui.add_space(8.0);
            ui.label("Looks for temporary files, caches that rebuild themselves, identical duplicates, interrupted downloads, installers already used and archives already extracted.\nNothing is moved without your confirmation, and everything goes through the Recycle Bin.");
            ui.label(RichText::new("To add more: right-click in search or in the groups, then \"Add to Free up space\".").weak());

            if !self.storico.is_empty() {
                ui.add_space(14.0);
                ui.label(RichText::new("Previous operations").strong());
                let mut apri = None;
                for (k, o) in self.storico.iter().take(12).enumerate() {
                    ui.horizontal(|ui| {
                        let (c, r, s) = (o.peso(Stato::NelCestino), o.peso(Stato::Ripristinato), o.peso(Stato::Svuotato));
                        let mut t = sistema::data_locale(o.quando);
                        for (p, n) in [(c, "in the Recycle Bin"), (s, "freed"), (r, "restored")] {
                            if p > 0 {
                                t += &format!("  ·  {} {n}", peso(p));
                            }
                        }
                        ui.label(t);
                        if c > 0 && ui.small_button("Manage").clicked() {
                            apri = Some(k);
                        }
                    });
                }
                if let Some(k) = apri {
                    self.op = Some(self.storico[k].clone());
                    self.errori.clear();
                    self.fase = Fase::Fatto;
                }
            }
            ui.add_space(14.0);
            ui.label(RichText::new("Folders you protected").strong());
            if imp.protette.is_empty() {
                ui.label(RichText::new("None. Right-click a folder in search, then \"Never suggest\".").weak());
            }
            let mut togli = None;
            for (k, p) in imp.protette.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(p);
                    if ui.small_button("Remove protection").clicked() {
                        togli = Some(k);
                    }
                });
            }
            if let Some(k) = togli {
                imp.protette.remove(k);
                salva = true;
            }
        });
        salva
    }

    fn lista(&mut self, ui: &mut Ui, imp: &mut Impostazioni) -> bool {
        let mut salva = false;
        let tot = self.scelto();
        let ob = self.obiettivo();
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() {
                self.fase = Fase::Domanda;
                self.manuali.clear();
            }
            match ob {
                Some(o) => {
                    ui.add(ProgressBar::new((tot as f64 / o as f64).min(1.0) as f32).desired_width(300.0).text(format!("{} selected of {}", peso(tot), peso(o))));
                    if tot < o {
                        ui.label(format!("{} to go", peso(o - tot)));
                    }
                }
                None => {
                    ui.label(RichText::new(format!("{} selected", peso(tot))).strong());
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(tot > 0, Button::new(RichText::new("Continue…").strong())).clicked() {
                    self.apri_conferma();
                }
            });
        });
        let me = io();
        let gialli: u64 = self.prop.iter().zip(&self.sel).filter(|(p, s)| !**s && p.livello == Livello::Giallo && p.utente.eq_ignore_ascii_case(&me)).map(|x| x.0.peso).sum();
        if gialli > 0 && ob.is_none_or(|o| tot < o) {
            ui.horizontal(|ui| {
                ui.label(format!("There are {} more that are less certain, marked in yellow.", peso(gialli)));
                if ui.button("Select them up to the goal").clicked() {
                    let n = libera::preseleziona(&self.prop, &me, ob, true);
                    self.sel.iter_mut().zip(n).for_each(|(s, n)| *s |= n);
                }
            });
        }
        ui.label(RichText::new("Other users' files are never selected automatically. Double-click shows the file, right-click for more actions.").weak());
        if self.prop.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| ui.label("Nothing safe to free up was found."));
            return false;
        }
        enum R {
            U(String, Vec<usize>),
            C(String, Categoria, Vec<usize>),
            P(usize),
        }
        let mut utenti: Vec<String> = self.prop.iter().map(|p| p.utente.clone()).collect();
        utenti.sort_by_key(|u| (!u.eq_ignore_ascii_case(&me), u.to_lowercase()));
        utenti.dedup();
        let mut righe = vec![];
        for u in utenti {
            let di_u: Vec<usize> = (0..self.prop.len()).filter(|&k| self.prop[k].utente == u).collect();
            let aperto = self.aperti.contains(&(u.clone(), None));
            righe.push(R::U(u.clone(), di_u.clone()));
            if !aperto {
                continue;
            }
            for c in Categoria::TUTTE {
                let mut di_c: Vec<usize> = di_u.iter().copied().filter(|&k| self.prop[k].cat == c).collect();
                if di_c.is_empty() {
                    continue;
                }
                di_c.sort_by_key(|&k| std::cmp::Reverse(self.prop[k].peso));
                righe.push(R::C(u.clone(), c, di_c.clone()));
                if self.aperti.contains(&(u.clone(), Some(c))) {
                    righe.extend(di_c.into_iter().map(R::P));
                }
            }
        }
        let v = ui.visuals().clone();
        let (prop, sel, aperti) = (&self.prop, &self.sel, &self.aperti);
        let spunta = |ui: &Ui, x: f32, r: Rect, di: &[usize]| tabella::spunta(ui, r, x, di.iter().filter(|&&k| sel[k]).count(), di.len());
        let somma = |di: &[usize]| (di.iter().map(|&k| prop[k].peso).sum::<u64>(), di.iter().filter(|&&k| sel[k]).map(|&k| prop[k].peso).sum::<u64>());
        let e = tabella::mostra(ui, "libera", righe.len(), &mut self.scroll, self.riga, |ui, k, r| {
            let xp = r.max.x - 110.0;
            let f = FontId::proportional(14.0);
            let testata = |ui: &Ui, x: f32, nome: &str, ap: bool, di: &[usize], f: FontId| {
                freccia(ui, pos2(x + 8.0, r.center().y), if ap { Verso::Giu } else { Verso::Destra }, v.weak_text_color());
                spunta(ui, x + 18.0, r, di);
                let (t, s) = somma(di);
                testo(ui, Rect::from_min_max(pos2(x + 42.0, r.min.y), pos2(xp - 170.0, r.max.y)), &format!("{nome}  ({})", migliaia(di.len() as u64)), v.strong_text_color(), false, f.clone());
                if s > 0 && s < t {
                    testo(ui, Rect::from_min_max(pos2(xp - 170.0, r.min.y), pos2(xp, r.max.y)), &format!("{} selected", peso(s)), v.weak_text_color(), true, FontId::proportional(13.0));
                }
                testo(ui, Rect::from_min_max(pos2(xp, r.min.y), r.max), &peso(t), v.strong_text_color(), true, f);
            };
            match &righe[k] {
                R::U(u, d) => testata(ui, r.min.x, &di(u), aperti.contains(&(u.clone(), None)), d, FontId::proportional(16.0)),
                R::C(u, c, d) => testata(ui, r.min.x + 20.0, c.titolo(), aperti.contains(&(u.clone(), Some(*c))), d, FontId::proportional(15.0)),
                R::P(k) => {
                    let p = &prop[*k];
                    spunta(ui, r.min.x + 58.0, r, &[*k]);
                    icona(ui, Rect::from_min_size(pos2(r.min.x + 80.0, r.min.y), vec2(24.0, RIGA)), p.dir, v.weak_text_color());
                    let xm = r.min.x + 104.0 + (xp - r.min.x - 104.0) * 0.56;
                    let breve = p.percorso.split('\\').skip(3).collect::<Vec<_>>().join("\\");
                    testo(ui, Rect::from_min_max(pos2(r.min.x + 104.0, r.min.y), pos2(xm, r.max.y)), if breve.is_empty() { &p.percorso } else { &breve }, v.text_color(), false, f.clone());
                    let col = if p.livello == Livello::Giallo { v.warn_fg_color } else { v.weak_text_color() };
                    testo(ui, Rect::from_min_max(pos2(xm, r.min.y), pos2(xp, r.max.y)), &p.motivo, col, false, FontId::proportional(13.0));
                    testo(ui, Rect::from_min_max(pos2(xp, r.min.y), r.max), &peso(p.peso), v.text_color(), true, f);
                }
            }
        });
        if let (true, Some(k)) = (e.risposta.clicked() || e.risposta.secondary_clicked(), e.sotto) {
            self.riga = Some(k);
        }
        let x = e.risposta.interact_pointer_pos().map_or(0.0, |p| p.x - e.risposta.rect.min.x);
        if let (true, Some(k)) = (e.risposta.clicked(), e.sotto) {
            let (inizio, di, chiave) = match &righe[k] {
                R::U(u, d) => (18.0, d.clone(), Some((u.clone(), None))),
                R::C(u, c, d) => (38.0, d.clone(), Some((u.clone(), Some(*c)))),
                R::P(k) => (54.0, vec![*k], None),
            };
            if x >= inizio && x <= inizio + 24.0 {
                let tutti = di.iter().all(|&k| self.sel[k]);
                di.iter().for_each(|&k| self.sel[k] = !tutti);
            } else if let Some(c) = chiave {
                if !self.aperti.remove(&c) {
                    self.aperti.insert(c);
                }
            }
        }
        if let (true, Some(R::P(k)), true) = (e.risposta.double_clicked(), e.sotto.and_then(|k| righe.get(k)), x > 80.0) {
            let _ = sistema::mostra(&self.prop[*k].percorso);
        }
        if let Some(R::P(k)) = self.riga.and_then(|k| righe.get(k)) {
            let k = *k;
            let mut proteggi = None;
            e.risposta.context_menu(|ui| {
                let p = &self.prop[k];
                if ui.button("Show in File Explorer").clicked() {
                    let _ = sistema::mostra(&p.percorso);
                    ui.close();
                }
                if let Some(t) = &p.tieni {
                    if ui.button("Show the copy that stays").clicked() {
                        let _ = sistema::mostra(t);
                        ui.close();
                    }
                }
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(p.percorso.clone());
                    ui.close();
                }
                ui.separator();
                if ui.button("Never suggest").clicked() {
                    proteggi = Some(p.percorso.clone());
                    ui.close();
                }
            });
            if let Some(p) = proteggi {
                imp.protette.push(p);
                self.prop.remove(k);
                self.sel.remove(k);
                self.riga = None;
                salva = true;
            }
        }
        salva
    }

    fn apri_conferma(&mut self) {
        let me = io();
        let mut c = Conferma { utenti: BTreeMap::new(), cestino: BTreeMap::new(), senza_cestino: false };
        for (p, _) in self.prop.iter().zip(&self.sel).filter(|x| *x.1) {
            c.utenti.entry(p.utente.clone()).or_insert((true, p.utente.eq_ignore_ascii_case(&me)));
            c.cestino.entry(p.percorso[..2].to_uppercase()).or_insert_with_key(|d| sistema::stato_cestino(d));
        }
        self.conferma = Some(c);
    }

    fn finestra_conferma(&mut self, ctx: &Context, imp: &Impostazioni) {
        let Some(mut c) = self.conferma.take() else { return };
        let me = io();
        let scelte: Vec<&Proposta> = self.prop.iter().zip(&self.sel).filter(|x| *x.1).map(|x| x.0).collect();
        let (mut vai, mut chiudi) = (false, false);
        let m = Modal::new(Id::unique("conferma libera")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading("Move to the Recycle Bin?");
            let ordine: Vec<String> = {
                let mut u: Vec<String> = c.utenti.keys().cloned().collect();
                u.sort_by_key(|u| (!u.eq_ignore_ascii_case(&me), u.to_lowercase()));
                u
            };
            for u in &ordine {
                let suoi: Vec<&&Proposta> = scelte.iter().filter(|p| p.utente == *u).collect();
                let s = c.utenti.get_mut(u).unwrap();
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut s.0, RichText::new(format!("{}  ·  {}", di(u), peso(suoi.iter().map(|p| p.peso).sum()))).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Copy list").on_hover_text("To paste it in a message").clicked() {
                                ui.ctx().copy_text(elenco(u, &suoi));
                            }
                        });
                    });
                    for cat in Categoria::TUTTE {
                        let k: Vec<&&&Proposta> = suoi.iter().filter(|p| p.cat == cat).collect();
                        if !k.is_empty() {
                            ui.label(format!("{}: {} items, {}", cat.titolo(), migliaia(k.len() as u64), peso(k.iter().map(|p| p.peso).sum())));
                        }
                    }
                    if !u.eq_ignore_ascii_case(&me) {
                        let t = if u == CONDIVISI { "This is fine for everyone who uses this PC".into() } else { format!("I asked {u} and I can delete them") };
                        ui.add_enabled(s.0, Checkbox::new(&mut s.1, t));
                    }
                });
            }
            let incluse: Vec<&&Proposta> = scelte.iter().filter(|p| c.utenti[&p.utente].0).collect();
            let tot: u64 = incluse.iter().map(|p| p.peso).sum();
            let permessi = c.utenti.values().all(|u| !u.0 || u.1);
            ui.add_space(4.0);
            ui.checkbox(&mut c.senza_cestino, "Delete right away, without the Recycle Bin");
            // con l'eliminazione diretta il Cestino non c'entra, quindi niente controllo di capienza
            let mut blocco = None;
            if !c.senza_cestino {
                for (d, s) in &c.cestino {
                    let q: u64 = incluse.iter().filter(|p| p.percorso[..2].eq_ignore_ascii_case(d)).map(|p| p.peso).sum();
                    if q == 0 {
                        continue;
                    }
                    if s.disattivato {
                        blocco = Some(format!("The Recycle Bin on drive {d} is turned off: files would be permanently deleted, so nothing will be moved."));
                    } else if s.usato + q > s.capienza {
                        blocco = Some(format!(
                            "The Recycle Bin on {d} holds up to {} and already contains {}. With {} more, Windows would permanently delete the oldest files. Empty it first, or choose fewer files.",
                            peso(s.capienza), peso(s.usato), peso(q)
                        ));
                    }
                }
            }
            if c.senza_cestino {
                ui.colored_label(ui.visuals().warn_fg_color, "Without the Recycle Bin this can't be undone: files will be permanently deleted.");
            } else {
                ui.label("Files in the Recycle Bin can be put back. Space is only freed once you empty it.");
                if let Some(b) = &blocco {
                    ui.colored_label(ui.visuals().warn_fg_color, b);
                    if ui.button("Open the Recycle Bin").clicked() {
                        let _ = sistema::apri_cestino();
                    }
                }
            }
            ui.horizontal(|ui| {
                let etichetta = if c.senza_cestino { format!("Delete permanently ({})", peso(tot)) } else { format!("Move to the Recycle Bin ({})", peso(tot)) };
                vai = ui.add_enabled(tot > 0 && permessi && blocco.is_none(), Button::new(RichText::new(etichetta).strong())).clicked();
                chiudi = ui.button("Cancel").clicked();
                if !permessi {
                    ui.label(RichText::new("A confirmation is missing").weak());
                }
            });
        });
        if vai {
            let s: Vec<Proposta> = scelte.iter().filter(|p| c.utenti[&p.utente].0 && c.utenti[&p.utente].1).map(|p| (*p).clone()).collect();
            self.esegui(ctx, s, c.senza_cestino, imp);
        } else if !chiudi && !m.should_close() {
            self.conferma = Some(c);
        }
    }

    fn fatto(&mut self, ui: &mut Ui) {
        ui.add_space(12.0);
        let mut azione = None;
        if let Some(op) = &self.op {
            let c = op.peso(Stato::NelCestino);
            let (s, r) = (op.peso(Stato::Svuotato), op.peso(Stato::Ripristinato));
            if c > 0 {
                ui.heading(format!("{} in the Recycle Bin", peso(c)));
                ui.label("They still take up space: check that everything works, then empty them. Until then you can undo.");
            }
            if s > 0 {
                ui.heading(format!("{} freed", peso(s)));
            }
            if r > 0 {
                ui.heading(format!("{} put back", peso(r)));
            }
            if c + s + r == 0 {
                ui.heading("No files moved");
            }
            ui.add_space(6.0);
            if c > 0 {
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Undo everything").strong()).on_hover_text("Puts every file back where it was").clicked() {
                        azione = Some(true);
                    }
                    if ui.button("Free the space now…").on_hover_text("Permanently deletes only these files, not the rest of the Recycle Bin").clicked() {
                        azione = Some(false);
                    }
                    if ui.button("Open the Recycle Bin").clicked() {
                        let _ = sistema::apri_cestino();
                    }
                });
            }
            let salt: Vec<_> = op.saltate().collect();
            if !salt.is_empty() {
                ui.add_space(8.0);
                CollapsingHeader::new(format!("{} items left where they were", migliaia(salt.len() as u64))).show(ui, |ui| {
                    ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for (v, m) in salt.iter().take(500) {
                            ui.label(format!("{}: {m}", v.percorso));
                        }
                    });
                });
            }
        }
        for e in self.errori.iter().take(20) {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        ui.add_space(12.0);
        if ui.button("Back to start").clicked() {
            self.op = None;
            self.errori.clear();
            self.fase = Fase::Domanda;
        }
        match (azione, self.op.clone()) {
            (Some(true), Some(op)) => self.muovi(ui.ctx(), op, true),
            (Some(false), Some(op)) => self.svuota = Some(op.quante(Stato::NelCestino)),
            _ => {}
        }
    }

    fn finestra_svuota(&mut self, ctx: &Context) {
        let Some(n) = self.svuota.take() else { return };
        let Some(op) = self.op.clone() else { return };
        let (mut vai, mut chiudi) = (false, false);
        let m = Modal::new(Id::unique("svuota libera")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("Delete permanently?");
            ui.label(format!("{} items, {}. This can't be undone.\nThe rest of the Recycle Bin is not touched.", migliaia(n as u64), peso(op.peso(Stato::NelCestino))));
            ui.horizontal(|ui| {
                vai = ui.button(RichText::new("Delete permanently").strong()).clicked();
                chiudi = ui.button("Cancel").clicked();
            });
        });
        if vai {
            self.muovi(ctx, op, false);
        } else if !chiudi && !m.should_close() {
            self.svuota = Some(n);
        }
    }
}

/// Testo da mandare a un altro utente del PC.
fn elenco(u: &str, p: &[&&Proposta]) -> String {
    let mut s = format!("Files of {u} that I'd like to delete ({} in total):\n", peso(p.iter().map(|p| p.peso).sum()));
    let mut v: Vec<_> = p.to_vec();
    v.sort_by_key(|p| std::cmp::Reverse(p.peso));
    for x in v.iter().take(200) {
        s += &format!("- {} ({}): {}\n", x.percorso, peso(x.peso), x.motivo);
    }
    if v.len() > 200 {
        s += &format!("... and {} smaller ones\n", v.len() - 200);
    }
    s
}
