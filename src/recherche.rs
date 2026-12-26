//! Recherche d'une ressource (G-03, D-05) : « où reste-t-il du F-34 ? ». Le joueur tape quelques lettres, choisit la
//! ressource parmi celles qui y répondent, et le serveur dit ce qu'il en reste dans le monde entier : combien, et où,
//! les plus gros stocks d'abord, dépôts, véhicules et cales confondus. Comme une recherche dans l'inventaire de tous
//! les entrepôts à la fois.
//!
//! Le serveur ne cherche que ce qu'on lui demande, tant qu'on le lui demande ([`Abonnement`]). Le champ de saisie et la
//! liste sont dans l'interface.

use beta1_common::catalogue::{Catalogue, IdRessource};
use beta1_common::geo::Pos;
use beta1_common::protocol::{ClientMessage, Garde, Trouvailles};

use crate::commandement::distance;
use crate::nombres::precise;
use crate::territoires::NOMS;
use crate::textes::Textes;

/// Ressources proposées au plus.
pub const MAX_PROPOSEES: usize = 6;
/// Lettres tapées au plus.
pub const MAX_LETTRES: usize = 40;

/// Un texte sans casse, sans accents ni ponctuation : « F-34 » et « f34 » sont le même.
fn simplifier(s: &str) -> String {
    let mut v = String::with_capacity(s.len());
    for x in s.chars().flat_map(char::to_lowercase) {
        match x {
            'à' | 'â' | 'ä' => v.push('a'),
            'ç' => v.push('c'),
            'é' | 'è' | 'ê' | 'ë' => v.push('e'),
            'î' | 'ï' => v.push('i'),
            'ô' | 'ö' => v.push('o'),
            'ù' | 'û' | 'ü' => v.push('u'),
            'œ' => v.push_str("oe"),
            x if x.is_alphanumeric() => v.push(x),
            _ => {}
        }
    }
    v
}

/// Ressources dont le nom contient tous les mots de `demande`, sans casse ni accents : celles qui commencent par elle
/// d'abord, puis dans l'ordre des noms. Aucune tant que rien n'est tapé.
pub fn proposees(c: &Catalogue, textes: &Textes, demande: &str) -> Vec<IdRessource> {
    let mots: Vec<String> = demande.split_whitespace().map(simplifier).filter(|m| !m.is_empty()).collect();
    if mots.is_empty() {
        return Vec::new();
    }
    let debut = mots.concat();
    let toutes = (0..c.ressources().len() as u16).map(IdRessource);
    let mut v: Vec<(bool, String, IdRessource)> = toutes
        .map(|r| (simplifier(&textes.nom_ressource(c, r)), r))
        .filter(|(nom, _)| mots.iter().all(|m| nom.contains(m.as_str())))
        .map(|(nom, r)| (!nom.starts_with(&debut), nom, r))
        .collect();
    v.sort_unstable();
    v.truncate(MAX_PROPOSEES);
    v.into_iter().map(|x| x.2).collect()
}

/// Ce que le serveur cherche pour ce client.
#[derive(Debug, Default)]
pub struct Abonnement {
    envoyee: Option<u16>,
}

impl Abonnement {
    /// Message à envoyer si la ressource `voulue` n'est pas celle qu'il cherche déjà ; `None` : plus rien à chercher.
    pub fn message(&mut self, voulue: Option<IdRessource>) -> Option<ClientMessage> {
        let ressource = voulue.map(|r| r.0);
        if self.envoyee == ressource {
            return None;
        }
        self.envoyee = ressource;
        Some(ClientMessage::Chercher { ressource })
    }

    /// Connexion perdue : le serveur ne cherche plus rien.
    pub fn oublier(&mut self) {
        self.envoyee = None;
    }
}

/// Un endroit de la liste : ce qui garde le stock, son nom, ce qu'il en reste, où c'est ; `ferme` : rien n'en sort.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    pub garde: Garde,
    pub pos: Option<Pos>,
    pub nom: String,
    pub quantite: String,
    pub ou: String,
    pub ferme: bool,
}

/// Ce que montre la liste : le total en mots, les endroits, et combien d'autres n'y sont pas.
#[derive(Debug, Clone, PartialEq)]
pub struct Resultat {
    pub total: String,
    pub lignes: Vec<Ligne>,
    pub autres: Option<String>,
}

/// Où est un endroit, vu de `centre` : « à 12 km », son territoire si ce n'est pas celui de la vue, ou la haute mer.
pub fn ou(pos: Option<Pos>, centre: Pos) -> String {
    match pos {
        None => "en haute mer".to_owned(),
        Some(p) if p.tile.zone() != centre.tile.zone() => {
            NOMS.get(usize::from(p.tile.zone())).copied().unwrap_or_default().to_owned()
        }
        Some(p) => format!("à {}", distance(p.distance(centre))),
    }
}

/// Ce qu'il reste d'une ressource, en mots, vu de `centre` ; `noms` : celui de chacun des endroits montrés.
pub fn resultat(t: &Trouvailles, c: &Catalogue, centre: Pos, noms: &[String]) -> Resultat {
    let unite = c.ressource(IdRessource(t.ressource)).map(|r| r.unite);
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let n = t.endroits as usize;
    let prenable =
        if t.total > 0.0 { format!("{} à prendre", precise(t.total, unite)) } else { "Rien à prendre".into() };
    let enferme =
        if t.ferme > 0.0 { format!(", {} dans des dépôts fermés", precise(t.ferme, unite)) } else { "".into() };
    let total = match n {
        0 => "Il n'en reste nulle part".to_owned(),
        _ => format!("{prenable}{enferme} · {n} endroit{}", s(n)),
    };
    let lignes = t.gros.iter().zip(noms).map(|(e, nom)| Ligne {
        garde: e.garde,
        pos: e.pos,
        nom: nom.clone(),
        quantite: precise(e.quantite, unite),
        ou: ou(e.pos, centre),
        ferme: e.ferme,
    });
    let k = n.saturating_sub(t.gros.len());
    let autres = (k > 0).then(|| format!("et {k} autre{0} endroit{0}", s(k)));
    Resultat { total, lignes: lignes.collect(), autres }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{self, Contenu, TypeRessource, UniteCompte};
    use beta1_common::geo::TileId;
    use beta1_common::protocol::EndroitVu;

    const ICI: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0; 2] };

    fn monde() -> (Catalogue, Textes) {
        let noms = [
            ("eau", "Eau potable"),
            ("eau-non-potable", "Eau non potable"),
            ("f-34", "F-34 (carburéacteur)"),
            ("obus-155", "Obus de 155 mm explosifs"),
            ("obus-eclairants", "Obus de 155 mm éclairants"),
        ];
        let r =
            |id: &str| TypeRessource { id: id.into(), unite: UniteCompte::Litre, masse: 1.0, volume: 1.0, feu: 0.0 };
        let source: String = noms.iter().map(|(id, nom)| format!("ressource-{id} = {nom}\n")).collect();
        let contenu = Contenu {
            ressources: noms.iter().map(|x| r(x.0)).collect(),
            textes: vec![catalogue::Textes { module: "base".into(), chemin: "fr.ftl".into(), source }],
            ..crate::commandement::tests::contenu()
        };
        let c = Catalogue::new(contenu).unwrap();
        let t = Textes::new(&c);
        (c, t)
    }

    #[test]
    fn quelques_lettres_suffisent() {
        let (c, t) = monde();
        let vues = |demande: &str| -> Vec<u16> { proposees(&c, &t, demande).iter().map(|r| r.0).collect() };
        // Ni tiret, ni casse, ni accent à taper.
        for demande in ["F-34", "f34", "carbureacteur", "  CARBU "] {
            assert_eq!(vues(demande), [2], "{demande}");
        }
        assert_eq!(vues("obus eclair"), [4]);
        assert_eq!(vues("155"), [4, 3], "dans l'ordre des noms");
        assert_eq!(vues("eau"), [1, 0], "dans l'ordre des noms, là encore");
        for rien in ["", "   ", "-", "char"] {
            assert_eq!(vues(rien), [0_u16; 0], "{rien:?}");
        }
    }

    #[test]
    fn demandee_une_fois_et_redemandee_apres_une_coupure() {
        let mut a = Abonnement::default();
        assert_eq!(a.message(None), None, "rien à chercher, rien à dire");
        let demande = |r| Some(ClientMessage::Chercher { ressource: r });
        assert_eq!(a.message(Some(IdRessource(2))), demande(Some(2)));
        assert_eq!(a.message(Some(IdRessource(2))), None);
        a.oublier();
        assert_eq!(a.message(Some(IdRessource(2))), demande(Some(2)));
        assert_eq!(a.message(None), demande(None));
    }

    #[test]
    fn ce_qu_il_reste_et_ou() {
        let (c, _) = monde();
        let endroit = |garde, pos, quantite, ferme| EndroitVu { garde, pos, quantite, ferme };
        let mots = |e: Vec<EndroitVu>| {
            let t = Trouvailles::nouvelles(2, e);
            let nom = |e: &EndroitVu| if matches!(e.garde, Garde::Cale(_)) { "Tonnerre" } else { "Dépôt" }.to_owned();
            let noms: Vec<String> = t.gros.iter().map(nom).collect();
            resultat(&t, &c, ICI, &noms)
        };
        let ici = Some(ICI.offset([3000.0, 4000.0]).normalized());
        let antilles = Some(Pos { tile: TileId::from_zone(1, 700, 1600).unwrap(), local: [0.0; 2] });
        let r = mots(vec![
            endroit(Garde::Depot(1), ici, 12_000.0, false),
            endroit(Garde::Cale(7), None, 30_000.0, false),
            endroit(Garde::Depot(4), antilles, 100.0, false),
            endroit(Garde::Mairie(3), ici, 50.0, true),
        ]);
        assert_eq!(r.total, "42\u{202f}100 L à prendre, 50 L dans des dépôts fermés · 4 endroits");
        let lignes: Vec<_> = r.lignes.iter().map(|l| (l.nom.as_str(), l.ou.as_str(), l.ferme)).collect();
        assert_eq!(
            lignes,
            [
                ("Tonnerre", "en haute mer", false),
                ("Dépôt", "à 5,0 km", false),
                ("Dépôt", "Antilles", false),
                ("Dépôt", "à 5,0 km", true)
            ]
        );
        assert_eq!(r.autres, None);
        // Rien qu'on puisse prendre, ou plus rien du tout.
        let ferme = mots(vec![endroit(Garde::Mairie(3), ici, 50.0, true)]);
        assert_eq!(ferme.total, "Rien à prendre, 50 L dans des dépôts fermés · 1 endroit");
        assert_eq!(mots(Vec::new()).total, "Il n'en reste nulle part");
        // Plus d'endroits que le serveur n'en montre.
        let partout = (0..65).map(|n| endroit(Garde::Depot(n), ici, 1.0, false)).collect();
        let r = mots(partout);
        assert_eq!((r.lignes.len(), r.autres.as_deref()), (64, Some("et 1 autre endroit")));
    }
}
