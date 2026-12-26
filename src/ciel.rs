//! Ciel, jour et nuit, météo à l'écran (A-11) : logique pure, testée en natif.
//!
//! À partir de l'heure UTC du jeu, du point visé et de la météo reçue, on
//! calcule tout ce que le rendu applique : direction et force de la lumière
//! (soleil, ou lune la nuit), lumière ambiante, couleurs du ciel, nuages,
//! étoiles, brume. Le rendu (`ciel_rendu`) ne fait que poser ces
//! valeurs, comme un template qui reçoit ses variables.
//!
//! Repère du rendu : x et y sont ceux de la grille de la zone (Lambert-93 ou
//! UTM), z vers le haut. Le nord de la grille n'est pas le vrai nord (jusqu'à
//! 3° d'écart en Corse) : soleil, lune et vent sont tournés de cet écart.

use beta1_common::astres;
use beta1_common::catalogue::TypeZombie;
use beta1_common::geodesie::{self, Geo};
use beta1_common::protocol::MeteoLocale;
use beta1_common::vue::Conditions;

/// Éclairement du soleil haut, sans nuage (lux, réglage de P-24).
pub const LUX_SOLEIL: f32 = 11_000.0;
/// Lumière de la nuit, artistique (lux) : une « nuit américaine » de cinéma,
/// qui garde ombres et modelé, même lune couchée ou cachée par les nuages ;
/// plus forte à la pleine lune.
pub const LUX_LUNE: f32 = 1100.0;
/// Hauteur minimale (sinus) de la lumière de la nuit : lune basse ou couchée,
/// elle vient de sa direction, mais d'assez haut pour éclairer le sol.
const LUNE_HAUTEUR_MIN: f32 = 0.6;
/// Ambiante de jour (réglage de P-24) et de nuit.
pub const AMBIANTE_JOUR: f32 = 900.0;
/// Voir [`AMBIANTE_JOUR`].
pub const AMBIANTE_NUIT: f32 = 380.0;

/// Repère local : vecteurs unitaires de l'est et du nord géographiques dans la grille de `zone` en `g`.
pub fn repere(zone: u8, g: Geo) -> ([f32; 2], [f32; 2]) {
    let n = geodesie::nord(zone, g).map_or([0.0, 1.0], |(n, _)| [n[0] as f32, n[1] as f32]);
    ([n[1], -n[0]], n)
}

/// Direction (est, nord, haut) → repère du rendu.
pub fn vers_monde(d: [f64; 3], est: [f32; 2], nord: [f32; 2]) -> [f32; 3] {
    let (e, n) = (d[0] as f32, d[1] as f32);
    [e * est[0] + n * nord[0], e * est[1] + n * nord[1], d[2] as f32]
}

fn lisse(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn melange(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn fois(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Tout ce que le rendu pose pour une heure, un lieu et une météo (couleurs linéaires).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eclairage {
    /// Direction du soleil (vers lui), repère du rendu.
    pub soleil: [f32; 3],
    /// Direction de la lune (vers elle), repère du rendu.
    pub lune: [f32; 3],
    /// Part éclairée de la lune.
    pub lune_eclairee: f32,
    /// Direction de la source de la lumière directionnelle (soleil, ou lune la nuit).
    pub lumiere: [f32; 3],
    /// Éclairement de la lumière directionnelle (lux).
    pub lux: f32,
    /// Couleur de la lumière directionnelle.
    pub couleur: [f32; 3],
    /// Lumière ambiante (luminosité de Bevy) et sa couleur.
    pub ambiante: f32,
    /// Voir [`Eclairage::ambiante`].
    pub couleur_ambiante: [f32; 3],
    /// Ciel au zénith et à l'horizon.
    pub zenith: [f32; 3],
    /// Voir [`Eclairage::zenith`].
    pub horizon: [f32; 3],
    /// Teinte des nuages éclairés.
    pub nuages_couleur: [f32; 3],
    /// Couverture nuageuse (0 à 1).
    pub nuages: f32,
    /// Jour : 0 la nuit, 1 en plein jour (crépuscule civil entre les deux).
    pub jour: f32,
    /// Visibilité (m), pour le brouillard.
    pub visibilite: f32,
    /// Éclairement d'un sol horizontal, rapporté au plein jour (0 à 1 par
    /// canal) : teinte de la carte à plat, qui prolonge le relief éclairé.
    pub teinte_sol: [f32; 3],
}

/// Ce qu'un éclair ajoute en plein, à toute distance : lumière ambiante, ciel et nuages.
const ECLAIR_AMBIANTE: f32 = 2200.0;
const ECLAIR_CIEL: [f32; 3] = [0.42, 0.46, 0.6];

impl Eclairage {
    /// Le même, illuminé par un éclair d'éclat `k` (0 à 1) : une lumière froide, sans ombres, qui vient de tout le ciel.
    pub fn sous_un_eclair(mut self, k: f32) -> Eclairage {
        if k <= 0.0 {
            return self;
        }
        let ajoute = |c: [f32; 3], t: f32| std::array::from_fn(|i| c[i] + t * k * ECLAIR_CIEL[i]);
        let part = ECLAIR_AMBIANTE * k / (self.ambiante + ECLAIR_AMBIANTE * k);
        self.ambiante += ECLAIR_AMBIANTE * k;
        self.couleur_ambiante = melange(self.couleur_ambiante, [0.8, 0.86, 1.0], part);
        self.zenith = ajoute(self.zenith, 1.0);
        self.horizon = ajoute(self.horizon, 0.7);
        self.nuages_couleur = ajoute(self.nuages_couleur, 1.2);
        self.teinte_sol = self.teinte_sol.map(|c| c + (1.0 - c) * 0.8 * k);
        self
    }
}

/// Éclairement (par canal) d'un sol horizontal sous une ambiante et une lumière directionnelle.
fn eclairement(ambiante: f32, couleur_ambiante: [f32; 3], lux: f32, couleur: [f32; 3], hauteur: f32) -> [f32; 3] {
    let direct = lux * hauteur.max(0.0) / std::f32::consts::PI;
    std::array::from_fn(|k| ambiante * couleur_ambiante[k] + direct * couleur[k])
}

/// Brouillard linéaire (début, fin, en m de l'œil) : la visibilité météo
/// commence un peu avant le point visé, à `distance` m de l'œil, pour que la
/// zone commandée reste lisible ; il cache toujours la fin du rendu (`far`).
pub fn brouillard(visibilite: f32, distance: f32, far: f32) -> (f32, f32) {
    let fin_max = (far * 0.9).max(2500.0);
    let debut = (distance * 0.75).min(fin_max * 0.5);
    let fin = (debut + visibilite.max(150.0)).min(fin_max);
    (debut, fin)
}

/// Éclairage à l'heure `heure_ms` (UTC) au point `g` de la zone `zone`, sous la météo `m`.
pub fn eclairage(heure_ms: i64, zone: u8, g: Geo, m: &MeteoLocale) -> Eclairage {
    let (est, nord) = repere(zone, g);
    let s = astres::soleil(heure_ms, g);
    let l = astres::lune(heure_ms, g);
    let soleil = vers_monde(s.direction(), est, nord);
    let lune = vers_monde(l.astre.direction(), est, nord);
    let h = s.hauteur.to_degrees() as f32;
    let nuages = f32::from(m.nuages.min(100)) / 100.0;
    let pluie = (m.pluie_mmh() + m.neige_mmh() * 3.0).min(8.0) / 8.0;
    // Jour : crépuscule civil (−6°) au soleil à 6° au-dessus de l'horizon.
    let jour = lisse(-6.0, 6.0, h);
    // Les nuages bouchent la lumière directe, la pluie assombrit tout.
    let voile = (1.0 - 0.8 * nuages.powf(1.5)) * (1.0 - 0.4 * pluie);
    let lux_soleil = LUX_SOLEIL * lisse(-1.0, 10.0, h) * voile;
    let lux_lune = LUX_LUNE * (0.55 + 0.45 * l.eclairee as f32) * (1.0 - 0.45 * nuages) * (1.0 - jour);
    let haut_lune = {
        let [x, y, z] = lune;
        let z = z.max(LUNE_HAUTEUR_MIN);
        let k = ((1.0 - z * z) / (x * x + y * y).max(1e-9)).sqrt();
        [x * k, y * k, z]
    };
    // Couleur du soleil : orangé près de l'horizon, blanc chaud au-dessus de 25°.
    let chaud = lisse(0.0, 25.0, h);
    let couleur_soleil = melange([1.0, 0.45, 0.2], [1.0, 0.93, 0.82], chaud);
    let gris = |c: [f32; 3]| melange(c, [0.8, 0.82, 0.85], nuages * 0.7);
    let (lumiere, lux, couleur) = if lux_soleil >= lux_lune {
        (soleil, lux_soleil, gris(couleur_soleil))
    } else {
        (haut_lune, lux_lune, [0.62, 0.72, 1.0])
    };
    // Ambiante : plus forte sous un ciel couvert (lumière diffuse), bleutée la nuit.
    let ambiante = AMBIANTE_NUIT + (AMBIANTE_JOUR * (1.0 + 0.5 * nuages) * (1.0 - 0.35 * pluie) - AMBIANTE_NUIT) * jour;
    let couleur_ambiante = melange([0.5, 0.6, 0.9], [0.75, 0.8, 0.95], jour);
    // Ciel : nuit, crépuscule (horizon orangé côté soleil, moyenné ici), jour ; puis gris des nuages.
    let crepuscule = (1.0 - lisse(2.0, 15.0, h)) * lisse(-8.0, 0.0, h);
    let zenith_jour = melange([0.06, 0.12, 0.30], [0.08, 0.22, 0.62], lisse(5.0, 35.0, h));
    let horizon_jour = melange([0.55, 0.65, 0.80], [0.95, 0.5, 0.25], crepuscule);
    let (zenith_nuit, horizon_nuit) = ([0.003, 0.005, 0.014], [0.012, 0.018, 0.035]);
    let mut zenith = melange(zenith_nuit, zenith_jour, jour);
    let mut horizon = melange(horizon_nuit, horizon_jour, lisse(-8.0, 2.0, h));
    let couvert = fois([0.42, 0.44, 0.47], 0.15 + 0.85 * jour);
    zenith = fois(melange(zenith, couvert, nuages * 0.85), 1.0 - 0.45 * pluie);
    horizon = fois(melange(horizon, fois(couvert, 1.15), nuages * 0.8), 1.0 - 0.35 * pluie);
    let nuages_couleur = fois(
        melange([0.03, 0.035, 0.045], melange([1.0, 0.62, 0.42], [0.95, 0.95, 0.95], chaud), jour),
        1.0 - 0.5 * nuages.powf(2.0) - 0.3 * pluie,
    );
    Eclairage {
        soleil,
        lune,
        lune_eclairee: l.eclairee as f32,
        lumiere,
        lux,
        couleur,
        ambiante,
        couleur_ambiante,
        zenith,
        horizon,
        nuages_couleur,
        nuages,
        jour,
        visibilite: m.visibilite(),
        teinte_sol: {
            let i = eclairement(ambiante, couleur_ambiante, lux, couleur, lumiere[2]);
            let r = eclairement(AMBIANTE_JOUR, [0.75, 0.8, 0.95], LUX_SOLEIL, [1.0, 0.93, 0.82], 0.5);
            std::array::from_fn(|k| (i[k] / r[k]).min(1.0))
        },
    }
}

/// Décalage de l'heure légale (minutes) dans la zone `zone` à l'heure `heure_ms` (UTC).
pub fn decalage(zone: u8, heure_ms: i64) -> i64 {
    let ete_europe = || {
        // Heure d'été européenne : du dernier dimanche de mars au dernier dimanche d'octobre, à 1 h UTC.
        let (an, _, _) = civil(heure_ms.div_euclid(86_400_000));
        let dernier_dimanche = |mois: i64| {
            let fin = jours(an, mois + 1, 1) - 1;
            fin - (fin + 4).rem_euclid(7)
        };
        let debut = dernier_dimanche(3) * 86_400_000 + 3_600_000;
        let fin = dernier_dimanche(10) * 86_400_000 + 3_600_000;
        (debut..fin).contains(&heure_ms)
    };
    match zone {
        0 => 60 + if ete_europe() { 60 } else { 0 },
        1 => -240,
        2 => -180,
        3 => 240,
        4 => 180,
        // Saint-Pierre-et-Miquelon : −3 h, −2 h en été (règle nord-américaine, approchée par l'européenne).
        5 => -180 + if ete_europe() { 60 } else { 0 },
        _ => 0,
    }
}

/// Jours depuis 1970 d'une date civile (algorithme de H. Hinnant).
fn jours(an: i64, mois: i64, jour: i64) -> i64 {
    let (an, mois) = if mois > 12 { (an + 1, mois - 12) } else { (an, mois) };
    let y = if mois <= 2 { an - 1 } else { an };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mois + if mois > 2 { -3 } else { 9 }) + 2) / 5 + jour - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Date civile (an, mois, jour) de `j` jours depuis 1970.
fn civil(j: i64) -> (i64, i64, i64) {
    let z = j + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Jour de l'année (0 : le 1er janvier) à l'heure `heure_ms` (UTC), fraction comprise.
pub fn jour_de_l_annee(heure_ms: i64) -> f32 {
    let j = heure_ms.div_euclid(86_400_000);
    let (an, _, _) = civil(j);
    (j - jours(an, 1, 1)) as f32 + heure_ms.rem_euclid(86_400_000) as f32 / 86_400_000.0
}

/// Heure légale du jour (h, de 0 à 24) dans la zone `zone` à l'heure `heure_ms` (UTC).
pub fn heure_du_jour(zone: u8, heure_ms: i64) -> f32 {
    ((heure_ms + decalage(zone, heure_ms) * 60_000).rem_euclid(86_400_000) as f64 / 3_600_000.0) as f32
}

/// Instant (ms UTC) du même jour légal que `heure_ms`, dans la zone `zone`, où il est `h`
/// heures (heure légale, de 0 à 24) : l'heure imposée au ciel par l'éditeur.
pub fn a_l_heure(zone: u8, heure_ms: i64, h: f32) -> i64 {
    let ms = heure_ms + decalage(zone, heure_ms) * 60_000;
    let debut = ms - ms.rem_euclid(86_400_000);
    let voulu = debut + (f64::from(h.clamp(0.0, 24.0)) * 3_600_000.0) as i64;
    voulu - decalage(zone, heure_ms) * 60_000
}

/// Heure légale « 14 h 05 » dans la zone `zone`.
pub fn heure_locale(zone: u8, heure_ms: i64) -> String {
    let mn = (heure_ms.div_euclid(60_000) + decalage(zone, heure_ms)).rem_euclid(1440);
    format!("{} h {:02}", mn / 60, mn % 60)
}

/// Date légale courte « mar. 1 déc. » dans la zone `zone`.
pub fn date_locale(zone: u8, heure_ms: i64) -> String {
    const JOURS: [&str; 7] = ["jeu.", "ven.", "sam.", "dim.", "lun.", "mar.", "mer."];
    const MOIS: [&str; 12] =
        ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    let j = (heure_ms.div_euclid(60_000) + decalage(zone, heure_ms)).div_euclid(1440);
    let (_, m, d) = civil(j);
    // Le 1er janvier 1970 était un jeudi.
    format!("{} {d} {}", JOURS[j.rem_euclid(7) as usize], MOIS[(m - 1) as usize])
}

/// D'où vient le vent (« de l'ouest »…) : `vent` est le sens où va l'air (est, nord).
pub fn provenance(vent: [f32; 2]) -> &'static str {
    const NOMS: [&str; 8] =
        ["du nord", "du nord-est", "de l'est", "du sud-est", "du sud", "du sud-ouest", "de l'ouest", "du nord-ouest"];
    // Azimut d'où il vient : l'opposé du sens où il va.
    let az = (-vent[0]).atan2(-vent[1]).to_degrees().rem_euclid(360.0);
    NOMS[((az + 22.5) / 45.0) as usize % 8]
}

/// Pluie d'orage (mm/h) : à partir de la première la foudre tombe, à la seconde l'orage est au plus fort. Les prévisions ne
/// disent pas l'orage ; à leur maille, de plusieurs kilomètres, seule une averse d'orage donne autant d'eau en une heure.
const PLUIE_D_ORAGE: (f32, f32) = (7.0, 20.0);
/// Plus froid (°C), une forte pluie est celle d'une perturbation d'hiver, sans foudre.
const TEMPERATURE_D_ORAGE: i8 = 6;

/// Force de l'orage, de 0 à 1 ; `None` : il n'y en a pas (A-11).
pub fn orage(m: &MeteoLocale) -> Option<f32> {
    let (debut, plein) = PLUIE_D_ORAGE;
    let pluie = m.pluie_mmh();
    (pluie >= debut && m.temperature >= TEMPERATURE_D_ORAGE).then(|| ((pluie - debut) / (plein - debut)).min(1.0))
}

/// Plafond sous lequel on le donne (m) : au-dessus, il ne gêne plus aucun aéronef.
const PLAFOND_DIT: f32 = 1500.0;
/// Vagues à partir desquelles on les donne (m).
const VAGUES_DITES: f32 = 0.5;

/// Résumé lisible : « 12 °C, couvert, plafond 300 m, pluie, vent 9 m/s de l'ouest, vagues 2,5 m ».
pub fn resume(m: &MeteoLocale) -> String {
    let ciel = match m.nuages {
        0..=15 => "dégagé",
        16..=45 => "peu nuageux",
        46..=80 => "nuageux",
        _ => "couvert",
    };
    let mut s = format!("{} °C, {ciel}", m.temperature);
    if let Some(p) = m.plafond_m().filter(|p| *p < PLAFOND_DIT) {
        s.push_str(&format!(", plafond {p:.0} m"));
    }
    if m.neige_mmh() >= 0.1 {
        s.push_str(", neige");
    } else if orage(m).is_some() {
        s.push_str(", orage");
    } else if m.pluie_mmh() >= 4.0 {
        s.push_str(", forte pluie");
    } else if m.pluie_mmh() >= 0.1 {
        s.push_str(", pluie");
    }
    let v = m.visibilite();
    if v < 1000.0 {
        s.push_str(", brouillard");
    } else if v < 5000.0 {
        s.push_str(", brume");
    }
    let [u, w] = m.vent_ms();
    let f = u.hypot(w);
    if f < 1.0 {
        s.push_str(", vent calme");
    } else {
        s.push_str(&format!(", vent {f:.0} m/s {}", provenance([u, w])));
        if m.rafales_ms() >= f + 5.0 {
            s.push_str(&format!(" (rafales {:.0})", m.rafales_ms()));
        }
    }
    if m.vagues_m() >= VAGUES_DITES {
        s.push_str(&format!(", vagues {} m", crate::nombres::nombre(m.vagues_m())));
    }
    s
}

/// Distance (m) à laquelle les zombies voient à découvert en `g`, quand la nuit ou le temps la
/// réduit (A-11) ; `None` : ils voient comme en plein jour.
pub fn vue_des_zombies(heure_ms: i64, g: Geo, m: &MeteoLocale, zombies: &[TypeZombie]) -> Option<f32> {
    let la = Conditions::new(heure_ms, g, m);
    let vue =
        |de: Conditions| zombies.iter().map(|z| de.distance(z.portee_vue, Some(z.vue_de_nuit))).fold(0.0f32, f32::max);
    let (la, jour) = (vue(la), vue(Conditions::PLEIN_JOUR));
    (la < jour).then_some(la)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BREST: Geo = Geo { lat: 48.39, lon: -4.49 };

    fn ms(an: i64, mois: i64, jour: i64, h: i64, mn: i64) -> i64 {
        (jours(an, mois, jour) * 1440 + h * 60 + mn) * 60_000
    }

    #[test]
    fn dates() {
        assert_eq!(ms(1970, 1, 1, 0, 0), 0);
        assert_eq!(ms(2026, 11, 30, 12, 0), 1_796_040_000_000);
        assert_eq!(civil(jours(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(civil(jours(2026, 13, 1)), (2027, 1, 1));
    }

    #[test]
    fn heure_legale() {
        // Hiver : UTC+1 ; été : UTC+2 ; bascules du 29 mars et du 25 octobre 2026 à 1 h UTC.
        assert_eq!(heure_locale(0, ms(2026, 11, 30, 12, 5)), "13 h 05");
        assert_eq!(heure_locale(0, ms(2026, 6, 21, 12, 0)), "14 h 00");
        assert_eq!(heure_locale(0, ms(2026, 3, 29, 0, 59)), "1 h 59");
        assert_eq!(heure_locale(0, ms(2026, 3, 29, 1, 0)), "3 h 00");
        assert_eq!(heure_locale(0, ms(2026, 10, 25, 0, 59)), "2 h 59");
        assert_eq!(heure_locale(0, ms(2026, 10, 25, 1, 0)), "2 h 00");
        assert_eq!(heure_locale(1, ms(2026, 11, 30, 2, 0)), "22 h 00");
        assert_eq!(heure_locale(3, ms(2026, 11, 30, 22, 30)), "2 h 30");
    }

    #[test]
    fn jours_de_l_annee() {
        assert_eq!(jour_de_l_annee(ms(2030, 1, 1, 0, 0)), 0.0);
        assert_eq!(jour_de_l_annee(ms(2030, 11, 15, 12, 0)), 318.5);
        assert_eq!(jour_de_l_annee(ms(2028, 12, 31, 0, 0)), 365.0, "bissextile");
    }

    #[test]
    fn jour_et_nuit() {
        let calme = MeteoLocale::CALME;
        // Brest, 21 juin à midi solaire (12 h 18 UTC) : grand jour, soleil haut et au sud.
        let midi = eclairage(ms(2026, 6, 21, 12, 18), 0, BREST, &calme);
        assert_eq!(midi.jour, 1.0);
        assert!(midi.lux > 9000.0 && midi.soleil[2] > 0.9, "{midi:?}");
        assert!(midi.soleil[1] < 0.0, "sud : y négatif");
        assert_eq!(midi.lumiere, midi.soleil);
        // Minuit en hiver : nuit, ambiante faible, ciel sombre.
        let nuit = eclairage(ms(2026, 12, 21, 23, 0), 0, BREST, &calme);
        assert_eq!(nuit.jour, 0.0);
        assert!(nuit.ambiante < AMBIANTE_JOUR * 0.5 && nuit.zenith[2] < 0.03 && nuit.lux <= LUX_LUNE, "{nuit:?}");
        // Nuit lisible : une lumière vient d'assez haut, même lune couchée ; la carte s'assombrit.
        assert!(nuit.lux > 100.0 && nuit.lumiere[2] >= 0.59, "{nuit:?}");
        assert!(nuit.teinte_sol.iter().all(|&t| t < 0.5) && nuit.teinte_sol[2] > nuit.teinte_sol[0], "{nuit:?}");
        assert!(midi.teinte_sol.iter().all(|&t| t > 0.95), "{midi:?}");
        // Coucher : lumière orangée, rasante.
        let soir = eclairage(ms(2026, 6, 21, 20, 0), 0, BREST, &calme);
        assert!(soir.couleur[2] < 0.6 && soir.soleil[2] < 0.15, "{soir:?}");
    }

    #[test]
    fn meteo_sur_l_eclairage() {
        let midi = ms(2026, 6, 21, 12, 18);
        let clair = eclairage(midi, 0, BREST, &MeteoLocale::CALME);
        let couvert = eclairage(midi, 0, BREST, &MeteoLocale { nuages: 100, pluie: 50, ..MeteoLocale::CALME });
        assert!(couvert.lux < clair.lux * 0.3);
        assert!(couvert.nuages == 1.0 && couvert.zenith[2] < clair.zenith[2]);
        let brouillard = eclairage(midi, 0, BREST, &MeteoLocale { humidite: 100, ..MeteoLocale::CALME });
        assert!(brouillard.visibilite < 300.0);
    }

    #[test]
    fn brouillard_au_dela_du_point_vise() {
        // Brouillard de 200 m, caméra à 900 m du point visé : il commence avant lui.
        let (d, f) = brouillard(200.0, 900.0, 14_000.0);
        assert!(d > 600.0 && d < 900.0 && f - d == 200.0, "{d} {f}");
        // Temps clair : jusqu'à la fin du rendu, pas au-delà.
        let (d, f) = brouillard(30_000.0, 900.0, 14_000.0);
        assert!(d < 900.0 && f == 12_600.0, "{d} {f}");
        // De très haut : le début reste avant la fin.
        let (d, f) = brouillard(200.0, 8000.0, 14_000.0);
        assert!(d < f && f <= 12_600.0, "{d} {f}");
    }

    #[test]
    fn repere_tourne() {
        // Lambert-93 : à Brest, loin du méridien central (3° E), le vrai nord s'écarte d'environ 5° de celui de la grille.
        let (est, nord) = repere(0, BREST);
        assert!(nord[0].abs() > 0.05 && nord[1] > 0.99, "{nord:?}");
        assert!((est[0] * nord[0] + est[1] * nord[1]).abs() < 1e-6);
        assert_eq!(vers_monde([0.0, 0.0, 1.0], est, nord), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn resumes() {
        assert_eq!(provenance([5.0, 0.0]), "de l'ouest");
        assert_eq!(provenance([0.0, -3.0]), "du nord");
        assert_eq!(provenance([-2.0, -2.0]), "du nord-est");
        assert_eq!(resume(&MeteoLocale::CALME), "14 °C, peu nuageux, vent 1 m/s du sud-ouest");
        let m = MeteoLocale { vent: [-18, 0], rafales: 40, nuages: 100, pluie: 12, humidite: 95, ..MeteoLocale::CALME };
        assert_eq!(resume(&m), "14 °C, couvert, pluie, brume, vent 9 m/s de l'est (rafales 20)");
        // Ce qui retient les aéronefs et les engins de débarquement.
        let m = MeteoLocale { plafond: 15, vagues: 25, ..MeteoLocale::CALME };
        assert_eq!(resume(&m), "14 °C, peu nuageux, plafond 300 m, vent 1 m/s du sud-ouest, vagues 2,5 m");
        let m = MeteoLocale { plafond: 100, vagues: 3, ..MeteoLocale::CALME };
        assert_eq!(resume(&m), resume(&MeteoLocale::CALME), "ni l'un ni l'autre ne gênent");
        let m = MeteoLocale { nuages: 100, pluie: 90, ..MeteoLocale::CALME };
        assert_eq!(resume(&m), "14 °C, couvert, orage, vent 1 m/s du sud-ouest");
    }

    #[test]
    fn orages_et_eclairs() {
        let force = |pluie, temperature| orage(&MeteoLocale { pluie, temperature, ..MeteoLocale::CALME });
        assert_eq!([force(0, 20), force(69, 20), force(150, 3)], [None; 3], "ni averse ordinaire ni pluie d'hiver");
        assert_eq!((force(70, 20), force(250, 20)), (Some(0.0), Some(1.0)));
        // De nuit, l'éclair montre le paysage ; de jour, il se voit à peine. Rien n'y a d'ombre.
        let e = |h| eclairage(ms(2026, 6, 21, h, 0), 0, BREST, &MeteoLocale::CALME);
        for (avant, gain) in [(e(0), 3.0), (e(12), 1.5)] {
            let eclair = avant.sous_un_eclair(1.0);
            assert!(eclair.ambiante > gain * avant.ambiante && eclair.zenith[2] > avant.zenith[2] + 0.5, "{eclair:?}");
            assert!(eclair.teinte_sol.iter().zip(avant.teinte_sol).all(|(a, b)| (b..=1.0).contains(a)), "{eclair:?}");
            assert_eq!((eclair.lux, eclair.lumiere, eclair.jour), (avant.lux, avant.lumiere, avant.jour));
            assert_eq!(avant.sous_un_eclair(0.0), avant);
        }
    }

    #[test]
    fn les_zombies_voient_moins_la_nuit_et_dans_le_brouillard() {
        let zombie = TypeZombie {
            id: "ordinaire".into(),
            vitesse_errance: 0.5,
            vitesse_course: 3.0,
            ecart_vitesse: 0.18,
            ecart_direction: 0.35,
            facteur_eau: 0.4,
            periode_cap: 80,
            cos_demi_cone: 0.5,
            portee_vue: 800.0,
            portee_vue_ville: 400.0,
            bati_ville: 0.2,
            vue_de_nuit: beta1_common::catalogue::VueDeNuit { noire: 50.0, pleine_lune: 150.0 },
            rayon_odorat: 10.0,
            perception_errance: 20,
            perception_chasse: 5,
            memoire_proie: 1200,
            rayon_relais: 2.5,
            fraicheur_alerte: 60,
            rayon_fumee: 2500.0,
            vent_fumee: 12.0,
            migration: 0.02,
            duree_attirance: 600,
            rayon_contact: 1.0,
            delai_zombification: 200,
            duree_brulure: 600,
            souffle_letal: 50.0,
            morsure_interieur: 0.2,
            coups: 1.0,
            entassement: 16.0,
            escalade: 0.25,
        };
        let vue = |h, m| vue_des_zombies(ms(2026, 6, 21, h, 0), BREST, &m, std::slice::from_ref(&zombie));
        assert_eq!(vue(12, MeteoLocale::CALME), None, "plein jour");
        assert_eq!(vue(0, MeteoLocale { nuages: 100, ..MeteoLocale::CALME }), Some(50.0), "nuit noire");
        let brouillard = vue(12, MeteoLocale { humidite: 100, ..MeteoLocale::CALME });
        assert!(brouillard.is_some_and(|d| (150.0..250.0).contains(&d)), "{brouillard:?}");
    }

    #[test]
    fn date_courte() {
        // 2026-12-01 13:32 UTC : mardi, 14 h 32 à Paris.
        let ms = (jours(2026, 12, 1) * 86_400 + 13 * 3600 + 32 * 60) * 1000;
        assert_eq!(date_locale(0, ms), "mar. 1 déc.");
        assert_eq!(heure_locale(0, ms), "14 h 32");
        // Minuit passé à Paris, pas encore en UTC.
        let soir = (jours(2026, 12, 1) * 86_400 + 23 * 3600 + 30 * 60) * 1000;
        assert_eq!(date_locale(0, soir), "mer. 2 déc.");
    }

    #[test]
    fn heure_imposee() {
        // Brest en hiver (UTC+1) et en été (UTC+2) : midi légal, le même jour.
        for t in [ms(2030, 12, 3, 22, 40), ms(2030, 7, 14, 3, 5)] {
            let midi = a_l_heure(0, t, 12.0);
            assert_eq!(heure_locale(0, midi), "12 h 00");
            assert_eq!(date_locale(0, midi), date_locale(0, t));
            assert!((heure_du_jour(0, midi) - 12.0).abs() < 1e-4);
        }
        // La Réunion (UTC+4) : 18 h 30 légales.
        let t = ms(2030, 12, 3, 22, 40);
        assert_eq!(heure_locale(3, a_l_heure(3, t, 18.5)), "18 h 30");
        assert!((heure_du_jour(0, ms(2030, 12, 3, 13, 15)) - 14.25).abs() < 1e-4);
    }
}
