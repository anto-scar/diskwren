//! Schermata "Riordina": criterio, anteprima prima/dopo, conferma, annullamento.
use crate::finestra::migliaia;
use crate::tabella::{self, RIGA, Verso, freccia, icona, spunta, testo};
use eframe::egui::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use diskwren::cestino::{self, Operazione, Stato};
use diskwren::indice::Indice;
use diskwren::libera::{Avanza, Livello};
use diskwren::riordino::{self, Criterio, Fermo, ICONE, Luogo, Piano, Scelta, Spostamento};
use diskwren::sistema::{self, Impostazioni};

enum Msg {
    Fatto(Result<Operazione, String>),
    Annullato(Operazione, Vec<String>),
}
enum Fase {
    Domanda,
    Anteprima,
    Eseguo(Arc<Avanza>),
    Fatto,
}

pub struct Riordina {
    fase: Fase,
    luogo: Luogo,
    /// None finché l'utente non sceglie: il criterio si chiede ogni volta.
    per: Option<Criterio>,
    combinato: bool,
    primo: Criterio,
    secondo: Criterio,
    mesi: bool,
    piano: Piano,
    sel: Vec<bool>,
    nuove: Vec<String>,
    chiusi: HashSet<String>,
    scroll: f64,
    riga: Option<usize>,
    conferma: bool,
    op: Option<Operazione>,
    storico: Vec<Operazione>,
    errori: Vec<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// La finestra principale deve rileggere i dischi.
    pub rileggi: bool,
}

/// "C:\Users\marco\Desktop\x" -> "Desktop\x"
fn breve(p: &str) -> String {
    p.split('\\').skip(3).collect::<Vec<_>>().join("\\")
}

impl Riordina {
    pub fn nuova() -> Self {
        let (tx, rx) = channel();
        Riordina {
            fase: Fase::Domanda, luogo: Luogo::Desktop, per: None, combinato: false, primo: Criterio::Tipo, secondo: Criterio::Data, mesi: false, piano: Piano::default(), sel: vec![],
            nuove: vec![], chiusi: HashSet::new(), scroll: 0.0, riga: None, conferma: false, op: None, storico: cestino::storico_riordini(), errori: vec![], tx, rx, rileggi: false,
        }
    }
    pub fn occupata(&self) -> bool {
        matches!(self.fase, Fase::Eseguo(_))
    }
    /// L'utente sta guardando le proposte.
    pub fn in_anteprima(&self) -> bool {
        matches!(self.fase, Fase::Anteprima)
    }
    pub fn finestra_aperta(&self) -> bool {
        self.conferma
    }
    /// I dischi sono stati riletti: un'anteprima già aperta non vale più.
    pub fn indice_nuovo(&mut self, ix: &Indice, imp: &Impostazioni) {
        if matches!(self.fase, Fase::Anteprima) {
            self.proponi(ix, imp);
        }
    }
    pub fn ricevi(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            (self.op, self.errori) = match m {
                Msg::Fatto(Ok(op)) => (Some(op), vec![]),
                Msg::Fatto(Err(e)) => (None, vec![e]),
                Msg::Annullato(op, e) => (Some(op), e),
            };
            self.fase = Fase::Fatto;
            self.storico = cestino::storico_riordini();
            self.rileggi = true;
        }
    }

    fn scelta(&self) -> Option<Scelta> {
        if self.combinato {
            return (self.primo != self.secondo).then_some(Scelta { per: self.primo, poi: Some(self.secondo), mesi: self.mesi });
        }
        self.per.map(|per| Scelta { per, poi: None, mesi: self.mesi })
    }
    fn proponi(&mut self, ix: &Indice, imp: &Impostazioni) {
        let Some(s) = self.scelta() else { return };
        self.conferma = false;
        self.riga = None;
        self.scroll = 0.0;
        self.errori.clear();
        match riordino::proponi(ix, &sistema::fonti(imp).luoghi, &imp.protette, self.luogo, &s) {
            Ok(p) => {
                self.sel = p.sposta.iter().map(|s| s.livello == Livello::Verde).collect();
                self.piano = p;
                self.fase = Fase::Anteprima;
                self.aggiorna_nuove(ix);
            }
            Err(e) => {
                self.errori = vec![e];
                self.fase = Fase::Domanda;
            }
        }
    }
    fn scelti(&self) -> impl Iterator<Item = &Spostamento> {
        self.piano.sposta.iter().zip(&self.sel).filter(|x| *x.1).map(|x| x.0)
    }
    fn aggiorna_nuove(&mut self, ix: &Indice) {
        self.nuove = riordino::cartelle_nuove(ix, self.scelti());
    }

    fn esegui(&mut self, ctx: &Context, imp: &Impostazioni) {
        let scelti: Vec<Spostamento> = self.scelti().cloned().collect();
        let av = Arc::new(Avanza::default());
        self.fase = Fase::Eseguo(av.clone());
        let (tx, ctx, imp) = (self.tx.clone(), ctx.clone(), imp.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let l = sistema::fonti(&imp).luoghi;
                // la cartella di prova sta sullo stesso disco dei file da spostare
                let c = if l.local.get(..2) == l.casa.get(..2) { &l.local } else { &l.casa };
                cestino::autoprova_spostamento(c)?;
                cestino::riordina(&scelti, &l, &imp.protette, &av).map_err(|e| format!("Could not write the log: {e}"))
            }));
            let _ = tx.send(Msg::Fatto(r.unwrap_or_else(|_| Err("Internal error. What was already moved can be undone from \"Previous tidy-ups\".".into()))));
            ctx.request_repaint();
        });
    }
    fn annulla(&mut self, ctx: &Context, mut op: Operazione) {
        self.fase = Fase::Eseguo(Arc::default());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let e = cestino::annulla(&mut op);
            let _ = tx.send(Msg::Annullato(op, e));
            ctx.request_repaint();
        });
    }

    /// true = le impostazioni sono cambiate e vanno salvate.
    pub fn mostra(&mut self, ui: &mut Ui, ix: &Indice, imp: &mut Impostazioni) -> bool {
        let mut salva = false;
        match &self.fase {
            Fase::Domanda => self.domanda(ui, ix, imp),
            Fase::Anteprima => salva = self.anteprima(ui, ix, imp),
            Fase::Eseguo(av) => {
                let (f, t) = (av.fatti.load(Ordering::Relaxed), av.totale.load(Ordering::Relaxed));
                let av = av.clone();
                ui.add_space(50.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(if t > 0 { format!("{} of {} items", migliaia(f), migliaia(t)) } else { "One moment…".into() });
                    if t > 0 && ui.button("Stop").on_hover_text("What was already moved can be undone").clicked() {
                        av.stop.store(true, Ordering::Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
            Fase::Fatto => self.fatto(ui),
        }
        let ctx = ui.ctx().clone();
        self.finestra_conferma(&ctx, imp);
        salva
    }

    fn domanda(&mut self, ui: &mut Ui, ix: &Indice, imp: &Impostazioni) {
        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(12.0);
            ui.heading("What do you want to tidy up, and how?");
            ui.horizontal(|ui| {
                for l in Luogo::TUTTI {
                    if ui.selectable_value(&mut self.luogo, l, l.titolo()).changed() {
                        // il criterio può essere diverso per ogni cartella: si sceglie di nuovo
                        self.per = None;
                        self.combinato = false;
                        self.errori.clear();
                    }
                }
            });
            ui.add_space(4.0);
            for c in Criterio::TUTTI {
                ui.horizontal(|ui| {
                    if ui.radio(!self.combinato && self.per == Some(c), RichText::new(c.titolo()).strong()).clicked() {
                        self.per = Some(c);
                        self.combinato = false;
                    }
                    ui.label(RichText::new(c.spiega()).weak());
                });
            }
            ui.horizontal(|ui| {
                if ui.radio(self.combinato, RichText::new("Combined").strong()).clicked() {
                    self.combinato = true;
                }
                for (id, c, prima) in [("primo", &mut self.primo, "first"), ("secondo", &mut self.secondo, "then")] {
                    ui.label(RichText::new(prima).weak());
                    ComboBox::from_id_salt(id).selected_text(c.titolo()).show_ui(ui, |ui| {
                        for x in Criterio::SEMPLICI {
                            if ui.selectable_value(c, x, x.titolo()).clicked() {
                                self.combinato = true;
                            }
                        }
                    });
                }
                if self.combinato && self.primo == self.secondo {
                    ui.colored_label(ui.visuals().warn_fg_color, "Choose two different criteria");
                }
            });
            let usa_data = if self.combinato { self.primo == Criterio::Data || self.secondo == Criterio::Data } else { self.per == Some(Criterio::Data) };
            if usa_data {
                ui.horizontal(|ui| {
                    ui.label("One folder per");
                    ui.selectable_value(&mut self.mesi, false, "year");
                    ui.selectable_value(&mut self.mesi, true, "month");
                });
            }
            ui.add_space(6.0);
            if ui.add_enabled(self.scelta().is_some(), Button::new(RichText::new("Show preview").strong())).clicked() {
                self.proponi(ix, imp);
            }
            for e in &self.errori {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
            ui.add_space(8.0);
            ui.label("You see every move first and choose what to apply. No file is deleted, renamed or overwritten, and everything can be undone.");
            let g = riordino::GIORNI_RECENTI;
            let t = match self.luogo {
                Luogo::Desktop => format!("Shortcuts, projects and anything used in the last {g} days stay on the Desktop."),
                Luogo::Download => format!("Projects and anything from the last {g} days stay in Downloads. You decide about installers and archives already extracted."),
                l => format!("Only loose files are tidied here: your folders are not touched. Files used in the last {g} days also stay {}.", l.dove()),
            };
            ui.label(RichText::new(t).weak());

            if !self.storico.is_empty() {
                ui.add_space(14.0);
                ui.label(RichText::new("Previous tidy-ups").strong());
                let mut apri = None;
                for (k, o) in self.storico.iter().take(12).enumerate() {
                    ui.horizontal(|ui| {
                        let mut t = sistema::data_locale(o.quando);
                        if let Some(l) = o.voci.first().and_then(|v| Luogo::di(&v.percorso)) {
                            t += &format!("  ·  {}", l.titolo());
                        }
                        for (n, cosa) in [(o.quante(Stato::Spostato), "moved"), (o.quante(Stato::Ripristinato), "put back"), (o.quante(Stato::InAttesa), "interrupted")] {
                            if n > 0 {
                                t += &format!("  ·  {} {cosa}", migliaia(n as u64));
                            }
                        }
                        ui.label(t);
                        if o.quante(Stato::Spostato) + o.quante(Stato::InAttesa) > 0 && ui.small_button("Manage").clicked() {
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
        });
    }

    fn anteprima(&mut self, ui: &mut Ui, ix: &Indice, imp: &mut Impostazioni) -> bool {
        let n = self.sel.iter().filter(|s| **s).count();
        let prima = self.piano.icone();
        let dove = self.luogo.dove();
        let restano = format!("Staying {dove}");
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() {
                self.fase = Fase::Domanda;
            }
            ui.label(RichText::new(format!("Items {dove}: {prima} before, {} after", prima - n)).strong());
            let c = self.piano.restano.iter().filter(|f| f.motivo == "Shortcut").count();
            if self.luogo == Luogo::Desktop && prima - n > ICONE {
                ui.label(RichText::new(format!("(goal {ICONE}; {c} are shortcuts, which stay)")).weak());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(n > 0, Button::new(RichText::new("Apply…").strong())).clicked() {
                    self.conferma = true;
                }
            });
        });
        let cartelle = if self.luogo.solo_file() { "Your folders are not touched." } else { "Folders are not selected automatically." };
        ui.label(RichText::new(format!("{cartelle} Double-click shows the item in File Explorer, right-click for more actions.")).weak());

        enum R<'a> {
            /// chiave, titolo, proposte sotto la testata
            T(String, String, Vec<usize>),
            S(usize),
            F(&'a Fermo),
        }
        let mut gruppi: Vec<(String, Vec<usize>)> = vec![];
        for (k, s) in self.piano.sposta.iter().enumerate() {
            match gruppi.last_mut() {
                Some(g) if g.0.eq_ignore_ascii_case(s.cartella()) => g.1.push(k),
                _ => gruppi.push((s.cartella().into(), vec![k])),
            }
        }
        let mut righe = vec![];
        for (c, di) in gruppi {
            let nuova = if ix.trova(&c).is_none() { "  (new folder)" } else { "" };
            righe.push(R::T(c.clone(), format!("To {}{nuova}  ({})", breve(&c), di.len()), di.clone()));
            if !self.chiusi.contains(&c) {
                righe.extend(di.into_iter().map(R::S));
            }
        }
        for (t, v) in [("To decide: staying where they are", &self.piano.decidi), (restano.as_str(), &self.piano.restano)] {
            if !v.is_empty() {
                righe.push(R::T(t.into(), format!("{t}  ({})", v.len()), vec![]));
                if !self.chiusi.contains(t) {
                    righe.extend(v.iter().map(R::F));
                }
            }
        }

        // intestazione
        let (tr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let colonne = |r: Rect, largo: f32| {
            let (a, w) = (r.min.x + 66.0, largo - 66.0);
            let x = [a, a + w * 0.34, a + w * 0.70, a + w];
            [0, 1, 2].map(|k| Rect::from_min_max(pos2(x[k], r.min.y), pos2(x[k + 1], r.max.y)))
        };
        let largo = tr.width() - 13.0;
        for (q, t) in colonne(tr, largo).into_iter().zip(["Before", "After", "Reason"]) {
            testo(ui, q, t, ui.visuals().strong_text_color(), false, FontId::proportional(13.5));
        }
        ui.painter().hline(tr.x_range(), tr.max.y, ui.visuals().widgets.noninteractive.bg_stroke);
        let v = ui.visuals().clone();
        let (piano, sel, chiusi) = (&self.piano, &self.sel, &self.chiusi);
        let e = tabella::mostra(ui, "riordina", righe.len(), &mut self.scroll, self.riga, |ui, k, r| {
            let c = colonne(r, largo);
            let (f, g) = (FontId::proportional(14.0), FontId::proportional(13.0));
            let ico = Rect::from_min_size(pos2(r.min.x + 42.0, r.min.y), vec2(24.0, RIGA));
            match &righe[k] {
                R::T(chiave, t, di) => {
                    freccia(ui, pos2(r.min.x + 8.0, r.center().y), if chiusi.contains(chiave) { Verso::Destra } else { Verso::Giu }, v.weak_text_color());
                    if !di.is_empty() {
                        spunta(ui, r, r.min.x + 18.0, di.iter().filter(|&&k| sel[k]).count(), di.len());
                    }
                    testo(ui, r.with_min_x(r.min.x + 42.0), t, v.strong_text_color(), false, FontId::proportional(15.0));
                }
                R::S(k) => {
                    let s = &piano.sposta[*k];
                    spunta(ui, r, r.min.x + 22.0, sel[*k] as usize, 1);
                    icona(ui, ico, s.dir, v.weak_text_color());
                    testo(ui, c[0], &breve(&s.percorso), v.text_color(), false, f.clone());
                    testo(ui, c[1], &breve(&s.destinazione), if sel[*k] { v.strong_text_color() } else { v.weak_text_color() }, false, f);
                    testo(ui, c[2], &s.motivo, if s.livello == Livello::Giallo { v.warn_fg_color } else { v.weak_text_color() }, false, g);
                }
                R::F(x) => {
                    icona(ui, ico, x.dir, v.weak_text_color());
                    testo(ui, c[0], &breve(&x.percorso), v.text_color(), false, f.clone());
                    testo(ui, c[1], "stays where it is", v.weak_text_color(), false, f);
                    testo(ui, c[2], &x.motivo, v.weak_text_color(), false, g);
                }
            }
        });
        if let (true, Some(k)) = (e.risposta.clicked() || e.risposta.secondary_clicked(), e.sotto) {
            self.riga = Some(k);
        }
        let x = e.risposta.interact_pointer_pos().map_or(0.0, |p| p.x - e.risposta.rect.min.x);
        // cosa è stato premuto, prima di modificare la selezione
        let (mut inverti, mut chiudi) = (vec![], None);
        if let (true, Some(k)) = (e.risposta.clicked(), e.sotto) {
            match &righe[k] {
                R::T(_, _, di) if !di.is_empty() && (16.0..=40.0).contains(&x) => inverti = di.clone(),
                R::T(c, ..) => chiudi = Some(c.clone()),
                R::S(k) if (16.0..=42.0).contains(&x) => inverti = vec![*k],
                _ => {}
            }
        }
        let percorso = |r: &R| match r {
            R::T(..) => None,
            R::S(k) => Some((piano.sposta[*k].percorso.clone(), piano.sposta[*k].dir)),
            R::F(f) => Some((f.percorso.clone(), f.dir)),
        };
        if let (true, Some((p, _)), true) = (e.risposta.double_clicked(), e.sotto.and_then(|k| righe.get(k)).and_then(percorso), x > 42.0) {
            let _ = sistema::mostra(&p);
        }
        let mut proteggi = None;
        if let Some((p, dir)) = self.riga.and_then(|k| righe.get(k)).and_then(percorso) {
            e.risposta.context_menu(|ui| {
                if ui.button("Show in File Explorer").clicked() {
                    let _ = sistema::mostra(&p);
                    ui.close();
                }
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(p.clone());
                    ui.close();
                }
                if dir && ui.button("Never suggest").on_hover_text("Neither Tidy up nor Free up space will touch this folder").clicked() {
                    proteggi = Some(p.clone());
                    ui.close();
                }
            });
        }
        drop(righe);
        if !inverti.is_empty() {
            let tutti = inverti.iter().all(|&k| self.sel[k]);
            inverti.iter().for_each(|&k| self.sel[k] = !tutti);
            self.aggiorna_nuove(ix);
        }
        if let Some(c) = chiudi
            && !self.chiusi.remove(&c)
        {
            self.chiusi.insert(c);
        }
        if let Some(p) = proteggi {
            if !imp.protette.iter().any(|x| x.eq_ignore_ascii_case(&p)) {
                imp.protette.push(p);
            }
            self.proponi(ix, imp);
            return true;
        }
        false
    }

    fn finestra_conferma(&mut self, ctx: &Context, imp: &Impostazioni) {
        if !self.conferma {
            return;
        }
        let n = self.scelti().count();
        let (mut vai, mut chiudi) = (false, false);
        let m = Modal::new(Id::unique("conferma riordino")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.heading(if n == 1 { "Move 1 item?".into() } else { format!("Move {} items?", migliaia(n as u64)) });
            if !self.nuove.is_empty() {
                ui.label("New folders:");
                ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    for c in &self.nuove {
                        ui.label(RichText::new(breve(c)).strong());
                    }
                });
            }
            ui.label("Every file is checked again right before moving: if it changed, is open, or the destination already has one with the same name, it stays where it is. You can undo everything afterwards.");
            ui.horizontal(|ui| {
                vai = ui.button(RichText::new("Move").strong()).clicked();
                chiudi = ui.button("Cancel").clicked();
            });
        });
        if vai {
            self.conferma = false;
            self.esegui(ctx, imp);
        } else if chiudi || m.should_close() {
            self.conferma = false;
        }
    }

    fn fatto(&mut self, ui: &mut Ui) {
        ui.add_space(12.0);
        let mut annulla = false;
        if let Some(op) = &self.op {
            let (s, r, a) = (op.quante(Stato::Spostato), op.quante(Stato::Ripristinato), op.quante(Stato::InAttesa));
            if s > 0 {
                ui.heading(if s == 1 { "1 item moved".into() } else { format!("{} items moved", migliaia(s as u64)) });
            }
            if r > 0 {
                ui.heading(format!("{} put back", migliaia(r as u64)));
            }
            if a > 0 {
                ui.label("This tidy-up stopped halfway: \"Undo everything\" brings back what had already been moved.");
            } else if s + r == 0 {
                ui.heading("No items moved");
            }
            if s + a > 0 && ui.button(RichText::new("Undo everything").strong()).on_hover_text("Puts every item back where it was and removes the folders created, if empty").clicked() {
                annulla = true;
            }
            if s > 0 {
                ui.add_space(8.0);
                CollapsingHeader::new("Where they went").show(ui, |ui| {
                    ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for v in op.voci.iter().filter(|v| v.stato == Stato::Spostato) {
                            ui.label(format!("{}  →  {}", breve(&v.percorso), breve(v.destinazione.as_deref().unwrap_or(""))));
                        }
                    });
                });
            }
            let salt: Vec<_> = op.saltate().collect();
            if !salt.is_empty() {
                ui.add_space(8.0);
                CollapsingHeader::new(if salt.len() == 1 { "1 item left where it was".into() } else { format!("{} items left where they were", salt.len()) }).default_open(true).show(ui, |ui| {
                    ScrollArea::vertical().id_salt("saltati").max_height(240.0).show(ui, |ui| {
                        for (v, m) in salt {
                            ui.label(format!("{}: {m}", breve(&v.percorso)));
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
            self.per = None;
            self.combinato = false;
            self.fase = Fase::Domanda;
        }
        if let (true, Some(op)) = (annulla, self.op.clone()) {
            self.annulla(ui.ctx(), op);
        }
    }
}
