//! con milioni di righe le coordinate in pixel di egui perderebbero precisione.
use eframe::egui::*;

pub const RIGA: f32 = 23.0;
const BARRA: f32 = 13.0;

pub struct Esito {
    pub risposta: Response,
    /// Riga sotto il puntatore.
    pub sotto: Option<usize>,
}

pub fn mostra(ui: &mut Ui, id: &str, n: usize, scroll: &mut f64, scelta: Option<usize>, mut riga: impl FnMut(&Ui, usize, Rect)) -> Esito {
    let tutto = ui.available_rect_before_wrap();
    ui.allocate_rect(tutto, Sense::hover());
    let corpo = Rect::from_min_max(tutto.min, pos2(tutto.max.x - BARRA, tutto.max.y));
    let risposta = ui.interact(corpo, ui.scope_id().with(id), Sense::click());
    let righe = (corpo.height() / RIGA) as f64;
    let max = (n as f64 - righe).max(0.0);
    if risposta.contains_pointer() {
        let d = ui.input(|i| i.smooth_scroll_delta().y);
        *scroll -= (d / RIGA) as f64;
    }
    // barra di scorrimento
    let bin = Rect::from_min_max(pos2(corpo.max.x + 2.0, corpo.min.y), tutto.max);
    if max > 0.0 {
        let alt = (bin.height() * (righe / n as f64) as f32).clamp(28.0, bin.height());
        let corsa = bin.height() - alt;
        let rb = ui.interact(bin, ui.scope_id().with((id, "barra")), Sense::click_and_drag());
        if let (true, Some(p)) = (rb.is_pointer_button_down_on() || rb.dragged(), rb.interact_pointer_pos()) {
            let chiave = ui.scope_id().with((id, "presa"));
            let y0 = bin.min.y + corsa * (*scroll / max) as f32;
            let presa = if ui.input(|i| i.pointer.any_pressed()) {
                let g = if p.y >= y0 && p.y <= y0 + alt { p.y - y0 } else { alt / 2.0 };
                ui.data_mut(|d| d.insert_temp(chiave, g));
                g
            } else {
                ui.data(|d| d.get_temp(chiave)).unwrap_or(alt / 2.0)
            };
            *scroll = ((p.y - presa - bin.min.y) / corsa.max(1.0)) as f64 * max;
        }
        *scroll = scroll.clamp(0.0, max);
        let y = bin.min.y + corsa * (*scroll / max) as f32;
        let col = if rb.hovered() || rb.dragged() { ui.visuals().widgets.hovered.fg_stroke.color } else { ui.visuals().weak_text_color() };
        let m = Rect::from_min_size(pos2(bin.min.x + 2.0, y), vec2(7.0, alt));
        ui.painter().rect_filled(m, 3.5, col.gamma_multiply(0.6));
    }
    *scroll = scroll.clamp(0.0, max);

    let p = ui.painter_at(corpo);
    let prima = scroll.floor();
    let sfaso = (*scroll - prima) as f32 * RIGA;
    let prima = prima as usize;
    let sotto = risposta.hover_pos().or(risposta.interact_pointer_pos()).filter(|q| corpo.contains(*q)).map(|q| prima + ((q.y - corpo.min.y + sfaso) / RIGA) as usize).filter(|r| *r < n);
    let quante = righe.ceil() as usize + 1;
    let mut figlio = ui.new_child(UiBuilder::new().max_rect(corpo));
    figlio.set_clip_rect(corpo.intersect(ui.clip_rect()));
    for (k, i) in (prima..n.min(prima + quante)).enumerate() {
        let r = Rect::from_min_size(pos2(corpo.min.x, corpo.min.y + k as f32 * RIGA - sfaso), vec2(corpo.width(), RIGA));
        if scelta == Some(i) {
            p.rect_filled(r, 3.0, ui.visuals().selection.bg_fill.gamma_multiply(0.75));
        } else if sotto == Some(i) {
            p.rect_filled(r, 3.0, ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.45));
        }
        riga(&figlio, i, r);
    }
    Esito { risposta, sotto }
}

/// L'elenco è stato aggiornato: dove scorrere e quale riga scegliere perché sotto gli occhi
/// resti la stessa cosa. Se l'elemento scelto non c'è più, non se ne sceglie un altro.
pub fn riaggancia(prima: &[u32], dopo: &[u32], scroll: f64, scelta: Option<usize>) -> (f64, Option<usize>) {
    let dove = |x: u32| dopo.iter().position(|y| *y == x);
    let scelta = scelta.and_then(|s| prima.get(s)).and_then(|x| dove(*x));
    // in cima si resta in cima; altrimenti ci si tiene alla prima riga visibile che esiste ancora
    let alto = scroll as usize;
    let s = if alto == 0 { None } else { prima.iter().enumerate().skip(alto).take(40).find_map(|(k, x)| Some(dove(*x)? as f64 + scroll - k as f64)) };
    (s.unwrap_or(scroll).max(0.0), scelta)
}

/// Testo su una riga sola, tagliato con "…" se non ci sta.
pub fn testo(ui: &Ui, r: Rect, s: &str, col: Color32, a_destra: bool, font: FontId) {
    let mut job = text::LayoutJob::simple_singleline(s.to_owned(), font, col);
    job.wrap = text::TextWrapping::truncate_at_width((r.width() - 10.0).max(4.0));
    let g = ui.painter().layout_job(job);
    let y = r.center().y - g.size().y / 2.0;
    let x = if a_destra { r.max.x - 6.0 - g.size().x } else { r.min.x + 4.0 };
    ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).galley(pos2(x, y), g, col);
}

/// Icone disegnate a mano: non dipendono dai caratteri installati.
pub fn icona(ui: &Ui, r: Rect, cartella: bool, tenue: Color32) {
    let p = ui.painter_at(r.intersect(ui.clip_rect()));
    let c = pos2(r.min.x + 12.0, r.center().y);
    if cartella {
        let col = Color32::from_rgb(222, 166, 52);
        p.rect_filled(Rect::from_min_size(c + vec2(-7.5, -6.0), vec2(7.0, 4.0)), 1.5, col.gamma_multiply(0.8));
        p.rect_filled(Rect::from_min_size(c + vec2(-7.5, -4.0), vec2(15.0, 10.0)), 1.5, col);
    } else {
        let s = Stroke::new(1.2, tenue);
        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 13.0)), 1.5, s, StrokeKind::Inside);
        for y in [-2.5, 0.5, 3.0] {
            p.hline(c.x - 2.5..=c.x + 2.5, c.y + y, Stroke::new(1.0, tenue.gamma_multiply(0.7)));
        }
    }
}

#[derive(Clone, Copy)]
pub enum Verso {
    Su,
    Giu,
    Destra,
}
pub fn freccia(ui: &Ui, c: Pos2, v: Verso, col: Color32) {
    let k = 4.0;
    let pt = match v {
        Verso::Su => [vec2(-k, k * 0.6), vec2(k, k * 0.6), vec2(0.0, -k * 0.6)],
        Verso::Giu => [vec2(-k, -k * 0.6), vec2(k, -k * 0.6), vec2(0.0, k * 0.6)],
        Verso::Destra => [vec2(-k * 0.6, -k), vec2(-k * 0.6, k), vec2(k * 0.6, 0.0)],
    };
    ui.painter().add(Shape::convex_polygon(pt.map(|d| c + d).to_vec(), col, Stroke::NONE));
}

/// Casella di spunta disegnata nella riga `r`, a partire da `x`: `n` scelti su `tot`.
pub fn spunta(ui: &Ui, r: Rect, x: f32, n: usize, tot: usize) {
    let v = ui.visuals();
    let q = Rect::from_center_size(pos2(x + 9.0, r.center().y), vec2(14.0, 14.0));
    let p = ui.painter_at(r);
    if n == 0 {
        p.rect_stroke(q, 3.0, Stroke::new(1.2, v.weak_text_color()), StrokeKind::Inside);
        return;
    }
    p.rect_filled(q, 3.0, v.selection.bg_fill);
    let s = Stroke::new(2.0, v.selection.stroke.color);
    if n == tot {
        p.line_segment([q.min + vec2(3.0, 7.0), q.min + vec2(6.0, 10.5)], s);
        p.line_segment([q.min + vec2(6.0, 10.5), q.min + vec2(11.0, 4.0)], s);
    } else {
        p.hline(q.min.x + 3.0..=q.max.x - 3.0, q.center().y, s);
    }
}

#[cfg(test)]
mod prove {
    use super::riaggancia;
    #[test]
    fn elenco_aggiornato_sotto_gli_occhi() {
        let a: Vec<u32> = (100..200).collect();
        // due righe nuove prima di quelle visibili: si scorre di due
        let b: Vec<u32> = [1, 2].into_iter().chain(100..200).collect();
        assert_eq!(riaggancia(&a, &b, 10.5, Some(12)), (12.5, Some(14)));
        // in cima si vedono le novità
        assert_eq!(riaggancia(&a, &b, 0.4, Some(0)), (0.4, Some(2)));
        // sparita la prima visibile e quella scelta: vale la riga dopo, e nessuna scelta
        let c: Vec<u32> = (100..200).filter(|x| ![110, 112].contains(x)).collect();
        assert_eq!(riaggancia(&a, &c, 10.0, Some(12)), (9.0, None));
        assert_eq!(riaggancia(&a, &[], 10.0, Some(5)), (10.0, None));
        assert_eq!(riaggancia(&[], &a, 0.0, Some(5)), (0.0, None));
    }
}
