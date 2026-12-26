//! Transports du monde entier (D-03), dans l'affichage Logistique : lesquels attendent un ordre, et les flux des autres.
//! Le serveur ne les dit qu'à qui les regarde ([`Abonnement`]). Ici, ce qu'on en montre, en mots, et lequel choisir au
//! clic ; le volet est dans l'interface.

use std::collections::BTreeSet;

use beta1_common::catalogue::{Catalogue, IdRessource};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Bout, ClientMessage, FluxVu, Libre, Moyen, Porte, TransportsVus};

use crate::textes::Textes;

/// Ressources nommées au plus dans un flux.
const MAX_NOMMEES: usize = 2;

/// Ce que le serveur sait de ce que ce client regarde.
#[derive(Debug, Default)]
pub struct Abonnement {
    voit: bool,
}

impl Abonnement {
    /// Message à envoyer s'il ne le sait pas déjà.
    pub fn message(&mut self, voir: bool) -> Option<ClientMessage> {
        if self.voit == voir {
            return None;
        }
        self.voit = voir;
        Some(ClientMessage::VoirTransports { oui: voir })
    }

    /// Connexion perdue : le serveur ne dit plus rien.
    pub fn oublier(&mut self) {
        self.voit = false;
    }
}

/// Transports libres déjà montrés : un clic de plus mène au suivant.
#[derive(Debug, Default)]
pub struct Visites(BTreeSet<u32>);

impl Visites {
    /// Le plus proche de `centre` parmi ceux qu'on n'a pas encore vus ; tous vus, on recommence.
    pub fn prochain(&mut self, libres: &[Libre], centre: Pos) -> Option<u32> {
        if libres.iter().all(|l| self.0.contains(&l.numero)) {
            libres.iter().for_each(|l| {
                self.0.remove(&l.numero);
            });
        }
        // D'un territoire à l'autre, la distance dans le plan ne dit rien.
        let loin = |l: &Libre| (l.pos.tile.zone() != centre.tile.zone(), l.pos.distance(centre));
        let a_voir = libres.iter().filter(|l| !self.0.contains(&l.numero)).map(|l| (loin(l), l.numero));
        let n = a_voir.min_by(|(a, m), (b, n)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(m.cmp(n)))?.1;
        self.0.insert(n);
        Some(n)
    }
}

/// Combien attendent, et combien de flux : « 12 transports sur 40 attendent un ordre · 5 flux ».
pub fn en_tete(t: &TransportsVus) -> String {
    let somme = |f: fn(&beta1_common::protocol::ParcVu) -> u32| t.parcs.iter().map(f).sum::<u32>();
    let transports = match (somme(|p| p.attente), somme(|p| p.total)) {
        (_, 0) => "Aucun transport".to_owned(),
        (0, 1) => "1 transport, occupé".to_owned(),
        (0, n) => format!("{n} transports, tous occupés"),
        (1, 1) => "1 transport attend un ordre".to_owned(),
        (1, n) => format!("1 transport sur {n} attend un ordre"),
        (k, n) => format!("{k} transports sur {n} attendent un ordre"),
    };
    match t.flux.len() + t.autres as usize {
        0 => transports,
        n => format!("{transports} · {n} flux"),
    }
}

/// Les transports d'un type, en mots.
#[derive(Debug, Clone, PartialEq)]
pub struct Parc {
    pub moyen: Moyen,
    pub genre: u16,
    pub nom: String,
    pub detail: String,
    /// L'un d'eux au moins attend un ordre.
    pub attend: bool,
}

/// Chaque type, ceux qui attendent le plus d'abord.
pub fn parcs(t: &TransportsVus, c: &Catalogue, textes: &Textes) -> Vec<Parc> {
    let mut tries: Vec<_> = t.parcs.iter().collect();
    tries.sort_by_key(|p| std::cmp::Reverse(p.attente));
    let parc = |p: &beta1_common::protocol::ParcVu| Parc {
        moyen: p.moyen,
        genre: p.genre,
        nom: match p.moyen {
            Moyen::Vehicule => textes.nom_unite(c, p.genre),
            Moyen::Aeronef => textes.nom_aeronef(c, p.genre),
            Moyen::Navire => textes.nom_navire(c, p.genre),
            Moyen::Train => textes.nom_train(c, p.genre),
        },
        detail: match (p.attente, p.total) {
            (0, 1) => "occupé".to_owned(),
            (0, n) => format!("les {n} occupés"),
            (1, 1) => "attend".to_owned(),
            (1, n) => format!("1 sur {n} attend"),
            (k, n) => format!("{k} sur {n} attendent"),
        },
        attend: p.attente > 0,
    };
    tries.into_iter().map(parc).collect()
}

/// Un flux, en mots : ce qu'il porte et par quoi, une fois ou sans fin, d'où et vers où.
#[derive(Debug, Clone, PartialEq)]
pub struct Flux {
    pub titre: String,
    pub detail: String,
    pub trajet: String,
}

/// Le flux `f` ; `nommer` : le nom d'un de ses bouts.
pub fn flux(f: &FluxVu, c: &Catalogue, textes: &Textes, nommer: impl Fn(&Bout) -> String) -> Flux {
    let porte = match (&f.porte, &f.vers) {
        (Porte::Ressources(r), _) if r.is_empty() => "Tous les stocks".to_owned(),
        (Porte::Ressources(r), _) => {
            let noms: Vec<String> =
                r.iter().take(MAX_NOMMEES).map(|r| textes.nom_ressource(c, IdRessource(*r))).collect();
            match r.len().saturating_sub(MAX_NOMMEES) {
                0 => noms.join(", "),
                1 => format!("{} et une autre", noms.join(", ")),
                n => format!("{} et {n} autres", noms.join(", ")),
            }
        }
        (Porte::Besoins, Some(Bout::Chantiers(_))) => "Matériaux".to_owned(),
        (Porte::Besoins, _) => "Ravitaillement".to_owned(),
        (Porte::Debarquement, _) => "Débarquement".to_owned(),
        (Porte::Colons, _) => "Colons".to_owned(),
    };
    let moyen = match f.moyen {
        Moyen::Vehicule => "véhicule",
        Moyen::Aeronef => "aéronef",
        Moyen::Navire => "navire",
        Moyen::Train => "train",
    };
    let s = if f.transports > 1 { "s" } else { "" };
    let trajet = match (&f.de, &f.vers) {
        (Some(de), Some(vers)) => format!("de : {} · vers : {}", nommer(de), nommer(vers)),
        (Some(de), None) => format!("de : {} · gardé à bord", nommer(de)),
        (None, Some(vers)) => format!("vers : {}", nommer(vers)),
        (None, None) => String::new(),
    };
    Flux {
        titre: porte,
        detail: format!("{} {moyen}{s}{}", f.transports, if f.permanent { " · sans fin" } else { "" }),
        trajet,
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{self, Contenu, TypeRessource, UniteCompte};
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{Garde, ParcVu};

    use super::*;

    const ICI: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0; 2] };

    fn libre(numero: u32, x: f32) -> Libre {
        Libre { numero, pos: Pos { local: [x, 0.0], ..ICI } }
    }

    fn parc(moyen: Moyen, total: u32, attente: u32) -> ParcVu {
        ParcVu { moyen, genre: 0, total, attente, libres: (0..attente).map(|n| libre(n, 0.0)).collect() }
    }

    #[test]
    fn regardes_tant_que_l_affichage_est_ouvert() {
        let mut a = Abonnement::default();
        assert_eq!(a.message(false), None, "le serveur ne dit rien de lui-même");
        assert_eq!(a.message(true), Some(ClientMessage::VoirTransports { oui: true }));
        assert_eq!(a.message(true), None);
        a.oublier();
        assert_eq!(a.message(true), Some(ClientMessage::VoirTransports { oui: true }), "après une coupure");
        assert_eq!(a.message(false), Some(ClientMessage::VoirTransports { oui: false }));
    }

    #[test]
    fn un_clic_de_plus_le_suivant() {
        let ailleurs =
            Libre { numero: 9, pos: Pos { tile: TileId::from_zone(1, 700, 1600).unwrap(), local: [0.0; 2] } };
        let libres = [libre(3, 400.0), libre(5, -20.0), ailleurs];
        let mut v = Visites::default();
        let suite: Vec<_> = (0..4).map(|_| v.prochain(&libres, ICI)).collect();
        // Le plus proche d'abord, l'outre-mer à la fin, puis de nouveau le premier.
        assert_eq!(suite, [Some(5), Some(3), Some(9), Some(5)]);
        // Un nouveau venu passe avant ceux qu'on a déjà vus.
        assert_eq!(v.prochain(&[libre(5, -20.0), libre(8, 900.0)], ICI), Some(8));
        assert_eq!(v.prochain(&[], ICI), None);
    }

    #[test]
    fn ce_que_dit_l_en_tete() {
        let mots = |parcs: Vec<ParcVu>| en_tete(&TransportsVus { parcs, ..Default::default() });
        assert_eq!(mots(vec![]), "Aucun transport");
        assert_eq!(mots(vec![parc(Moyen::Train, 1, 0)]), "1 transport, occupé");
        assert_eq!(mots(vec![parc(Moyen::Train, 3, 0)]), "3 transports, tous occupés");
        assert_eq!(mots(vec![parc(Moyen::Vehicule, 3, 1)]), "1 transport sur 3 attend un ordre");
        let parcs = vec![parc(Moyen::Vehicule, 8, 5), parc(Moyen::Navire, 2, 1)];
        let f =
            FluxVu { moyen: Moyen::Navire, porte: Porte::Colons, de: None, vers: None, permanent: true, transports: 1 };
        let t = TransportsVus { parcs, flux: vec![f], autres: 0 };
        assert_eq!(en_tete(&t), "6 transports sur 10 attendent un ordre · 1 flux");
    }

    #[test]
    fn parcs_et_flux_en_mots() {
        let r =
            |id: &str| TypeRessource { id: id.into(), unite: UniteCompte::Litre, masse: 1.0, volume: 1.0, feu: 0.0 };
        let noms = [("eau", "Eau potable"), ("f-34", "F-34"), ("gazole", "Gazole")];
        let source: String = noms.iter().map(|(id, nom)| format!("ressource-{id} = {nom}\n")).collect();
        let contenu = Contenu {
            ressources: noms.iter().map(|x| r(x.0)).collect(),
            textes: vec![catalogue::Textes { module: "base".into(), chemin: "fr.ftl".into(), source }],
            ..crate::commandement::tests::contenu()
        };
        let c = Catalogue::new(contenu).unwrap();
        let t = Textes::new(&c);
        // Ceux qui attendent le plus d'abord.
        let v =
            TransportsVus { parcs: vec![parc(Moyen::Vehicule, 4, 0), parc(Moyen::Navire, 9, 2)], ..Default::default() };
        let vus: Vec<_> = parcs(&v, &c, &t).into_iter().map(|p| (p.moyen, p.detail, p.attend)).collect();
        let attendus = [
            (Moyen::Navire, "2 sur 9 attendent".to_owned(), true),
            (Moyen::Vehicule, "les 4 occupés".to_owned(), false),
        ];
        assert_eq!(vus, attendus);
        let depot = Some(Bout::Stocks { garde: Garde::Depot(4), pos: Some(ICI) });
        let dit = |porte, de, vers, permanent, transports| {
            let f = FluxVu { moyen: Moyen::Vehicule, porte, de, vers, permanent, transports };
            let nommer = |b: &Bout| if matches!(b, Bout::Stocks { .. }) { "dépôt" } else { "là" }.to_owned();
            let x = flux(&f, &c, &t, nommer);
            [x.titre, x.detail, x.trajet]
        };
        let (chantiers, point) = (Some(Bout::Chantiers(ICI)), Some(Bout::Point(ICI)));
        let mots = dit(Porte::Ressources(vec![1]), depot, point, false, 1);
        assert_eq!(mots, ["F-34", "1 véhicule", "de : dépôt · vers : là"]);
        let mots = dit(Porte::Ressources(vec![0, 1, 2]), depot, None, false, 2);
        assert_eq!(mots, ["Eau potable, F-34 et une autre", "2 véhicules", "de : dépôt · gardé à bord"]);
        assert_eq!(dit(Porte::Besoins, None, chantiers, true, 3), ["Matériaux", "3 véhicules · sans fin", "vers : là"]);
        assert_eq!(dit(Porte::Besoins, depot, Some(Bout::Formation(2)), true, 1)[0], "Ravitaillement");
        assert_eq!(dit(Porte::Ressources(vec![]), depot, point, true, 1)[0], "Tous les stocks");
    }
}
