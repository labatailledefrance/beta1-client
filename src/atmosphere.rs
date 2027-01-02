//! Couleur du ciel sans nuage, d'après la hauteur du soleil (logique pure) : la lumière du soleil que l'air renvoie vers
//! l'œil. Les molécules renvoient surtout le bleu (Rayleigh), les poussières un halo blanc autour du soleil (Mie), et
//! l'ozone garde le zénith bleu au crépuscule ; ce qui rebondit plusieurs fois vient d'une table (Hillaire, 2020).
//!
//! Deux tables, faites une fois, ne dépendent que de l'air. L'œil s'habitue : un soir mille fois moins lumineux qu'un midi
//! se voit encore, plus sombre ([`Ciel::new`]).

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

/// Rayons du sol et du haut de l'air (km).
const SOL: f32 = 6360.0;
const HAUT: f32 = 6460.0;
/// Hauteur de l'œil (km).
const OEIL: f32 = 0.1;
/// Ce que chaque kilomètre d'air au niveau de la mer renvoie (Rayleigh, Mie) ou retient (Mie, ozone), par canal.
const RAYLEIGH: [f32; 3] = [5.802e-3, 13.558e-3, 33.1e-3];
const MIE: f32 = 3.996e-3;
const MIE_RETENU: f32 = 4.44e-3;
const OZONE: [f32; 3] = [0.650e-3, 1.881e-3, 0.085e-3];
/// Part de la lumière que renvoie le sol.
const ALBEDO: f32 = 0.2;
/// Pas du calcul le long d'un regard.
const PAS: usize = 16;
/// Ciel de midi : ce qui le met à l'échelle de l'écran, et sa lumière, à laquelle l'œil s'habitue.
const GAIN: f32 = 15.0;
const MIDI: f32 = 0.034;
const HABITUDE: f32 = 0.58;
/// Couleurs un peu plus vives que nature.
const VIVACITE: f32 = 1.25;
/// Ce que gardent les canaux quand le soleil est bas : trois longueurs d'onde ne font pas un spectre, et tireraient le soir
/// sur le vert.
const SOIR: Rgb = [1.0, 0.72, 1.25];

type Rgb = [f32; 3];

fn rgb(f: impl Fn(usize) -> f32) -> Rgb {
    std::array::from_fn(f)
}

fn luminance(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Ce que l'air renvoie et retient par km à la hauteur `h` (km) : Rayleigh, Mie, puis tout ce qui est retenu.
fn air(h: f32) -> (Rgb, f32, Rgb) {
    let (r, m, o) = ((-h / 8.0).exp(), (-h / 1.2).exp(), (1.0 - (h - 25.0).abs() / 15.0).max(0.0));
    let renvoye = rgb(|i| RAYLEIGH[i] * r);
    (renvoye, MIE * m, rgb(|i| renvoye[i] + MIE_RETENU * m + OZONE[i] * o))
}

/// Un regard part du rayon `r` (km), à l'angle de cosinus `mu` du zénith : où il finit (km), et s'il touche le sol.
fn fin(r: f32, mu: f32) -> (f32, bool) {
    let (sol, haut) = (r * r * (mu * mu - 1.0) + SOL * SOL, r * r * (mu * mu - 1.0) + HAUT * HAUT);
    if mu < 0.0 && sol >= 0.0 {
        (-r * mu - sol.sqrt(), true)
    } else {
        ((-r * mu + haut.max(0.0).sqrt()).max(0.0), false)
    }
}

/// Rayon et cosinus du zénith à `t` km le long d'un regard.
fn avance(r: f32, mu: f32, t: f32) -> (f32, f32) {
    let x = (r * r + t * t + 2.0 * r * mu * t).sqrt();
    (x, (r * mu + t) / x)
}

/// Table de `N` hauteurs (km, de 0 à `sommet`) par `M` cosinus (de `bas` à 1), lue entre ses points.
struct Table {
    n: usize,
    m: usize,
    sommet: f32,
    bas: f32,
    points: Vec<Rgb>,
}

impl Table {
    fn new([n, m]: [usize; 2], sommet: f32, bas: f32, f: impl Fn(f32, f32) -> Rgb) -> Table {
        let part = |k: usize, n: usize| k as f32 / (n - 1) as f32;
        let points = (0..n * m).map(|k| f(sommet * part(k / m, n), bas + (1.0 - bas) * part(k % m, m))).collect();
        Table { n, m, sommet, bas, points }
    }

    fn lire(&self, h: f32, mu: f32) -> Rgb {
        let place = |x: f32, n: usize| {
            let x = x.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (x as usize).min(n - 2);
            (i, x - i as f32)
        };
        let ((i, a), (j, b)) = (place(h / self.sommet, self.n), place((mu - self.bas) / (1.0 - self.bas), self.m));
        let p = |i: usize, j: usize| &self.points[i * self.m + j];
        let (x, y, z, t) = (p(i, j), p(i, j + 1), p(i + 1, j), p(i + 1, j + 1));
        rgb(|k| (x[k] * (1.0 - b) + y[k] * b) * (1.0 - a) + (z[k] * (1.0 - b) + t[k] * b) * a)
    }
}

/// Part de la lumière du soleil qui arrive à la hauteur `h`, le soleil à l'angle de cosinus `mu`.
fn soleil_recu(h: f32, mu: f32) -> Rgb {
    static TABLE: OnceLock<Table> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        Table::new([64, 256], HAUT - SOL, -0.25, |h, mu| {
            let (long, sol) = fin(SOL + h, mu);
            if sol {
                return [0.0; 3];
            }
            let dt = long / 24.0;
            let retenu = (0..24).fold([0.0; 3], |s, k| {
                let (r, _) = avance(SOL + h, mu, (k as f32 + 0.5) * dt);
                let a = air(r - SOL).2;
                rgb(|i| s[i] + a[i] * dt)
            });
            rgb(|i| (-retenu[i]).exp())
        })
    });
    if mu < t.bas { [0.0; 3] } else { t.lire(h, mu) }
}

/// Avance d'un pas de `dt` km dans l'air qui renvoie `source` et retient `retenu` : la lumière ajoutée, ce qui passe encore.
fn pas(passe: &mut Rgb, retenu: Rgb, dt: f32, source: Rgb) -> Rgb {
    let part = rgb(|i| (-retenu[i] * dt).exp());
    let ajout = rgb(|i| passe[i] * source[i] * (1.0 - part[i]) / retenu[i].max(1e-9));
    *passe = rgb(|i| passe[i] * part[i]);
    ajout
}

/// Lumière qui a rebondi plusieurs fois, à la hauteur `h`, le soleil à l'angle de cosinus `mu` ; la même de tous côtés.
fn rebonds(h: f32, mu: f32) -> Rgb {
    const COTES: usize = 8;
    static TABLE: OnceLock<Table> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        Table::new([13, 27], 60.0, -0.3, |h, mu| {
            let (r, bas) = (SOL + h.max(OEIL), (1.0 - mu * mu).max(0.0).sqrt());
            let part = 1.0 / (COTES * COTES) as f32;
            let (mut lumiere, mut renvoi) = ([0.0; 3], [0.0; 3]);
            for k in 0..COTES * COTES {
                let vers = -1.0 + 2.0 * ((k / COTES) as f32 + 0.5) / COTES as f32;
                let cote = (2.0 * PI * ((k % COTES) as f32 + 0.5) / COTES as f32).cos() * (1.0 - vers * vers).sqrt();
                let (long, sol) = fin(r, vers);
                let (dt, mut passe) = (long / 12.0, [1.0; 3]);
                let au_soleil = |t: f32, x: f32| (cote * bas * t + (r + vers * t) * mu) / x;
                for k in 0..12 {
                    let t = (k as f32 + 0.5) * dt;
                    let x = avance(r, vers, t).0;
                    let ((ray, mie, retenu), s) = (air(x - SOL), soleil_recu(x - SOL, au_soleil(t, x)));
                    let avant = passe;
                    let recu = pas(&mut passe, retenu, dt, rgb(|i| (ray[i] + mie) * s[i] / (4.0 * PI)));
                    let tout = pas(&mut avant.clone(), retenu, dt, rgb(|i| ray[i] + mie));
                    lumiere = rgb(|i| lumiere[i] + recu[i] * part);
                    renvoi = rgb(|i| renvoi[i] + tout[i] * part);
                }
                let au_sol = au_soleil(long, SOL);
                if sol && au_sol > 0.0 {
                    let s = soleil_recu(0.0, au_sol);
                    lumiere = rgb(|i| lumiere[i] + passe[i] * s[i] * au_sol * ALBEDO / PI * part);
                }
            }
            rgb(|i| lumiere[i] / (1.0 - renvoi[i]))
        })
    });
    if mu < t.bas { [0.0; 3] } else { t.lire(h, mu) }
}

/// Lumière du ciel vers la hauteur de sinus `h`, le soleil à la hauteur de sinus `soleil`, à l'écart d'azimut de cosinus
/// `ecart`.
fn regarder(soleil: f32, h: f32, ecart: f32) -> Rgb {
    let bas = (1.0 - soleil * soleil).max(0.0).sqrt();
    let cote = (1.0 - h * h).max(0.0).sqrt() * ecart;
    let c = cote * bas + h * soleil;
    let phase = 3.0 / (16.0 * PI) * (1.0 + c * c);
    let g = 0.8f32;
    let halo =
        3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + c * c) / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * c).powf(1.5));
    let r = SOL + OEIL;
    let long = fin(r, h).0;
    let (mut passe, mut lumiere, mut debut) = ([1.0; 3], [0.0; 3], 0.0);
    for k in 0..PAS {
        // Des pas de plus en plus longs : l'air est épais près de l'œil.
        let bout = long * ((k + 1) as f32 / PAS as f32).powi(2);
        let (dt, t) = (bout - debut, (bout + debut) / 2.0);
        debut = bout;
        let x = avance(r, h, t).0;
        let mu = (cote * bas * t + (r + h * t) * soleil) / x;
        let ((ray, mie, retenu), s, m) = (air(x - SOL), soleil_recu(x - SOL, mu), rebonds(x - SOL, mu));
        let source = rgb(|i| s[i] * (ray[i] * phase + mie * halo) + m[i] * (ray[i] + mie));
        let ajout = pas(&mut passe, retenu, dt, source);
        lumiere = rgb(|i| lumiere[i] + ajout[i]);
    }
    lumiere
}

/// Le ciel sans nuage sous un soleil donné, en couleurs linéaires d'écran (0 à 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ciel {
    /// Sinus de la hauteur du soleil.
    soleil: f32,
    gain: f32,
}

/// Ciel de la nuit, au zénith et à l'horizon : il n'est jamais noir.
const NUIT: [Rgb; 2] = [[0.005, 0.009, 0.022], [0.014, 0.022, 0.042]];
/// Hauteur (sinus) de l'horizon dont la brume prend la couleur.
const HORIZON: f32 = 0.035;

/// Taille de la carte du ciel : écarts d'azimut au soleil, hauteurs.
pub const CARTE: [usize; 2] = [32, 24];

impl Ciel {
    /// Le ciel sous un soleil de hauteur de sinus `soleil`. L'œil s'habitue à la lumière qui baisse, puis la nuit tombe.
    pub fn new(soleil: f32) -> Ciel {
        let moyenne = luminance(regarder(soleil, 1.0, 1.0)) + 0.25 * luminance(tour(|e| regarder(soleil, HORIZON, e)));
        let nuit = crate::nombres::lisse(-0.21, -0.05, soleil);
        Ciel { soleil, gain: GAIN * (MIDI / moyenne.max(1e-9)).powf(HABITUDE) * nuit }
    }

    /// Couleur à la hauteur de sinus `h`, à l'écart d'azimut de cosinus `ecart` du soleil.
    pub fn vers(&self, h: f32, ecart: f32) -> Rgb {
        let h = h.clamp(0.0, 1.0);
        let c = if self.gain > 0.0 { regarder(self.soleil, h.max(0.005), ecart) } else { [0.0; 3] };
        let (l, k, soir) = (luminance(c), h.powf(0.45), 1.0 - crate::nombres::lisse(0.03, 0.4, self.soleil));
        rgb(|i| {
            let vive = (l + (c[i] - l) * VIVACITE).max(0.0) * (1.0 + (SOIR[i] - 1.0) * soir);
            1.0 - (-vive * self.gain).exp() * (1.0 - NUIT[1][i] - (NUIT[0][i] - NUIT[1][i]) * k)
        })
    }

    pub fn zenith(&self) -> Rgb {
        self.vers(1.0, 1.0)
    }

    /// Couleur moyenne de l'horizon, tout autour.
    pub fn horizon(&self) -> Rgb {
        tour(|e| self.vers(HORIZON, e))
    }

    /// La carte du ciel que lit `ciel.wesl`, en sRGB : une ligne par hauteur, de l'horizon au zénith, une colonne par écart
    /// d'azimut, depuis le soleil ; plus fine à l'horizon et près du soleil.
    pub fn carte(&self) -> Vec<u8> {
        let part = |k: usize, n: usize| (k as f32 / (n - 1) as f32).powi(2);
        let octet = |c: f32| {
            let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
            (s.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        (0..CARTE[0] * CARTE[1])
            .flat_map(|k| {
                let (h, ecart) = (part(k / CARTE[0], CARTE[1]) * FRAC_PI_2, part(k % CARTE[0], CARTE[0]) * PI);
                let [r, v, b] = self.vers(h.sin(), ecart.cos()).map(octet);
                [r, v, b, 255]
            })
            .collect()
    }
}

/// Moyenne d'une couleur tout autour de l'horizon, d'après le cosinus de l'écart au soleil.
fn tour(f: impl Fn(f32) -> Rgb) -> Rgb {
    (0..4).map(|k| f((PI * (k as f32 + 0.5) / 4.0).cos())).fold([0.0; 3], |s, c| rgb(|i| s[i] + c[i] / 4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(degres: f32) -> Ciel {
        Ciel::new(degres.to_radians().sin())
    }

    #[test]
    fn bleu_a_midi_orange_le_soir() {
        let midi = a(60.0);
        let (z, h) = (midi.zenith(), midi.horizon());
        assert!(z[2] > 1.5 * z[1] && z[1] > 1.3 * z[0], "zénith bleu : {z:?}");
        assert!(luminance(h) > 2.0 * luminance(z) && h[0] > 0.6 * h[2], "horizon pâle : {h:?}");
        let soir = a(2.0);
        let (vers, dos) = (soir.vers(0.05, 1.0), soir.vers(0.05, -1.0));
        assert!(vers[0] > 1.3 * vers[2] && vers[0] < 1.0, "orange, sans déborder : {vers:?}");
        assert!(luminance(vers) > 1.5 * luminance(dos), "{vers:?} {dos:?}");
        assert!(soir.zenith()[2] > soir.zenith()[0], "le zénith reste bleu");
    }

    #[test]
    fn la_nuit_tombe_sans_a_coup() {
        let clartes: Vec<f32> = (-20..=20).map(|h| luminance(a(h as f32).horizon())).collect();
        assert!(clartes.windows(2).all(|c| c[1] - c[0] > -0.03 && (c[1] - c[0]).abs() < 0.12), "{clartes:?}");
        let nuit = a(-30.0);
        assert!((nuit.zenith()[2] - NUIT[0][2]).abs() < 1e-4 && nuit.horizon()[2] < 0.05, "{nuit:?}");
    }

    #[test]
    fn la_carte_va_de_l_horizon_au_zenith() {
        let (ciel, carte) = (a(20.0), a(20.0).carte());
        assert_eq!(carte.len(), CARTE[0] * CARTE[1] * 4);
        let bleu = |x: usize, y: usize| f32::from(carte[(y * CARTE[0] + x) * 4 + 2]) / 255.0;
        let zenith = crate::relief::lineaire((bleu(5, CARTE[1] - 1) * 255.0) as u8);
        assert!((zenith - ciel.zenith()[2]).abs() < 0.01, "{zenith} {:?}", ciel.zenith());
        assert!(bleu(0, 0) > bleu(0, CARTE[1] - 1), "l'horizon est plus clair");
    }
}
