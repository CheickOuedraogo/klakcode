//! Mesures de latence du prototype.

use std::time::Instant;

#[derive(Default)]
pub struct Latency {
    /// Première frappe pas encore dessinée.
    pending: Option<Instant>,
    render_start: Option<Instant>,
    /// Frappe → fin du dessin (attente de l'écran comprise).
    pub to_paint: Vec<f64>,
    /// Frappe → signal d'image suivant, proche de l'affichage réel.
    pub to_next_frame: Vec<f64>,
    /// Travail CPU par image : mise en page et dessin, hors envoi au GPU.
    pub draw: Vec<f64>,
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

impl Latency {
    pub fn input(&mut self) {
        self.pending.get_or_insert_with(Instant::now);
    }

    pub fn render_start(&mut self) {
        self.render_start = Some(Instant::now());
    }

    /// À appeler en fin de dessin. Renvoie l'instant de la frappe affichée, s'il y en a une.
    pub fn painted(&mut self) -> Option<Instant> {
        if let Some(start) = self.render_start.take() {
            self.draw.push(ms(start));
        }
        let input = self.pending.take()?;
        self.to_paint.push(ms(input));
        Some(input)
    }

    pub fn next_frame(&mut self, input: Instant) {
        self.to_next_frame.push(ms(input));
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn summary(samples: &[f64]) -> String {
    if samples.is_empty() {
        return "aucune mesure".into();
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    format!(
        "p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms (n={})",
        at(0.5),
        at(0.95),
        at(1.),
        sorted.len()
    )
}
