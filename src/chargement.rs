//! Écran de chargement au démarrage (C-04, H-05, H-06) : avant d'ouvrir le
//! jeu, le client reçoit le `Welcome`, lit les fichiers nationaux, la carte de
//! 32 km et plus (le pays et le globe, sans requête ensuite) et ce qui entoure
//! la caméra de départ (carte et relief). Comme un service qui ne se déclare
//! prêt qu'une fois ses dépendances jointes, le jeu ne s'ouvre qu'une fois ce
//! socle là ; ensuite tout se charge à la volée et l'écran ne revient plus.
//!
//! Chaque module note l'avancement de son étape ; ce module en tire la
//! décision et les lignes affichées (logique pure, testée en natif).

use bevy::prelude::*;

/// Écran de chargement du démarrage ; chaque module signale l'avancement de son étape
/// ([`Signaler`]).
#[derive(Resource, Default)]
pub struct ChargementRes(pub(crate) Chargement);

/// Condition des commandes du joueur : l'écran de chargement est fermé.
pub fn jeu_ouvert(c: Res<ChargementRes>) -> bool {
    c.0.ferme
}

/// Une étape du chargement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etape {
    /// `Welcome` du serveur (caméra de départ, catalogue).
    Serveur,
    /// Publications, manifestes, index national, police.
    Donnees,
    /// Masque des terres du globe.
    Globe,
    /// Lieux d'intérêt.
    Lieux,
    /// Paquets de la carte de 32 km et plus, entiers.
    CarteNationale,
    /// Tuiles de la carte visibles depuis la caméra de départ.
    CarteDepart,
    /// Tiles du relief autour de la caméra de départ.
    ReliefDepart,
    /// Matières des murs, du sol et des routes : sans elles, rien de cela ne se dessine.
    Matieres,
}

/// Toutes les étapes, dans l'ordre affiché.
pub const ETAPES: [Etape; 8] = [
    Etape::Serveur,
    Etape::Donnees,
    Etape::Globe,
    Etape::Lieux,
    Etape::CarteNationale,
    Etape::CarteDepart,
    Etape::ReliefDepart,
    Etape::Matieres,
];

impl Etape {
    fn rang(self) -> usize {
        ETAPES.iter().position(|e| *e == self).unwrap_or_default()
    }

    /// Nom affiché.
    pub fn nom(self) -> &'static str {
        match self {
            Etape::Serveur => "Serveur",
            Etape::Donnees => "Données nationales",
            Etape::Globe => "Globe",
            Etape::Lieux => "Lieux d'intérêt",
            Etape::CarteNationale => "Carte du pays",
            Etape::CarteDepart => "Carte du point de départ",
            Etape::ReliefDepart => "Relief du point de départ",
            Etape::Matieres => "Matières du sol et des murs",
        }
    }
}

/// Avancement du chargement.
#[derive(Debug, Default)]
pub struct Chargement {
    /// (faits, total) de chaque étape ; `None` tant que le total n'est pas connu.
    avancements: [Option<(u32, u32)>; ETAPES.len()],
    /// Erreur qui empêche de finir (données, connexion) : affichée, l'écran reste.
    pub erreur: Option<String>,
    /// Écran fermé : il ne revient plus.
    pub ferme: bool,
}

impl Chargement {
    /// Note l'avancement d'une étape (un total nul : rien à charger).
    pub fn noter(&mut self, e: Etape, faits: u32, total: u32) {
        if !self.ferme {
            self.avancements[e.rang()] = Some((faits.min(total), total));
        }
    }

    pub fn finie(&self, e: Etape) -> bool {
        matches!(self.avancements[e.rang()], Some((f, t)) if f >= t)
    }

    /// Toutes les étapes finies.
    pub fn fini(&self) -> bool {
        ETAPES.iter().all(|e| self.finie(*e))
    }

    /// Part faite, de 0 à 1 : moyenne des étapes (une étape au total inconnu compte 0).
    pub fn part(&self) -> f32 {
        let s: f32 = self
            .avancements
            .iter()
            .map(|a| match a {
                Some((_, 0)) => 1.0,
                Some((f, t)) => *f as f32 / *t as f32,
                None => 0.0,
            })
            .sum();
        s / ETAPES.len() as f32
    }

    /// Ferme l'écran si tout est chargé ; vrai à la fermeture.
    pub fn fermer(&mut self) -> bool {
        if !self.ferme && self.fini() {
            self.ferme = true;
            return true;
        }
        false
    }

    /// Une ligne par étape : nom, puis « fait », compte ou « … ».
    pub fn lignes(&self) -> Vec<String> {
        ETAPES
            .iter()
            .map(|e| {
                let etat = match self.avancements[e.rang()] {
                    None => "…".to_owned(),
                    Some((_, 0)) => "rien à charger".to_owned(),
                    Some((f, t)) if f >= t => "prêt".to_owned(),
                    Some((f, t)) => format!("{f} / {t}"),
                };
                format!("{} : {etat}", e.nom())
            })
            .collect()
    }
}

/// Texte en ASCII, pour la police de repli de Bevy (ASCII seul) tant que celles de la
/// publication d'assets ne sont pas arrivées : sans serveur de données, l'erreur reste lisible.
pub fn ascii(t: &str) -> String {
    let mut s = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            c if c.is_ascii() => s.push(c),
            'à' | 'â' | 'ä' => s.push('a'),
            'é' | 'è' | 'ê' | 'ë' => s.push('e'),
            'î' | 'ï' => s.push('i'),
            'ô' | 'ö' => s.push('o'),
            'ù' | 'û' | 'ü' => s.push('u'),
            'ç' => s.push('c'),
            'À' | 'Â' => s.push('A'),
            'É' | 'È' | 'Ê' => s.push('E'),
            'Î' => s.push('I'),
            'Ô' => s.push('O'),
            'Ù' | 'Û' => s.push('U'),
            'Ç' => s.push('C'),
            'œ' => s.push_str("oe"),
            'æ' => s.push_str("ae"),
            '…' => s.push_str("..."),
            '«' | '»' | '“' | '”' => s.push('"'),
            '’' | '‘' => s.push('\''),
            '\u{a0}' | '\u{202f}' => s.push(' '),
            '·' | '–' | '—' => s.push('-'),
            _ => s.push('?'),
        }
    }
    s
}

/// Ce que les autres modules signalent des données qu'ils chargent : ce module seul écrit l'écran
/// de chargement, et `donnees` l'état des données.
#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) enum Signaler {
    /// Avancement d'une étape de l'écran de chargement : (faits, total) ; total nul : rien à charger.
    Etape(Etape, u32, u32),
    /// Un fichier indispensable manque ou est refusé : montré au joueur.
    Erreur(String),
    /// Ce qui empêche de finir à cet instant (données, connexion), s'il y a lieu.
    Obstacle(Option<String>),
}

/// Tout est chargé, l'introduction finie : l'écran se ferme, une fois pour toutes.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct Fermer;

/// Note ce que les modules signalent du chargement.
pub(crate) fn noter_chargement(mut lus: MessageReader<Signaler>, mut c: ResMut<ChargementRes>) {
    for s in lus.read() {
        match s {
            Signaler::Etape(e, faits, total) => c.0.noter(*e, *faits, *total),
            Signaler::Obstacle(e) => c.0.erreur.clone_from(e),
            // À l'état des données, qui le rend en obstacle.
            Signaler::Erreur(_) => {}
        }
    }
}

/// Ferme l'écran quand l'introduction le demande.
pub(crate) fn fermer(mut lus: MessageReader<Fermer>, mut c: ResMut<ChargementRes>) {
    if lus.read().next().is_some() {
        c.0.fermer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repli_en_ascii() {
        assert_eq!(ascii("Données nationales : …"), "Donnees nationales : ...");
        assert_eq!(ascii("Lieux d'intérêt : prêt"), "Lieux d'interet : pret");
        assert_eq!(ascii("réseau (http://127.0.0.1:8000/)"), "reseau (http://127.0.0.1:8000/)");
    }

    #[test]
    fn avancement() {
        let mut c = Chargement::default();
        assert!(!c.fini());
        assert_eq!(c.part(), 0.0);
        assert!(c.lignes().iter().all(|l| l.ends_with('…')));
        for e in ETAPES {
            c.noter(e, 0, 4);
        }
        c.noter(Etape::Serveur, 1, 1);
        c.noter(Etape::Globe, 0, 0);
        assert!(c.finie(Etape::Serveur) && c.finie(Etape::Globe) && !c.finie(Etape::Donnees));
        assert!((c.part() - 2.0 / 8.0).abs() < 1e-6);
        c.noter(Etape::Lieux, 2, 4);
        assert!(c.lignes().iter().any(|l| l.starts_with("Lieux") && l.ends_with("2 / 4")));
        assert!(c.lignes().iter().any(|l| l.ends_with("rien à charger")));
        assert!(!c.fermer());
        for e in ETAPES {
            c.noter(e, 9, 4);
        }
        assert!(c.fini());
        assert_eq!(c.part(), 1.0);
        assert!(c.fermer());
        // Fermé : il ne rouvre pas, et ne bouge plus.
        assert!(!c.fermer());
        c.noter(Etape::Serveur, 0, 1);
        assert!(c.finie(Etape::Serveur));
    }

    #[test]
    fn erreur_sans_fermeture() {
        let mut c = Chargement { erreur: Some("HTTP 404".into()), ..Default::default() };
        assert!(!c.fermer());
        assert!(!c.ferme);
    }
}
