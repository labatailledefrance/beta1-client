//! Ce qu'il y a dans un dépôt ou à bord (D-05) : une tuile par ressource, avec son total, conteneurs compris, et ce qu'elle
//! a en conteneurs, sur palettes, en caisses et en vrac ; les conteneurs pleins en arbre repliable, ceux qui sont identiques
//! ensemble, puis leurs palettes. Rien à déballer pour regarder. Le dessin et le clic sont dans l'interface.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, Colis, IdRessource};
use beta1_common::protocol::{
    CaleVue, CargaisonVue, Consigne, ConteneurVue, DepotVue, EmballeVue, MAX_CONTENEURS_VUS, Sorte,
};

use crate::emballage;
use crate::nombres::{arrondi, quantite};
use crate::textes::Textes;

/// Ce dont on regarde la cargaison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Porteur {
    /// Un dépôt, par son numéro.
    Depot(u32),
    /// Tout ce qu'un véhicule, un aéronef, un navire ou un train a à bord ([`crate::contenu`]), par son numéro.
    Bord(u32),
}

/// Ce qui se déplie dans une cargaison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Noeud {
    /// Les conteneurs pleins.
    Conteneurs,
    /// Ceux qui ont le même contenu, par leur rang.
    Conteneur(usize),
    /// Une formation qui a du monde à bord ([`crate::contenu`]) ; `None` : ceux qui n'en ont pas.
    Formation(Option<u32>),
}

/// L'objet du jeu que nomme une ligne : Alt + clic en ouvre la fiche ([`crate::renvois`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chose {
    Ressource(u16),
    Type(Sorte, u16),
    Arme(u16),
}

/// Une ligne de l'arbre.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    /// Son retrait.
    pub niveau: u8,
    pub nom: String,
    pub quantite: String,
    /// Ce qu'un clic déplie, et s'il l'est déjà ; `None` : rien dessous.
    pub noeud: Option<(Noeud, bool)>,
    pub chose: Option<Chose>,
}

impl Ligne {
    /// Une ligne sans rien dessous.
    pub fn simple(nom: impl Into<String>, quantite: impl Into<String>) -> Ligne {
        Ligne { niveau: 0, nom: nom.into(), quantite: quantite.into(), noeud: None, chose: None }
    }

    /// La même, qui nomme `chose`.
    pub fn nommant(self, chose: Chose) -> Ligne {
        Ligne { chose: Some(chose), ..self }
    }
}

/// Ce que fait le bouton d'une tuile.
#[derive(Debug, Clone, PartialEq)]
pub enum Geste {
    /// Envoie ces ordres.
    Ordres(Vec<(Vec<u32>, Consigne)>),
    /// Choisit ces unités.
    Choisir(Vec<u32>),
}

/// Une tuile de la fenêtre d'un contenu : une chose, combien, et ce qu'on peut en faire. La même pour une ressource, une
/// arme, un soldat ou un véhicule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tuile {
    pub nom: String,
    pub quantite: String,
    /// Sous quelle forme, ou dans quel état ; vide : rien à en dire.
    pub detail: String,
    /// Quelque chose ne va pas : épuisée, blessé.
    pub alerte: bool,
    pub chose: Option<Chose>,
    pub gestes: Vec<(&'static str, Geste)>,
}

/// De quoi nommer les ressources et les compter.
#[derive(Clone, Copy)]
pub struct Mots<'a> {
    pub catalogue: Option<&'a Catalogue>,
    pub textes: &'a Textes,
}

impl Mots<'_> {
    fn nom(&self, r: u16) -> String {
        self.catalogue.map_or_else(|| format!("ressource {r}"), |c| self.textes.nom_ressource(c, IdRessource(r)))
    }

    /// La tuile d'une ressource.
    pub fn tuile(&self, r: u16, q: f32) -> Tuile {
        let chose = Some(Chose::Ressource(r));
        Tuile { nom: self.nom(r), quantite: self.quantite(r, q), chose, ..Tuile::default() }
    }

    /// Une ressource et sa quantité, sans rien dessous.
    fn simple(&self, r: u16, q: f32) -> Ligne {
        Ligne::simple(self.nom(r), self.quantite(r, q)).nommant(Chose::Ressource(r))
    }

    fn quantite(&self, r: u16, q: f32) -> String {
        quantite(q, self.catalogue.and_then(|c| c.ressource(IdRessource(r))).map(|t| t.unite))
    }

    /// Masse de ces lots (kg).
    pub fn masse(&self, lots: &[(u16, f32)]) -> f32 {
        let une = |&(r, q): &(u16, f32)| {
            self.catalogue.and_then(|c| c.ressource(IdRessource(r))).map_or(0.0, |t| t.masse * q)
        };
        lots.iter().map(une).sum()
    }
}

/// Ce qu'il y a dans un dépôt, ou à bord de plusieurs porteurs ensemble.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contenu {
    /// Quantités hors des conteneurs, par ressource.
    lots: BTreeMap<u16, f32>,
    /// Leur part en caisses et sur palettes.
    emballes: BTreeMap<u16, (f32, f32)>,
    /// Conteneurs pleins, les identiques ensemble.
    conteneurs: Vec<ConteneurVue>,
}

impl Contenu {
    fn ajouter(&mut self, lots: &[(u16, f32)], emballes: &[EmballeVue], conteneurs: &[ConteneurVue]) {
        for &(r, q) in lots.iter().filter(|x| x.1 > 0.0) {
            *self.lots.entry(r).or_default() += q;
        }
        for e in emballes {
            let (caisses, palettes) = self.emballes.entry(e.ressource).or_default();
            (*caisses, *palettes) = (*caisses + e.caisses, *palettes + e.palettes);
        }
        for k in conteneurs {
            match self.conteneurs.iter_mut().find(|x| x.contenu == k.contenu) {
                Some(x) => x.nombre += k.nombre,
                None => self.conteneurs.push(k.clone()),
            }
        }
    }

    /// Ce que contient ce dépôt.
    pub fn du_depot(d: &DepotVue) -> Contenu {
        let mut v = Contenu::default();
        v.ajouter(&d.stocks, &d.emballes, &d.conteneurs);
        v
    }

    /// Cargaison des véhicules `numeros` ; `None` : aucun n'en a, ou elle n'est pas encore reçue.
    pub fn des_vehicules(numeros: &[u32], cargaisons: &BTreeMap<u32, CargaisonVue>) -> Option<Contenu> {
        let mut vues = numeros.iter().filter_map(|n| cargaisons.get(n)).peekable();
        vues.peek()?;
        let mut v = Contenu::default();
        vues.for_each(|x| v.ajouter(&x.lots, &x.emballes, &x.conteneurs));
        Some(v)
    }

    /// Y ajoute les cales des navires `numeros`, ou les wagons de ces trains.
    pub fn des_cales(&mut self, numeros: &[u32], cales: &BTreeMap<u32, CaleVue>) {
        numeros.iter().filter_map(|n| cales.get(n)).for_each(|x| self.ajouter(&x.lots, &x.emballes, &x.conteneurs));
    }

    /// Total de chaque ressource, conteneurs compris.
    pub fn totaux(&self) -> BTreeMap<u16, f32> {
        let mut v = self.lots.clone();
        for k in &self.conteneurs {
            for &(r, q) in &k.contenu {
                *v.entry(r).or_default() += k.nombre as f32 * q;
            }
        }
        v
    }

    /// Masse de ses conteneurs, vides (kg).
    pub fn tare(&self, c: &Catalogue) -> f32 {
        let vide = c.emballages().and_then(|e| e.conteneur).and_then(|x| c.ressource(x.vide));
        emballage::nombre(&self.conteneurs) as f32 * vide.map_or(0.0, |t| t.masse)
    }

    /// Une tuile par ressource, dans l'ordre du catalogue.
    pub fn tuiles(&self, m: Mots) -> Vec<Tuile> {
        let tuile = |(r, q)| Tuile { detail: self.formes(m, r, q), ..m.tuile(r, q) };
        self.totaux().into_iter().map(tuile).collect()
    }

    /// Ce qu'il y a de la ressource `r` sous chaque forme, sur `total` ; vide : tout est en vrac.
    fn formes(&self, m: Mots, r: u16, total: f32) -> String {
        let (caisses, palettes) = self.emballes.get(&r).copied().unwrap_or_default();
        let (n, en_conteneurs) = emballage::en_conteneurs(&self.conteneurs, r);
        let colis = |genre, q| Some((emballage::compte(m.catalogue?, genre, r, q)?, q));
        let formes: Vec<(String, f32)> = [
            (n > 0).then(|| (format!("{n} conteneur{}", pluriel(n)), en_conteneurs)),
            colis(Colis::Palette, palettes),
            colis(Colis::Caisse, caisses),
        ]
        .into_iter()
        .flatten()
        .collect();
        if formes.is_empty() {
            return String::new();
        }
        // Le reste d'une soustraction de flottants n'est pas du vrac.
        let vrac = total - formes.iter().map(|x| x.1).sum::<f32>();
        let vrac = (vrac > total * 1e-5).then(|| ("en vrac".to_owned(), vrac));
        let mots: Vec<String> =
            formes.into_iter().chain(vrac).map(|(nom, q)| format!("{nom} : {}", m.quantite(r, q))).collect();
        mots.join(", ")
    }

    /// Masse de ce qu'il y a (kg).
    pub fn masse(&self, m: Mots) -> f32 {
        m.masse(&self.totaux().into_iter().collect::<Vec<_>>())
    }

    /// Les conteneurs pleins : leur nombre et leur masse ; dépliés, chacun, puis ses palettes.
    pub fn pleins(&self, m: Mots, ouvert: &impl Fn(Noeud) -> bool) -> Vec<Ligne> {
        let n = emballage::nombre(&self.conteneurs);
        if n == 0 {
            return Vec::new();
        }
        let kilos = |k: &ConteneurVue| k.nombre as f32 * m.masse(&k.contenu);
        // Le serveur n'en décrit pas davantage de sortes.
        let plus = if self.conteneurs.len() >= MAX_CONTENEURS_VUS { " au moins" } else { "" };
        let tous = Ligne {
            noeud: Some((Noeud::Conteneurs, ouvert(Noeud::Conteneurs))),
            ..Ligne::simple(
                format!("{n} conteneur{s} plein{s}{plus}", s = pluriel(n)),
                format!("{} kg", arrondi(self.conteneurs.iter().map(kilos).sum())),
            )
        };
        let mut v = vec![tous];
        if !ouvert(Noeud::Conteneurs) {
            return v;
        }
        for (i, k) in self.conteneurs.iter().enumerate() {
            let quoi = match k.contenu.as_slice() {
                [(r, _)] => m.nom(*r),
                autres => format!("{} ressources", autres.len()),
            };
            let noeud = Noeud::Conteneur(i);
            v.push(Ligne {
                niveau: 1,
                noeud: Some((noeud, ouvert(noeud))),
                ..Ligne::simple(
                    format!("{} conteneur{} : {quoi}", k.nombre, pluriel(k.nombre)),
                    format!("{} kg", arrondi(kilos(k))),
                )
            });
            if ouvert(noeud) {
                v.extend(k.contenu.iter().map(|&(r, q)| {
                    let q = k.nombre as f32 * q;
                    let palettes = m.catalogue.and_then(|c| emballage::compte(c, Colis::Palette, r, q));
                    let nom = palettes.map_or_else(|| m.nom(r), |p| format!("{} · {p}", m.nom(r)));
                    Ligne { niveau: 2, nom, ..m.simple(r, q) }
                }));
            }
        }
        v
    }
}

fn pluriel(n: u32) -> &'static str {
    if n > 1 { "s" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emballage::tests::catalogue;

    fn k(nombre: u32, contenu: &[(u16, f32)]) -> ConteneurVue {
        ConteneurVue { nombre, contenu: contenu.to_vec() }
    }

    /// 2 000 rations dont 1 200 sur palettes et 30 en caisses, 4 murs, et trois conteneurs, dont deux identiques.
    fn contenu() -> Contenu {
        let mut v = Contenu::default();
        let emballes = [EmballeVue { ressource: 2, caisses: 30.0, palettes: 1200.0 }];
        v.ajouter(&[(0, 4.0), (1, 0.0), (2, 2000.0)], &emballes, &[k(2, &[(2, 500.0)]), k(1, &[(0, 1.0), (2, 100.0)])]);
        v
    }

    /// Lignes en « niveau nom = quantité », espaces fines remplacées, le nom d'une ressource réduit à sa clé.
    fn lire(lignes: &[Ligne]) -> Vec<String> {
        let une = |l: &Ligne| {
            let signe = match l.noeud {
                Some((_, true)) => "–",
                Some(_) => "+",
                None => " ",
            };
            format!("{}{signe} {} = {}", l.niveau, l.nom, l.quantite).replace('\u{202f}', " ")
        };
        lignes.iter().map(une).collect()
    }

    /// Tuiles en « nom = quantité (détail) ».
    fn lire_tuiles(v: &[Tuile]) -> Vec<String> {
        v.iter().map(|x| format!("{} = {} ({})", x.nom, x.quantite, x.detail).replace('\u{202f}', " ")).collect()
    }

    #[test]
    fn une_tuile_par_ressource_dit_ses_formes() {
        let (c, t) = (catalogue(), Textes::default());
        let m = Mots { catalogue: Some(&c), textes: &t };
        let v = contenu();
        assert_eq!(
            lire_tuiles(&v.tuiles(m)),
            [
                format!("{} = 5 (1 conteneur : 1, en vrac : 4)", m.nom(0)),
                format!(
                    "{} = 3 100 (3 conteneurs : 1 100, 3 palettes : 1 200, 2 caisses : 30, en vrac : 770)",
                    m.nom(2)
                ),
            ],
            "ce qui est en conteneurs est compté ; une ressource épuisée ne l'est pas"
        );
        assert!(Contenu::default().tuiles(m).is_empty() && Contenu::default().pleins(m, &|_| true).is_empty());
    }

    #[test]
    fn deplie_chaque_conteneur() {
        let (c, t) = (catalogue(), Textes::default());
        let m = Mots { catalogue: Some(&c), textes: &t };
        assert_eq!(lire(&contenu().pleins(m, &|_| false)), ["0+ 3 conteneurs pleins = 5 700 kg"]);
        let attendu = [
            "0– 3 conteneurs pleins = 5 700 kg".to_owned(),
            format!("1– 2 conteneurs : {} = 2 000 kg", m.nom(2)),
            format!("2  {} · 2 palettes = 1 000", m.nom(2)),
            "1– 1 conteneur : 2 ressources = 3 700 kg".to_owned(),
            format!("2  {} = 1", m.nom(0)),
            format!("2  {} · 1 palette = 100", m.nom(2)),
        ];
        assert_eq!(lire(&contenu().pleins(m, &|_| true)), attendu);
        let plein = Contenu { conteneurs: vec![k(1, &[(2, 1.0)]); MAX_CONTENEURS_VUS], ..Contenu::default() };
        assert_eq!(plein.pleins(m, &|_| false)[0].nom, "64 conteneurs pleins au moins");
    }

    #[test]
    fn vehicules_ensemble_et_cales() {
        let t = Textes::default();
        let m = Mots { catalogue: None, textes: &t };
        let mut cargaisons = BTreeMap::new();
        assert_eq!(Contenu::des_vehicules(&[2], &cargaisons), None, "pas encore reçue");
        let porte = |numero, lots| CargaisonVue { numero, lots, emballes: vec![], conteneurs: vec![] };
        cargaisons.insert(2, porte(2, vec![]));
        assert_eq!(Contenu::des_vehicules(&[2], &cargaisons), Some(Contenu::default()), "vide");
        cargaisons.insert(2, porte(2, vec![(0, 4_000.0)]));
        cargaisons.insert(6, porte(6, vec![(0, 500.0)]));
        let v = Contenu::des_vehicules(&[2, 6, 7], &cargaisons).unwrap();
        assert_eq!(lire_tuiles(&v.tuiles(m)), ["ressource 0 = 4 500 ()"]);

        // Les conteneurs identiques de deux navires, ensemble.
        let cale = |numero| CaleVue { numero, conteneurs: vec![k(2, &[(0, 5.0)])], ..CaleVue::default() };
        let mut deux = Contenu::default();
        deux.des_cales(&[1, 2], &[(1, cale(1)), (2, cale(2))].into());
        assert_eq!((deux.conteneurs.as_slice(), &deux.totaux()[&0]), ([k(4, &[(0, 5.0)])].as_slice(), &20.0));
    }
}
