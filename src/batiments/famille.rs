//! Famille d'un bâtiment (B-02) : ce que la BD TOPO en dit (usage, nature, niveaux, matériaux,
//! mitoyens) et le style régional choisissent un modèle ; ici, ce que tous partagent : le choix, les
//! matières, le toit (le même de près et de loin), les murs percés de leurs baies.

use beta1_common::affichage::{HABITATS, Style};
use beta1_common::tile::sections::Building;

use super::corps::{Corps, Cote, PARTI, Parti, Sens};
use super::lieux;
use super::matiere::{Fini, Mat, fini};
use super::ouvertures::{Etat, Fen, Ouv, Pan, etat, hauteur, marches, pan, socle, travees};
use super::toits::{Aile, Plan, Rect, Toiture};
use super::trousse::{P2, Trousse, aretes};
use super::vocation::Vocation;
use super::{AGRICOLE, ANNEXE, COMMERCE, INDUSTRIEL, SPORTIF, facade, teinte, varier};
use crate::nombres::hacher;

/// Modèle d'un bâtiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Famille {
    /// Habitat, rang dans [`HABITATS`].
    Habitat(u8),
    /// Supermarché, magasin.
    Commerce,
    /// Usine, atelier, entrepôt.
    Industriel,
    /// Bâtiment d'élevage, grange.
    Agricole,
    /// Gymnase, piscine.
    Sportif,
    /// Garage, remise.
    Annexe,
    /// Hangar ouvert.
    Legere,
    /// Serre.
    Serre,
    /// Silo.
    Silo,
    /// Tribune de stade.
    Tribune,
    /// Mairie.
    Mairie,
    /// Autre lieu à occuper : gare, port, hôpital, base…
    Lieu(Vocation),
    /// Église.
    Eglise,
    /// Chapelle.
    Chapelle,
    /// Monument aux morts, calvaire.
    Monument,
    /// Château.
    Chateau,
    /// Tour, donjon.
    Tour,
    /// Moulin à vent.
    Moulin,
    /// Fort, blockhaus.
    Fort,
    /// Arc de triomphe.
    Arc,
    /// Arène, théâtre antique.
    Arene,
    /// Phare.
    Phare,
}

// Rangs de `HABITATS`.
pub(super) const PIERRE: u8 = 0;
pub(super) const RANGEE: u8 = 1;
pub(super) const RAPPORT: u8 = 2;
pub(super) const MEULIERE: u8 = 3;
pub(super) const PAVILLON: u8 = 4;
pub(super) const MAS: u8 = 5;
pub(super) const COLOMBAGES: u8 = 6;
pub(super) const TOULOUSAINE: u8 = 7;
pub(super) const CHALET: u8 = 8;
pub(super) const CREOLE: u8 = 9;
pub(super) const ATLANTIQUE: u8 = 10;
const _: () = assert!(HABITATS.len() == ATLANTIQUE as usize + 2);

/// Emprise (m²) à partir de laquelle une construction légère agricole est une étable, et non un abri.
const ETABLE: f32 = 200.0;

/// Nature « Industriel, agricole ou commercial ».
const ACTIVITE: u8 = 1;

/// Natures remarquables, dans l'ordre de `codes::BUILDING_NATURES` à partir de l'église.
const NATURES: [Famille; 13] = [
    Famille::Eglise,
    Famille::Chapelle,
    Famille::Monument,
    Famille::Serre,
    Famille::Silo,
    Famille::Chateau,
    Famille::Tour,
    Famille::Tribune,
    Famille::Moulin,
    Famille::Fort,
    Famille::Arc,
    Famille::Arene,
    Famille::Phare,
];

impl Famille {
    /// Famille d'un bâtiment ; `plat` : la BD TOPO lui donne un toit-terrasse ; `vocation` : le lieu à occuper qu'il
    /// sert, dont il a le modèle quoi qu'en dise la BD TOPO.
    pub fn new(b: &Building, c: &Corps<'_>, plat: bool, vocation: Option<Vocation>) -> Famille {
        if let Some(f) = Famille::de_nature(b.nature) {
            return f;
        }
        let mairie = vocation == Some(Vocation::Mairie);
        if let Some(v) = vocation.filter(|_| !mairie) {
            return Famille::Lieu(v);
        }
        let s = c.surface();
        if b.light && !(b.usage1 == AGRICOLE && s >= ETABLE) {
            return Famille::Legere;
        }
        // Une mairie récente, de béton ou à terrasse, est un hôtel de ville sans fronton.
        if mairie {
            let recente = plat || matches!(c.materiaux.0, 3 | 5);
            return if recente { Famille::Lieu(Vocation::Mairie) } else { Famille::Mairie };
        }
        match b.usage1 {
            ANNEXE => Famille::Annexe,
            SPORTIF if s > 150.0 => Famille::Sportif,
            AGRICOLE => Famille::Agricole,
            INDUSTRIEL => Famille::Industriel,
            COMMERCE if s > 450.0 && c.h < 11.0 && c.niveaux <= 2 => Famille::Commerce,
            _ if b.nature == ACTIVITE && s > 250.0 => Famille::Industriel,
            _ if s < 24.0 && c.h < 3.6 => Famille::Annexe,
            _ => Famille::Habitat(habitat(c, plat)),
        }
    }

    /// Le lieu à occuper dont elle est le modèle.
    pub fn vocation(self) -> Option<Vocation> {
        match self {
            Famille::Mairie => Some(Vocation::Mairie),
            Famille::Lieu(v) => Some(v),
            _ => None,
        }
    }

    /// Famille que donne la seule nature, pour celles qui sont remarquables.
    pub fn de_nature(nature: u8) -> Option<Famille> {
        usize::from(nature).checked_sub(2).and_then(|k| NATURES.get(k)).copied()
    }

    /// Son nom, et le bâtiment type de l'encyclopédie ([`crate::exemples`]) qui lui ressemble le plus.
    pub fn fiche(self) -> (&'static str, &'static str) {
        match self {
            Famille::Habitat(RAPPORT) => ("Immeuble", "immeuble"),
            Famille::Habitat(k) if k > ATLANTIQUE => ("Barre d'immeubles", "barre"),
            Famille::Habitat(RANGEE) => ("Maison de ville", "maison-du-nord"),
            Famille::Habitat(MAS | TOULOUSAINE) => ("Maison du Midi", "maison-provencale"),
            Famille::Habitat(COLOMBAGES) => ("Maison à colombages", "maison-alsacienne"),
            Famille::Habitat(CHALET) => ("Chalet", "chalet"),
            Famille::Habitat(CREOLE) => ("Case créole", "case-creole"),
            Famille::Habitat(PIERRE) => ("Maison de pierre", "maison-bretonne"),
            Famille::Habitat(ATLANTIQUE) => ("Maison", "maison-bretonne"),
            Famille::Habitat(_) => ("Pavillon", "pavillon"),
            Famille::Commerce => ("Commerce", "supermarche"),
            Famille::Industriel => ("Usine ou entrepôt", "usine"),
            Famille::Agricole => ("Bâtiment agricole", "ferme"),
            Famille::Sportif => ("Équipement sportif", "gymnase"),
            Famille::Annexe => ("Garage ou remise", "pavillon"),
            Famille::Legere => ("Hangar ouvert", "ferme"),
            Famille::Serre => ("Serre", "serre"),
            Famille::Silo => ("Silo", "silo"),
            Famille::Tribune => ("Tribune", "gymnase"),
            Famille::Mairie => ("Mairie", "mairie"),
            Famille::Lieu(v) => v.fiche(),
            Famille::Eglise => ("Église", "eglise"),
            Famille::Chapelle => ("Chapelle", "chapelle"),
            Famille::Monument => ("Monument", "arc-de-triomphe"),
            Famille::Chateau => ("Château", "chateau"),
            Famille::Tour => ("Tour", "chateau"),
            Famille::Moulin => ("Moulin à vent", "moulin"),
            Famille::Fort => ("Fort", "fort"),
            Famille::Arc => ("Arc de triomphe", "arc-de-triomphe"),
            Famille::Arene => ("Arènes", "arc-de-triomphe"),
            Famille::Phare => ("Phare", "phare"),
        }
    }

    /// Bâtiment d'activité, bâti autrement que les maisons d'à côté.
    pub fn activite(self) -> bool {
        matches!(self, Famille::Commerce | Famille::Industriel | Famille::Agricole | Famille::Sportif | Famille::Legere)
    }

    /// Bâtiment rare et haut, montré en détail de plus loin.
    pub fn remarquable(self) -> bool {
        matches!(
            self,
            Famille::Eglise
                | Famille::Chapelle
                | Famille::Chateau
                | Famille::Tour
                | Famille::Moulin
                | Famille::Arc
                | Famille::Arene
                | Famille::Phare
        )
    }
}

/// Habitat selon le gabarit, l'âge que trahissent les matériaux, et le style régional.
fn habitat(c: &Corps<'_>, plat: bool) -> u8 {
    let h = c.style.habitat;
    let recent = matches!(c.materiaux.0, 3 | 5);
    if c.niveaux >= 4 {
        return if plat || recent { h.ensemble } else { h.immeuble };
    }
    if plat && c.niveaux >= 3 {
        return h.ensemble;
    }
    if recent {
        return h.recente;
    }
    let mitoyens = c.cotes().iter().filter(|k| !k.long() && !k.libre()).count();
    if mitoyens > 0 && c.facade().is_some_and(|f| f.l < 9.0) {
        return h.ville;
    }
    h.ancienne
}

/// Bâtiment d'élevage à claire-voie, et non grange de maçonnerie : grand, et d'autre chose que de
/// pierre ou de brique s'il est bas.
pub fn elevage(b: &Corps<'_>, mur: Mat) -> bool {
    b.surface() >= 90.0 && (b.h >= 7.0 || !matches!(mur, Mat::Granite | Mat::Moellon | Mat::Brique))
}

/// Matières et teintes d'un bâtiment, les mêmes de près et de loin.
#[derive(Debug, Clone, Copy)]
pub struct Teintes {
    /// Murs.
    pub mur: Fini,
    /// Toit.
    pub toit: Fini,
    /// Volets et portes de bois.
    pub volet: Fini,
    /// Teinte des portes.
    pub porte: u32,
}

impl Teintes {
    /// Murs et toit d'une famille au gros œuvre partout le même.
    fn propres(f: Famille) -> Option<[Fini; 2]> {
        Some(match f {
            Famille::Silo => [fini(Mat::Tole, 0xb0b4b4), fini(Mat::Tole, 0xa8acac)],
            Famille::Serre => [fini(Mat::Verre, VERRE); 2],
            Famille::Phare => [taille(0xdedcd4), uni(0xa83c34)],
            Famille::Moulin => [fini(Mat::Enduit, 0xdcd6c8), fini(Mat::Ardoise, 0x77695a)],
            Famille::Lieu(v) => lieux::teintes(v),
            _ => return None,
        })
    }

    /// Teintes d'un bâtiment de famille `f` aux couleurs de son style.
    pub fn new(f: Famille, c: &Corps<'_>) -> Teintes {
        if let Some([mur, toit]) = Teintes::propres(f) {
            return Teintes { mur, toit, volet: uni(0x5a6a70), porte: 0x5a6a70 };
        }
        let (s, g) = (c.style, c.graine);
        let (mur, toit) = c.materiaux;
        // Toit de tôle, faute de mieux : celle des toits de métal du pays.
        let tole =
            matches!(f, Famille::Agricole | Famille::Annexe | Famille::Legere | Famille::Industriel | Famille::Sportif);
        let toit = if tole && toit == 0 { 3 } else { toit };
        // « Bois » : la charpente d'un colombage, dont le mur est l'enduit ; les planches peintes
        // des îles, à la couleur du pays.
        let peint = matches!(f, Famille::Habitat(COLOMBAGES | CREOLE | ATLANTIQUE)) && mur == 6;
        let mur = if peint { 0 } else { mur };
        let tm = teinte(&s.murs[usize::from(mur).min(s.murs.len() - 1)], g, 5);
        let tt = teinte(&s.toits[usize::from(toit).min(s.toits.len() - 1)], g, 9);
        let couleur = |t, k| {
            let [r, v, b, _] = varier(t, g, k);
            [r, v, b]
        };
        let ecart = |t: [u8; 3]| i32::from(t[0]) - i32::from(t[2]);
        let pierre = if ecart(tm) < 22 { Mat::Granite } else { Mat::Moellon };
        let mur = match (f, mur) {
            (_, 4) => Mat::Brique,
            (Famille::Habitat(_), 6) => Mat::Bardage,
            (Famille::Agricole | Famille::Legere | Famille::Annexe, 6) => Mat::Planches,
            (Famille::Habitat(PIERRE), 0..=2) => pierre,
            (Famille::Habitat(RANGEE), 0) => Mat::Brique,
            (Famille::Habitat(RAPPORT), 0..=2) => Mat::Taille,
            (Famille::Habitat(MEULIERE), 0..=2) => Mat::Meuliere,
            (Famille::Habitat(ATLANTIQUE | CREOLE), 0) => Mat::Bardage,
            (Famille::Habitat(k), 3) if k > ATLANTIQUE => Mat::BetonLisse,
            // Une maison enduite sur quatre n'a pas été ravalée depuis longtemps.
            (Famille::Habitat(_), _) if hacher(g ^ 23).is_multiple_of(4) => Mat::EnduitUse,
            (Famille::Habitat(_), _) => Mat::Enduit,
            (Famille::Mairie | Famille::Chateau, 0..=2) => Mat::Taille,
            (Famille::Eglise | Famille::Chapelle | Famille::Tour, _) => pierre,
            (Famille::Commerce, _) => Mat::Bac,
            (Famille::Industriel, 1 | 2) => pierre,
            (Famille::Industriel, _) => Mat::Bac,
            (Famille::Sportif, _) => Mat::BetonLisse,
            (Famille::Agricole, 0) => Mat::Parpaing,
            (Famille::Agricole, 1 | 2) => pierre,
            // Un garage de la couleur de la brique est en brique.
            (Famille::Annexe, 0) if ecart(tm) > 60 => Mat::Brique,
            (Famille::Annexe, 0) => Mat::Parpaing,
            (_, 3 | 5) => Mat::Enduit,
            _ => pierre,
        };
        let tuile = match f {
            Famille::Habitat(MAS | TOULOUSAINE) => Mat::Canal,
            Famille::Habitat(COLOMBAGES) | Famille::Chateau | Famille::Eglise => Mat::Plate,
            _ if s.habitat.ancienne == MAS => Mat::Canal,
            _ => Mat::Mecanique,
        };
        let metal = match f {
            Famille::Habitat(CREOLE) | Famille::Agricole | Famille::Annexe => Mat::Tole,
            Famille::Legere => Mat::ToleRouille,
            Famille::Habitat(CHALET) | Famille::Industriel | Famille::Sportif => Mat::Bac,
            _ => Mat::Zinc,
        };
        let toit = match toit {
            1 => tuile,
            2 => Mat::Ardoise,
            3 => metal,
            4 => Mat::Gravier,
            _ if metal != Mat::Zinc => metal,
            _ if ecart(tt) > 30 => tuile,
            _ => Mat::Ardoise,
        };
        let volets = &s.facade.volets;
        let volet = volets.get(facade::volets(g, volets.len())).copied().unwrap_or([128; 3]);
        let mur = match f {
            // Un magasin a le bardage de son enseigne, pas la teinte du pays.
            Famille::Commerce => fini(mur, 0xc9c8c2),
            Famille::Agricole if elevage(c, mur) => bois(0x8a7458),
            _ => Fini { mat: mur, c: couleur(tm, 1) },
        };
        Teintes {
            mur,
            toit: if toit == Mat::ToleRouille { fini(toit, 0x7c5342) } else { Fini { mat: toit, c: couleur(tt, 2) } },
            volet: Fini { mat: Mat::PlanchesPeintes, c: couleur(volet, 12) },
            porte: u32::from_be_bytes([0, volet[0], volet[1], volet[2]]),
        }
    }
}

/// Parti du toit d'une famille.
fn parti(f: Famille, c: &Corps<'_>) -> Parti {
    let base = PARTI;
    let croupe = |f: f32, l: f32| Some([f, l]);
    match f {
        Famille::Habitat(PIERRE) => Parti { pente: 0.85, bornes: [0.5, 1.6], deb: 0.22, debp: 0.05, ..base },
        Famille::Habitat(RANGEE) => Parti { pente: 0.8, deb: 0.28, debp: 0.0, sens: Sens::Facade, ..base },
        Famille::Habitat(RAPPORT) => Parti { pente: 0.4, deb: 0.12, debp: 0.0, sens: Sens::Facade, ..base },
        Famille::Habitat(MEULIERE) => {
            Parti { pente: 0.8, bornes: [0.5, 1.4], croupe: croupe(0.55, 0.3), deb: 0.5, debp: 0.42, ..base }
        }
        Famille::Habitat(PAVILLON) => Parti { pente: 0.6, deb: 0.5, debp: 0.3, ..base },
        Famille::Habitat(MAS) => Parti { pente: 0.33, bornes: [0.2, 0.6], deb: 0.42, debp: 0.12, ..base },
        Famille::Habitat(COLOMBAGES) => {
            Parti { pente: 1.15, bornes: [0.8, 1.7], croupe: croupe(0.62, 0.3), deb: 0.5, debp: 0.35, ..base }
        }
        Famille::Habitat(TOULOUSAINE) => {
            Parti { pente: 0.33, bornes: [0.2, 0.55], deb: 0.7, debp: 0.0, sens: Sens::Facade, ..base }
        }
        Famille::Habitat(CHALET) => {
            Parti { pente: 0.48, bornes: [0.35, 0.7], deb: 1.0, debp: 1.25, sens: Sens::Pignon, ..base }
        }
        Famille::Habitat(CREOLE) => {
            Parti { pente: 0.6, bornes: [0.35, 0.9], croupe: croupe(0.0, 0.75), deb: 0.42, debp: 0.42, ..base }
        }
        Famille::Habitat(ATLANTIQUE) => Parti { pente: 0.7, deb: 0.3, debp: 0.25, ..base },
        Famille::Mairie | Famille::Lieu(Vocation::Gare) => {
            Parti { pente: 0.75, bornes: [0.5, 1.3], croupe: croupe(0.0, 0.85), deb: 0.45, ..base }
        }
        Famille::Lieu(_) => Parti { pente: 0.22, bornes: [0.1, 0.8], deb: 0.3, ..base },
        Famille::Commerce | Famille::Sportif => Parti { pente: 0.14, bornes: [0.08, 0.4], deb: 0.35, ..base },
        Famille::Industriel => Parti { pente: 0.22, bornes: [0.1, 0.8], deb: 0.3, ..base },
        Famille::Agricole => Parti { pente: 0.36, bornes: [0.2, 0.9], deb: 0.6, debp: 0.45, ..base },
        Famille::Legere => Parti { pente: 0.4, bornes: [0.2, 0.8], deb: 0.5, debp: 0.4, ..base },
        Famille::Annexe => Parti { pente: 0.45, deb: 0.25, debp: 0.18, ..base },
        Famille::Eglise => Parti { pente: 1.0, bornes: [0.7, 1.7], deb: 0.25, debp: 0.0, ..base },
        Famille::Chapelle => Parti { pente: 1.1, bornes: [0.7, 1.7], deb: 0.22, debp: 0.0, ..base },
        Famille::Chateau => {
            Parti { pente: 1.3, bornes: [0.9, 1.9], croupe: croupe(0.0, 0.7), deb: 0.28, debp: 0.28, ..base }
        }
        _ if c.materiaux.1 == 2 => Parti { pente: 0.9, ..base },
        _ => base,
    }
}

/// Profondeur (m) au-delà de laquelle une gare est moderne, sous une terrasse : ses combles feraient une montagne.
const COMBLES_MAX: f32 = 18.0;

/// Toit d'un bâtiment, le même de près et de loin ; `plat` : toit-terrasse.
pub fn toiture(f: Famille, c: &Corps<'_>, plat: bool) -> Toiture {
    let h = c.h;
    match f {
        Famille::Fort | Famille::Arc | Famille::Arene | Famille::Tribune | Famille::Monument | Famille::Commerce => {
            return Toiture::plate(h);
        }
        // Donjon sans toit connu : une terrasse crénelée.
        Famille::Tour if plat || c.dz.is_none_or(|d| d < 1.5) => return Toiture::plate(h),
        Famille::Tour | Famille::Silo => return cone(c, h, if f == Famille::Silo { 0.5 } else { 1.35 }),
        Famille::Moulin => return cone(c, h * 0.72, 0.9),
        Famille::Phare => return Toiture::plate(h),
        Famille::Serre => return chapelles(c),
        Famille::Annexe if !plat && (c.surface() < 34.0 || c.dz.is_none_or(|d| d < 0.9)) => {
            return appentis(c);
        }
        Famille::Lieu(Vocation::Gare) if c.largeur().min(c.profondeur()) <= COMBLES_MAX => {}
        Famille::Industriel | Famille::Lieu(Vocation::Armement) if !plat => {
            if let Some(t) = sheds(c) {
                return t;
            }
        }
        Famille::Lieu(_) => return Toiture::plate(h),
        _ => {}
    }
    let terrasse = plat && !matches!(f, Famille::Agricole | Famille::Legere | Famille::Eglise | Famille::Chapelle);
    if terrasse || f == Famille::Habitat(ATLANTIQUE + 1) {
        return Toiture::plate(h);
    }
    let p = parti(f, c);
    if f == Famille::Habitat(RAPPORT)
        && let Some(t) = mansarde(c, &p)
    {
        return t;
    }
    c.toiture(h, &p)
}

/// Comble mansardé du corps sur rue, couverture basse derrière.
fn mansarde(c: &Corps<'_>, p: &Parti) -> Option<Toiture> {
    if c.niveaux < 4 {
        return None;
    }
    let mut t = c.toiture(c.h, p);
    let r = *c.rectangles().first()?;
    let [w, l] = [r[1][1] - r[1][0], r[0][1] - r[0][0]];
    if w < 7.0 || l < 5.0 {
        return None;
    }
    let deb = t.ailes.first().map(|_| [0.12, 0.0, 0.12, 0.0])?;
    let brisis = 3.0f32.min(w * 0.36);
    t.ailes[0] = Aile::mansarde(Rect::droit(r[0], r[1]), c.h, [brisis, 1.0, brisis + 0.95], [false; 2], deb);
    // Les autres corps restent sous le brisis.
    for a in &mut t.ailes[1..] {
        let k = ((brisis * 0.6) / (a.zr - a.z0).max(0.1)).min(1.0);
        for q in &mut a.plans {
            // Pente réduite autour de l'égout : le plan garde son altitude à `z0`.
            *q = Plan { g: [q.g[0] * k, q.g[1] * k], c: a.z0 + (q.c - a.z0) * k, raide: false };
        }
        a.zr = a.z0 + (a.zr - a.z0) * k;
    }
    Some(t)
}

/// Pans de tous côtés, jusqu'à un point : tours, silos, moulins.
fn cone(c: &Corps<'_>, z: f32, pente: f32) -> Toiture {
    let convexe = c.p.len() >= 5
        && aretes(&c.p)
            .zip(aretes(&c.p).skip(1))
            .all(|((a, b), (_, d))| (b[0] - a[0]) * (d[1] - b[1]) - (b[1] - a[1]) * (d[0] - b[0]) > -1e-3);
    if !convexe {
        let p = Parti { pente, bornes: [pente * 0.6, pente * 1.4], croupe: Some([0.0, 0.98]), ..PARTI };
        return c.toiture(z, &p);
    }
    let r = c.largeur().min(c.profondeur()) / 2.0;
    let egouts: Vec<usize> = (0..c.p.len()).collect();
    // `convexe` rapporte la hauteur à la demi-profondeur que donne l'aire.
    let base = aretes(&c.p).map(|(a, b)| super::trousse::dist(a, b)).fold(0.1, f32::max);
    let w = c.surface() / base / 2.0;
    let dz = (pente * r).min(c.dz.unwrap_or(f32::MAX).max(pente * r * 0.6)) * w / r;
    let deb = vec![0.25; c.p.len()];
    Toiture { ailes: vec![Aile::convexe(&c.p, &egouts, z, dz, &deb)], decoupe: Vec::new(), z0: z }
}

/// Un seul pan, qui monte de la façade vers l'arrière.
fn appentis(c: &Corps<'_>) -> Toiture {
    let r = c.rectangles();
    let [q] = r[..] else {
        return c.toiture(c.h, &PARTI);
    };
    let (w, l) = (q[1][1] - q[1][0], q[0][1] - q[0][0]);
    let rect = Rect::droit(q[0], q[1]).tourne();
    let pente = c.dz.map_or(0.16, |d| (d / w).clamp(0.08, 0.4));
    let deb = [0.18, 0.12, 0.18, 0.3].map(|d| if l > 1.0 { d } else { 0.05 });
    Toiture { ailes: vec![Aile::appentis(rect, c.h, pente, deb)], decoupe: Vec::new(), z0: c.h }
}

/// Dents de scie des ateliers : pan de tuiles et verrière raide, une travée tous les 4 m environ.
fn sheds(c: &Corps<'_>) -> Option<Toiture> {
    let r = c.rectangles();
    let q = *r.first()?;
    let (l, w) = (q[0][1] - q[0][0], q[1][1] - q[1][0]);
    let faible = c.dz.is_none_or(|d| d < 0.14 * l.min(w));
    if !matches!(c.materiaux.0, 1 | 2 | 4) || l < 18.0 || w < 12.0 || !faible || r.len() > 4 {
        return None;
    }
    let mut ailes = Vec::new();
    for [x, y] in r {
        let n = ((x[1] - x[0]) / 4.6).round().max(1.0) as usize;
        let e = (x[1] - x[0]) / n as f32;
        let dz = (e * 0.55).min(2.6);
        for k in 0..n {
            let a = x[0] + e * k as f32;
            ailes.push(dent([a, a + e], y, c.h, dz, e * 0.17));
        }
    }
    Some(Toiture { ailes, decoupe: Vec::new(), z0: c.h })
}

/// Une travée : verrière raide sur `v` mètres, puis le long pan.
fn dent(x: P2, y: P2, z: f32, dz: f32, v: f32) -> Aile {
    let r = Rect::droit(x, y).tourne();
    let raide = Plan { raide: true, ..Plan::par([x[0], y[0]], z, [dz / v, 0.0]) };
    let long = Plan::par([x[1], y[0]], z, [-dz / (x[1] - x[0] - v), 0.0]);
    let murs = vec![[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]];
    let f = x[0] + v;
    Aile {
        dom: murs.clone(),
        murs: r.coins().to_vec(),
        plans: vec![raide, long],
        faite: Some([[f, y[0]], [f, y[1]]]),
        z0: z,
        zr: z + dz,
    }
}

/// Serre à chapelles accolées, larges de 6 à 9 m.
fn chapelles(c: &Corps<'_>) -> Toiture {
    let h = c.h.clamp(2.2, 4.5);
    let mut ailes = Vec::new();
    for [x, y] in c.rectangles() {
        let r = Rect::droit(x, y);
        let r = if r.l >= r.w { r } else { r.tourne() };
        let n = (r.w * 2.0 / 7.5).round().max(1.0) as usize;
        let w = r.w / n as f32;
        for k in 0..n {
            let v = -r.w + w * (2 * k + 1) as f32;
            ailes.push(Aile::pans(Rect { c: r.point(0.0, v), w, ..r }, h, w * 0.42, [None; 2], [0.0; 4]));
        }
    }
    if ailes.is_empty() {
        return c.toiture(h, &Parti { pente: 0.42, deb: 0.0, debp: 0.0, ..PARTI });
    }
    Toiture { ailes, decoupe: Vec::new(), z0: h }
}

/// Verre d'une serre, le jour.
pub const VERRE: u32 = 0x93a8a2;

/// Un bâtiment à dessiner : son corps, son toit, ses teintes.
pub struct Projet<'a> {
    /// Corps.
    pub b: &'a Corps<'a>,
    /// Toit.
    pub t: &'a Toiture,
    /// Teintes.
    pub p: Teintes,
    /// Commerce au rez-de-chaussée.
    pub boutique: bool,
}

/// Murs d'un bâtiment.
#[derive(Debug, Clone, Copy)]
pub struct Murs {
    /// Matière.
    pub fi: Fini,
    /// Bas.
    pub z0: f32,
    /// Haut, sinon le toit.
    pub haut: Option<f32>,
    /// Embrasures.
    pub tableau: Option<Fini>,
    /// Soubassement : haut, saillie, matière.
    pub socle: Option<(f32, f32, Fini)>,
}

impl Murs {
    /// Murs d'une matière, du fond au toit.
    pub fn new(b: &Corps<'_>, fi: Fini) -> Murs {
        Murs { fi, z0: b.fond, haut: None, tableau: None, socle: None }
    }

    /// Embrasures.
    pub fn tableau(self, fi: Fini) -> Murs {
        Murs { tableau: Some(fi), ..self }
    }

    /// Soubassement.
    pub fn socle(self, haut: f32, saillie: f32, fi: Fini) -> Murs {
        Murs { socle: Some((haut, saillie, fi)), ..self }
    }
}

/// Garde les ouvertures qui tiennent dans le mur, au-dessus du mitoyen, sans se recouvrir : la
/// première donnée l'emporte.
fn tenir(ouvs: Vec<Ouv>, haut: &[P2], l: f32, aveugle: f32) -> Vec<Ouv> {
    let mut out: Vec<Ouv> = Vec::with_capacity(ouvs.len());
    for o in ouvs {
        let sous = |x: f32| hauteur(haut, x) - 0.04;
        let dedans = o.s0 > 0.06
            && o.s1 < l - 0.06
            && o.z1 > o.z0 + 0.1
            && o.z1 <= sous(o.centre())
            && o.z1 - o.fleche <= sous(o.s0).min(sous(o.s1));
        let vue = aveugle <= 0.0 || o.z0 > aveugle + 0.3;
        let libre =
            out.iter().all(|p| o.s0 > p.s1 + 0.04 || o.s1 < p.s0 - 0.04 || o.z0 > p.z1 + 0.04 || o.z1 < p.z0 - 0.04);
        if dedans && vue && libre {
            out.push(o);
        }
    }
    out
}

/// Murs de l'emprise : `baies` donne les ouvertures d'un côté, `deco` habille le côté percé, dans
/// son repère.
pub fn facades(
    m: &mut Trousse,
    q: &Projet<'_>,
    w: &Murs,
    baies: impl FnMut(&mut Trousse, &Cote) -> Vec<Ouv>,
    deco: impl FnMut(&mut Trousse, &Cote, &[Ouv]),
) {
    facades_de(m, q, w, |_| true, baies, deco);
    cours(m, q, w);
}

/// Murs nus des cours intérieures.
pub fn cours(m: &mut Trousse, q: &Projet<'_>, w: &Murs) {
    for t in &q.b.trous {
        let sens: Vec<P2> = t.iter().rev().copied().collect();
        for (a, b) in aretes(&sens) {
            let haut = w.haut.map_or_else(|| q.t.profil(a, b), |z| vec![[0.0, z], [super::trousse::dist(a, b), z]]);
            m.sur(a, b, |m, _| pan(m, &Pan::sous(haut, w.z0, w.fi), &[]));
        }
    }
}

/// [`facades`], pour les seuls côtés que `garde` retient.
pub fn facades_de(
    m: &mut Trousse,
    q: &Projet<'_>,
    w: &Murs,
    garde: impl Fn(&Cote) -> bool,
    mut baies: impl FnMut(&mut Trousse, &Cote) -> Vec<Ouv>,
    mut deco: impl FnMut(&mut Trousse, &Cote, &[Ouv]),
) {
    for c in q.b.cotes().into_iter().filter(garde) {
        let haut = w.haut.map_or_else(|| q.t.profil(c.a, c.b), |z| vec![[0.0, z], [c.l, z]]);
        let ouvs = if c.l > 0.9 { tenir(baies(m, &c), &haut, c.l, c.aveugle) } else { Vec::new() };
        m.sur(c.a, c.b, |m, l| {
            pan(m, &Pan { z0: w.z0, haut, fi: w.fi, tableau: w.tableau, egout: None }, &ouvs);
            if let Some((z, s, fi)) = w.socle.filter(|_| c.libre()) {
                socle(m, l, &ouvs, [w.z0, z], s, fi);
            }
            if c.libre() || !ouvs.is_empty() {
                deco(m, &c, &ouvs);
            }
        });
    }
}

/// Niveaux au-dessus de l'altitude `zs` : leur nombre et leur hauteur, de 2,4 à 4,2 m.
pub fn etages(b: &Corps<'_>, zs: f32) -> (usize, f32) {
    let h = (b.h - zs).max(2.0);
    let (min, max) = ((h / 4.2).ceil().max(1.0) as usize, (h / 2.4).floor().max(1.0) as usize);
    let n = b.niveaux.clamp(min, max.max(min));
    (n, h / n as f32)
}

/// Travées d'un mur, et le rang de celle de la porte si elle est sur ce mur.
pub fn percer(b: &Corps<'_>, c: &Cote, pas: f32, marge: f32, larg: f32) -> (Vec<f32>, Option<usize>) {
    let mut x = travees(c.l, pas, marge, larg);
    let Some(s) = b.porte_sur(c).filter(|_| c.libre()) else {
        return (x, None);
    };
    if x.is_empty() && c.l > 1.5 {
        x.push(c.l / 2.0);
    }
    let k = (0..x.len()).min_by(|i, j| (x[*i] - s).abs().total_cmp(&(x[*j] - s).abs()));
    (x, k)
}

/// Fenêtre à l'état tiré aux parts du style ; les volets fermés cachent une vitre nette.
pub fn croisee(m: &mut Trousse, s: &Style, o: Ouv, f: Fen, rdc: bool) -> Ouv {
    let e = etat(m, s, rdc);
    let vitre = if e == Etat::Close { Etat::Nette } else { e };
    o.avec(f.en(vitre).pose()).etat(e)
}

/// Marches du sol jusqu'au seuil `zs` d'une porte, dans le repère de son mur.
pub fn perron(m: &mut Trousse, b: &Corps<'_>, c: &Cote, o: &Ouv, zs: f32, fi: Fini) {
    let t = o.centre() / c.l.max(1e-3);
    let n = [(c.b[1] - c.a[1]) / c.l, -(c.b[0] - c.a[0]) / c.l];
    let p = [c.a[0] + (c.b[0] - c.a[0]) * t + n[0] * 0.8, c.a[1] + (c.b[1] - c.a[1]) * t + n[1] * 0.8];
    let monte = zs - b.sol(p);
    if monte < 0.05 {
        return;
    }
    let k = (monte / 0.18).ceil().clamp(1.0, 16.0);
    marches(m, [o.s0 - 0.15, o.s1 + 0.15], 0.0, (k as usize, monte / k, 0.29), zs, fi);
}

/// Bois de charpente et de bordure.
pub fn bois(hex: u32) -> Fini {
    fini(Mat::Planches, hex)
}

/// Pierre de taille.
pub fn taille(hex: u32) -> Fini {
    fini(Mat::Taille, hex)
}

/// Peinture, métal.
pub fn uni(hex: u32) -> Fini {
    fini(Mat::Uni, hex)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::corps::tests::{sol_plat, style};
    use super::super::corps::{Releve, Voisin};
    use super::*;

    #[test]
    fn chaque_famille_mene_a_un_batiment_type() {
        use Famille::{Agricole, Annexe, Commerce, Habitat, Industriel, Legere, Mairie, Sportif};
        let activites = [Commerce, Industriel, Agricole, Sportif, Annexe, Legere, Mairie];
        let habitats = (0..HABITATS.len() as u8).map(Habitat);
        let lieux = Vocation::TOUTES.into_iter().map(Famille::Lieu);
        for f in NATURES.into_iter().chain(activites).chain(habitats).chain(lieux) {
            let (nom, id) = f.fiche();
            assert!(!nom.is_empty() && crate::exemples::BATIMENTS.iter().any(|b| b.id == id), "{f:?} : « {id} »");
        }
    }

    /// Corps d'essai : rectangle `l` × `w`, haut de `h`, porte au milieu de la façade.
    pub fn corps<'a>(sol: &'a crate::relief::Sol, st: &'a Style, [l, w, h]: [f32; 3], n: u32) -> Corps<'a> {
        rectangle(sol, st, [l, w, h], n, &[])
    }

    fn rectangle<'a>(
        sol: &'a crate::relief::Sol,
        st: &'a Style,
        [l, w, h]: [f32; 3],
        n: u32,
        voisins: &[Voisin],
    ) -> Corps<'a> {
        let anneaux = [vec![[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]]];
        let r = Releve {
            anneaux: &anneaux,
            porte: Some([l * 0.4, 0.0]),
            h,
            dz: None,
            niveaux: Some(n),
            materiaux: (1, 1),
            second: 0,
            sols: [-0.5, 0.0],
            graine: 42,
        };
        Corps::new(&r, voisins, sol, st).unwrap_or_else(|| panic!())
    }

    #[test]
    fn baies_dans_le_mur() {
        let haut = [[0.0, 3.0], [6.0, 3.0]];
        let o = vec![
            Ouv::new(1.0, 2.0, 0.0, 2.1),
            Ouv::new(1.5, 2.5, 1.0, 2.0), // recouvre la première
            Ouv::new(5.5, 6.2, 1.0, 2.0), // déborde
            Ouv::new(3.0, 4.0, 1.0, 3.2), // trop haute
            Ouv::new(3.0, 4.0, 1.0, 2.2),
        ];
        let k = tenir(o, &haut, 6.0, 0.0);
        assert_eq!(k.iter().map(|o| o.s0).collect::<Vec<f32>>(), [1.0, 3.0]);
        assert!(tenir(vec![Ouv::new(1.0, 2.0, 1.0, 2.0)], &haut, 6.0, 0.9).is_empty(), "sous le mitoyen");
    }

    #[test]
    fn niveaux_plausibles() {
        let (sol, st) = (sol_plat(), style());
        let b = corps(&sol, &st, [10.0, 8.0, 6.0], 9);
        assert_eq!(etages(&b, 0.0).0, 2, "neuf niveaux en 6 m : non");
        let b = corps(&sol, &st, [10.0, 8.0, 12.0], 1);
        assert_eq!(etages(&b, 0.0).0, 3);
    }

    #[test]
    fn habitat_par_gabarit() {
        let (sol, st) = (sol_plat(), style());
        let mut b = corps(&sol, &st, [12.0, 8.0, 6.0], 2);
        assert_eq!(habitat(&b, false), st.habitat.ancienne);
        b.materiaux.0 = 5;
        assert_eq!(habitat(&b, false), st.habitat.recente);
        b.niveaux = 8;
        assert_eq!(habitat(&b, false), st.habitat.ensemble);
        b.materiaux.0 = 1;
        assert_eq!(habitat(&b, false), st.habitat.immeuble);
        let v = Voisin { p: vec![[6.0, 0.0], [12.0, 0.0], [12.0, 8.0], [6.0, 8.0]], z: 6.0 };
        let b = rectangle(&sol, &st, [6.0, 8.0, 6.0], 2, &[v]);
        assert_eq!(habitat(&b, false), st.habitat.ville, "maison de rangée");
    }

    #[test]
    fn toits_par_famille() {
        let (sol, st) = (sol_plat(), style());
        let mut b = corps(&sol, &st, [30.0, 16.0, 6.0], 1);
        b.materiaux.0 = 4;
        let t = toiture(Famille::Industriel, &b, false);
        assert_eq!(t.ailes.len(), 7, "sheds");
        assert!(t.faces().iter().any(|f| t.ailes[f.aile].plans[f.plan].raide));
        assert_eq!(toiture(Famille::Serre, &b, false).ailes.len(), 2);
        assert!(toiture(Famille::Commerce, &b, false).est_plate());
        let b = corps(&sol, &st, [14.0, 12.0, 18.0], 6);
        let t = toiture(Famille::Habitat(RAPPORT), &b, false);
        assert!(t.sommet() > 21.0 && t.sommet() < 23.0, "mansarde : {}", t.sommet());
        let b = corps(&sol, &st, [4.0, 3.0, 2.3], 1);
        let t = toiture(Famille::Annexe, &b, false);
        assert!(t.z([0.0, 1.4]) > t.z([0.0, -1.4]), "monte vers l'arrière");
    }
}
