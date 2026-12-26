//! Bâtiments du scénario (B-02, G-06), logique pure : ceux qu'il ajoute, écrits en WGS84, ceux de la BD TOPO qu'il
//! retire ou endommage, et ce que le serveur en refuserait au démarrage.
//!
//! Le contour d'un ajout vient du même calcul qu'au serveur (`beta1_common::catalogue::contour`) : l'éditeur montre
//! ce que la partie montrera.

use std::collections::BTreeMap;

use beta1_common::catalogue::{BatimentAjoute, BatimentDesigne, Batiments, contour, contour_valide};
use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie::{Geo, projection, zone_de};
use beta1_common::protocol::{BATIMENT_EFFONDRE, BATIMENT_EVENTRE, BATIMENT_VITRES};
use beta1_common::surcharges::AJOUTE;
use beta1_common::tile::codes::{BUILDING_NATURES, USAGES, code, label};
use beta1_common::tile::sections::Building;
use toml_edit::{Array, Item, Table, Value};

use super::document::{
    Detail, Document, Id, Lieu, Objet, ecrire_entier, ecrire_optionnel, ecrire_texte, entier, lieu_de, nombre, pos_de,
    remplacer, texte,
};

/// Nature et usage d'un bâtiment dont le fichier ne les dit pas.
const NATURE: &str = "Indifférenciée";
const USAGE: &str = "Indifférencié";

/// Dégâts de départ proposés : ce qu'on en voit, et la part de barre de vie que perd le bâtiment.
pub const DEGATS: [(&str, f64); 3] = [("Vitres soufflées", 0.25), ("Toit arraché", 0.5), ("Effondré", 1.0)];

/// Ce qu'on voit d'un bâtiment qui a perdu cette part de sa barre de vie.
pub fn degats(part: f64) -> &'static str {
    DEGATS.iter().rev().find(|(_, seuil)| part >= *seuil).map_or("Dégâts invisibles", |(nom, _)| nom)
}

/// Emprise d'un bâtiment ajouté.
#[derive(Debug, Clone, PartialEq)]
pub enum Forme {
    /// Longueur dans le sens du cap, largeur en travers (m).
    Rectangle([f64; 2]),
    /// Sommets, en m depuis le centre : [à droite du cap, devant].
    Contour(Vec<[f64; 2]>),
}

/// Un bâtiment que la BD TOPO n'a pas.
#[derive(Debug, Clone, PartialEq)]
pub struct Batiment {
    pub forme: Forme,
    /// Côté de la porte (0 : la façade d'un rectangle, puis la gauche, l'arrière, la droite).
    pub porte: u8,
    /// Hauteur des murs, puis du toit (m).
    pub hauteur: f64,
    pub toit: f64,
    pub etages: u8,
    pub logements: u16,
    /// Nature et usage, au sens de la BD TOPO.
    pub nature: String,
    pub usage: String,
    /// Construction légère : on n'y entre pas.
    pub leger: bool,
    /// Part de sa barre de vie perdue au départ.
    pub degats: f64,
}

impl Batiment {
    fn neuf(forme: [f64; 2], [hauteur, toit]: [f64; 2], etages: u8, nature: &str, usage: &str) -> Batiment {
        Batiment {
            forme: Forme::Rectangle(forme),
            porte: 0,
            hauteur,
            toit,
            etages,
            logements: 0,
            nature: nature.into(),
            usage: usage.into(),
            leger: false,
            degats: 0.0,
        }
    }

    /// Ceux que propose la palette, à retoucher une fois posés.
    pub fn modeles() -> [(&'static str, Batiment); 4] {
        let maison = Batiment { logements: 1, ..Batiment::neuf([9.0, 12.0], [5.5, 3.0], 2, NATURE, "Résidentiel") };
        let immeuble =
            Batiment { logements: 16, ..Batiment::neuf([12.0, 30.0], [12.0, 0.0], 4, NATURE, "Résidentiel") };
        [
            ("Maison", maison),
            ("Immeuble", immeuble),
            ("Hangar", Batiment::neuf([40.0, 25.0], [7.0, 2.0], 1, BUILDING_NATURES[1], "Industriel")),
            ("Blockhaus", Batiment::neuf([10.0, 14.0], [3.0, 0.0], 1, "Fort, blockhaus, casemate", USAGE)),
        ]
    }

    /// Ses sommets, en m depuis le centre, [à droite du cap, devant] ; le premier côté d'un rectangle est la façade.
    pub fn sommets(&self) -> Vec<[f64; 2]> {
        match &self.forme {
            Forme::Rectangle(cotes) => {
                let [l, t] = cotes.map(|c| c / 2.0);
                vec![[t, l], [-t, l], [-t, -l], [t, -l]]
            }
            Forme::Contour(v) => v.clone(),
        }
    }

    /// Ce qu'il est, en un mot : sa nature, sinon son usage.
    pub fn genre(&self) -> &str {
        match (self.nature.as_str(), self.usage.as_str()) {
            (NATURE, USAGE) => "",
            (NATURE, usage) => usage,
            (nature, _) => nature,
        }
    }

    /// Nature et usage que la BD TOPO ne connaît pas.
    pub fn inconnus(&self) -> Vec<String> {
        let mut v = Vec::new();
        for (champ, x, connus) in [("nature", &self.nature, BUILDING_NATURES), ("usage", &self.usage, USAGES)] {
            if !connus.contains(&x.as_str()) {
                v.push(format!("{champ} « {x} »"));
            }
        }
        v
    }

    pub(super) fn lire(t: &Table) -> Result<Batiment, String> {
        let forme = match (nombre(t.get("longueur")), nombre(t.get("largeur"))) {
            (Some(l), Some(largeur)) => Forme::Rectangle([l, largeur]),
            _ => Forme::Contour(lire_contour(t)?),
        };
        Ok(Batiment {
            forme,
            porte: petit(t, "porte", 0)?,
            hauteur: nombre(t.get("hauteur")).ok_or("hauteur manquante")?,
            toit: nombre(t.get("toit")).unwrap_or(0.0),
            etages: petit(t, "etages", 1)?,
            logements: entier(t, "logements")?.unwrap_or(0),
            nature: texte(t, "nature")?.unwrap_or_else(|| NATURE.into()),
            usage: texte(t, "usage")?.unwrap_or_else(|| USAGE.into()),
            leger: t.get("leger").and_then(Item::as_bool).unwrap_or(false),
            degats: nombre(t.get("degats")).unwrap_or(0.0),
        })
    }

    /// Écrit ce qui le distingue ; ce que le serveur prend par défaut n'est pas écrit.
    pub(super) fn ecrire(&self, t: &mut Table) {
        let sauf = |v: &str, defaut: &str| (v != defaut).then(|| v.to_owned());
        match &self.forme {
            Forme::Rectangle([l, largeur]) => {
                t.remove("contour");
                ecrire_optionnel(t, "longueur", Some(*l));
                ecrire_optionnel(t, "largeur", Some(*largeur));
            }
            Forme::Contour(v) => {
                t.remove("longueur");
                t.remove("largeur");
                if lire_contour(t).as_ref() != Ok(v) {
                    let a: Array = v.iter().map(|p| Value::Array(p.iter().copied().collect())).collect();
                    remplacer(t, "contour", Value::Array(a));
                }
            }
        }
        ecrire_entier(t, "porte", u16::from(self.porte));
        ecrire_optionnel(t, "hauteur", Some(self.hauteur));
        ecrire_optionnel(t, "toit", (self.toit > 0.0).then_some(self.toit));
        ecrire_entier(t, "etages", if self.etages == 1 { 0 } else { u16::from(self.etages) });
        ecrire_entier(t, "logements", self.logements);
        ecrire_texte(t, "nature", sauf(&self.nature, NATURE).as_deref());
        ecrire_texte(t, "usage", sauf(&self.usage, USAGE).as_deref());
        if !self.leger {
            t.remove("leger");
        } else if t.get("leger").and_then(Item::as_bool) != Some(true) {
            remplacer(t, "leger", Value::from(true));
        }
        ecrire_optionnel(t, "degats", (self.degats > 0.0).then_some(self.degats));
    }
}

/// Entier de 0 à 255 d'une table ; `defaut` s'il n'y est pas.
fn petit(t: &Table, cle: &str, defaut: u8) -> Result<u8, String> {
    let n = entier(t, cle)?.unwrap_or(u16::from(defaut));
    u8::try_from(n).map_err(|_| format!("{cle} : un entier de 0 à 255 attendu"))
}

fn lire_contour(t: &Table) -> Result<Vec<[f64; 2]>, String> {
    let erreur = || "longueur et largeur, ou contour = [[droite, devant], …], attendus".to_owned();
    let point = |v: &Value| {
        let mut p = v.as_array()?.iter().map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64)));
        Some([p.next()??, p.next()??])
    };
    let a = t.get("contour").and_then(Item::as_array).ok_or_else(erreur)?;
    a.iter().map(point).collect::<Option<_>>().ok_or_else(erreur)
}

/// Dix-millionièmes de degré : environ un centimètre.
const ARRONDI_DEGRES: f64 = 1e7;

/// Point géographique d'un lieu, tel qu'on l'écrit.
fn geo_de(l: Lieu) -> Option<Geo> {
    let g = projection(l.zone)?.inverse([l.x, l.y]);
    let arrondi = |x: f64| (x * ARRONDI_DEGRES).round() / ARRONDI_DEGRES;
    Some(Geo { lat: arrondi(g.lat), lon: arrondi(g.lon) })
}

/// Lieu d'un bâtiment ajouté, dans la projection du territoire où il tombe.
pub(super) fn lire_lieu(t: &Table) -> Result<Lieu, String> {
    let degres = |cle: &str| nombre(t.get(cle)).filter(|x| x.is_finite()).ok_or_else(|| format!("{cle} manquante"));
    let g = Geo { lat: degres("latitude")?, lon: degres("longitude")? };
    let zone = zone_de(g).ok_or("hors des territoires")?;
    let [x, y] = projection(zone).ok_or("hors des territoires")?.avant(g);
    Ok(Lieu { zone, x, y })
}

/// Écrit le lieu d'un bâtiment ajouté ; `None` hors des territoires.
pub(super) fn ecrire_lieu(t: &mut Table, l: Lieu) -> Option<()> {
    let g = geo_de(l)?;
    zone_de(g)?;
    remplacer(t, "latitude", Value::from(g.lat));
    remplacer(t, "longitude", Value::from(g.lon));
    Some(())
}

/// Contour d'un bâtiment ajouté en `lieu`, sur le sol, au cap `cap` (degrés depuis le nord géographique).
pub fn emprise(lieu: Lieu, cap: f64, b: &Batiment) -> Option<Vec<Pos>> {
    let (tile, points) = contour(geo_de(lieu)?, cap, &b.sommets())?;
    let centre = Pos { tile, local: [0.0; 2] };
    Some(points.iter().map(|p| centre.offset(p.map(|v| v as f32 / 16.0))).collect())
}

/// Le bâtiment ajouté `b`, comme le serveur le lit ; sinon, pourquoi il le refuse.
fn ajoute(o: &Objet, b: &Batiment) -> Result<BatimentAjoute, &'static str> {
    let (tile, contour) =
        geo_de(o.lieu).and_then(|g| contour(g, o.cap, &b.sommets())).ok_or("Bâtiment hors des territoires")?;
    if !contour_valide(&contour) {
        return Err("Contour croisé, trop petit ou trop étendu");
    }
    if usize::from(b.porte) >= contour.len() {
        return Err("Porte sur un côté qu'il n'a pas");
    }
    if !(1.0..=300.0).contains(&b.hauteur) || !(0.0..=100.0).contains(&b.toit) || !(1..=100).contains(&b.etages) {
        return Err("Hauteur ou étages hors des bornes");
    }
    let dm = |m: f64| (m * 10.0).round() as u16;
    Ok(BatimentAjoute {
        tile,
        contour,
        porte: b.porte,
        nature: code(BUILDING_NATURES, &b.nature),
        usage: code(USAGES, &b.usage),
        leger: b.leger,
        hauteur_dm: dm(b.hauteur),
        toit_dm: dm(b.toit),
        etages: b.etages,
        logements: b.logements,
        perte: perte(b.degats),
    })
}

/// Barre de vie perdue (sur 255) d'une part de dégâts.
fn perte(part: f64) -> u8 {
    (part * 255.0).round() as u8
}

/// Ce qu'on voit d'un bâtiment qui a perdu `perte` de sa barre de vie : les seuils du serveur.
fn etat(perte: u8) -> u8 {
    match perte {
        u8::MAX => BATIMENT_EFFONDRE,
        128.. => BATIMENT_EVENTRE,
        64.. => BATIMENT_VITRES,
        _ => 0,
    }
}

/// Le bâtiment de la BD TOPO auquel tient un objet.
fn designe(o: &Objet) -> Option<BatimentDesigne> {
    Some(BatimentDesigne { tile: pos_de(o.lieu)?.tile, batiment: o.detail.batiment()? })
}

/// Ce que le scénario ouvert change aux bâtiments, et ses bâtiments ajoutés dans l'ordre où le jeu les numérote ;
/// ceux que le serveur refuserait n'y sont pas.
pub fn changements(doc: &Document) -> (Batiments, Vec<Id>) {
    let (mut v, mut ajoutes) = (Batiments::default(), Vec::new());
    for o in doc.objets() {
        match &o.detail {
            Detail::Batiment(b) => {
                if let Ok(b) = ajoute(o, b) {
                    v.ajoutes.push(b);
                    ajoutes.push(o.id);
                }
            }
            Detail::Retrait { .. } => v.supprimes.extend(designe(o)),
            Detail::Degats { part, .. } => v.endommages.extend(designe(o).map(|b| (b, perte(*part).max(1)))),
            _ => {}
        }
    }
    (v, ajoutes)
}

/// Bâtiments que le serveur refuserait au démarrage, et pourquoi.
pub fn refus(doc: &Document) -> BTreeMap<Id, &'static str> {
    let mut v = BTreeMap::new();
    let mut deja: BTreeMap<BatimentDesigne, Id> = BTreeMap::new();
    for o in doc.objets() {
        match &o.detail {
            Detail::Batiment(b) => v.extend(ajoute(o, b).err().map(|r| (o.id, r))),
            Detail::Retrait { .. } | Detail::Degats { .. } => {
                let Some(b) = designe(o) else { continue };
                // Les retraits d'abord, comme les genres du document.
                let Some(d) = deja.get(&b) else {
                    deja.insert(b, o.id);
                    continue;
                };
                let deux_fois = d.genre == o.id.genre;
                v.insert(o.id, if deux_fois { "Bâtiment déjà dans la liste" } else { "Bâtiment retiré par ailleurs" });
            }
            _ => {}
        }
    }
    v
}

/// États visibles des bâtiments `bats` d'une tile dont `endommages` ont perdu une part de leur barre de vie.
pub fn etats(bats: &[Building], endommages: &[(u64, u8)]) -> Vec<u8> {
    let perte = |b: &Building| endommages.binary_search_by_key(&b.id, |x| x.0).map_or(0, |k| endommages[k].1);
    bats.iter().map(|b| etat(perte(b))).collect()
}

/// Un bâtiment qu'on désigne dans le monde, qu'aucun objet du scénario ne change encore.
#[derive(Debug, Clone, PartialEq)]
pub struct Touche {
    pub tile: TileId,
    pub batiment: u64,
    /// Son milieu, ramené dans la tile qui le range : c'est par elle que le serveur le trouve.
    pub lieu: Lieu,
    /// Ce qu'en dit la BD TOPO.
    pub fiche: Vec<(&'static str, String)>,
}

impl Touche {
    /// Le bâtiment `b` de la tile `tile` ; `None` pour un bâtiment ajouté, que la BD TOPO n'a pas.
    pub fn new(tile: TileId, b: &Building) -> Option<Touche> {
        if b.id >= AJOUTE {
            return None;
        }
        let r = b.polygons.first()?.first()?;
        let n = r.len().max(1) as f32;
        // Un peu en deçà du bord : les coordonnées s'écrivent au centimètre.
        let milieu = |k: usize| (r.iter().map(|p| p[k]).sum::<f32>() / n).clamp(-499.9, 499.9);
        let mut fiche = vec![("Numéro", b.id.to_string())];
        fiche.extend(label(BUILDING_NATURES, b.nature).filter(|n| *n != NATURE).map(|n| ("Nature", n.to_owned())));
        fiche.extend(label(USAGES, b.usage1).map(|u| ("Usage", u.to_owned())));
        fiche.extend(b.height_dm.map(|h| ("Hauteur", format!("{:.1} m", h as f32 / 10.0).replace('.', ","))));
        fiche.extend(b.floors.map(|e| ("Étages", e.to_string())));
        let lieu = lieu_de(Pos { tile, local: [milieu(0), milieu(1)] });
        Some(Touche { tile, batiment: b.id, lieu, fiche })
    }
}

/// L'objet du scénario qui change ce bâtiment du monde, ou qui l'a posé ; `ajoutes` : ses bâtiments ajoutés
/// ([`changements`]), numérotés après ceux des mods (`des_mods`).
pub fn objet_de(doc: &Document, ajoutes: &[Id], des_mods: usize, (tile, batiment): (TileId, u64)) -> Option<Id> {
    if let Some(rang) = batiment.checked_sub(AJOUTE) {
        let id = *ajoutes.get(usize::try_from(rang).ok()?.checked_sub(des_mods)?)?;
        return doc.objet(id).map(|o| o.id);
    }
    let cible = Some(BatimentDesigne { tile, batiment });
    doc.objets().iter().find(|o| o.detail.batiment().is_some() && designe(o) == cible).map(|o| o.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::document::{Genre, SCENARIO_VIDE};

    /// Le bourg de Lampaul.
    const ICI: Lieu = Lieu { zone: 0, x: 102_450.0, y: 6_848_000.0 };

    const SCENARIO: &str = r#"[scenario]
graine = 1

# La capitainerie, absente de la BD TOPO.
[[scenario.batiments.ajoutes]]
latitude = 48.4567
longitude = -5.0963
cap = 90.0 # vers l'est
longueur = 8.0
largeur = 12.0
hauteur = 6.0

[[scenario.batiments.supprimes]]
zone = "LAMB93"
x = 102300.0
y = 6848100.0
batiment = 301499771

[[scenario.batiments.endommages]]
zone = "LAMB93"
x = 102350.0
y = 6848150.0
batiment = 301499772
degats = 0.6

[[scenario.poches]]
zone = "LAMB93"
x = 102350.0
y = 6848150.0
nom = "Mairie"
batiment = 301499773
survivants = 40
stocks = { "eau-potable" = 100.0 }
"#;

    fn genres(doc: &Document) -> Vec<Genre> {
        doc.objets().iter().map(|o| o.id.genre).collect()
    }

    #[test]
    fn lus_et_reecrits_sans_perte() {
        let mut doc = Document::lire(SCENARIO).unwrap();
        assert_eq!(doc.texte(), SCENARIO);
        assert_eq!(genres(&doc), [Genre::Batiment, Genre::Retrait, Genre::Degats, Genre::Poche]);
        let o = doc.objets()[0].clone();
        assert_eq!((o.lieu.zone, o.cap), (0, 90.0));
        // Déplacé de 10 m vers l'est : seules ses coordonnées changent.
        doc.deplacer(o.id, Lieu { x: o.lieu.x + 10.0, ..o.lieu }).unwrap();
        let q = &doc.objets()[0];
        assert!((q.lieu.x - o.lieu.x - 10.0).abs() < 0.02 && (q.lieu.y - o.lieu.y).abs() < 0.02, "{:?}", q.lieu);
        assert_eq!(q.detail, o.detail);
        let texte = doc.texte();
        assert!(texte.contains("# La capitainerie") && texte.contains("cap = 90.0 # vers l'est"), "{texte}");
        // Ce qui tient à la BD TOPO ne bouge pas.
        let retrait = doc.objets()[1].id;
        assert!(doc.deplacer(retrait, ICI).is_err() && doc.tourner(retrait, 10.0).is_err());
    }

    #[test]
    fn poses_puis_retires() {
        let mut doc = Document::lire(SCENARIO_VIDE).unwrap();
        for (_, b) in Batiment::modeles() {
            let id = doc.ajouter(ICI, &Detail::Batiment(Box::new(b.clone()))).unwrap();
            assert_eq!(doc.objet(id).map(|o| o.detail.clone()), Some(Detail::Batiment(Box::new(b))));
        }
        let texte = doc.texte();
        assert!(texte.contains("[[scenario.batiments.ajoutes]]") && !texte.contains("[scenario.batiments]"), "{texte}");
        // Ce que le serveur prend par défaut n'est pas écrit.
        assert!(!texte.contains("degats") && !texte.contains("porte") && !texte.contains("leger"), "{texte}");
        assert_eq!(Document::lire(&texte).unwrap().objets(), doc.objets());
        for _ in Batiment::modeles() {
            doc.supprimer(Id { genre: Genre::Batiment, rang: 0 }).unwrap();
        }
        assert_eq!(doc.texte(), SCENARIO_VIDE, "plus rien, pas même leur table");
    }

    #[test]
    fn un_contour_se_garde() {
        let contour = "contour = [[0, 0], [10, 0], [0, 10]] # en triangle";
        let texte = SCENARIO.replace("longueur = 8.0\nlargeur = 12.0", contour);
        let mut doc = Document::lire(&texte).unwrap();
        let o = doc.objets()[0].clone();
        let Detail::Batiment(mut b) = o.detail else { panic!("{:?}", o.detail) };
        assert_eq!(b.sommets(), [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]);
        b.etages = 3;
        doc.modifier(o.id, &Detail::Batiment(b)).unwrap();
        assert!(doc.texte().contains(contour) && doc.texte().contains("etages = 3"), "{}", doc.texte());
    }

    #[test]
    fn changements_et_refus() {
        let mut doc = Document::lire(SCENARIO).unwrap();
        let (v, ajoutes) = changements(&doc);
        assert_eq!((v.ajoutes.len(), ajoutes.len()), (1, 1));
        assert_eq!((v.supprimes[0].batiment, v.endommages[0]), (301_499_771, (v.endommages[0].0, 153)));
        assert!(refus(&doc).is_empty());
        // Façade à l'est : les deux premiers sommets sont les plus à l'est, à 4 m du centre.
        let o = &doc.objets()[0];
        let Detail::Batiment(b) = &o.detail else { panic!("{:?}", o.detail) };
        let coins = emprise(o.lieu, o.cap, b).unwrap();
        let est: Vec<f32> = coins.iter().map(|p| pos_de(o.lieu).unwrap().vector_to(*p)[0]).collect();
        assert!(est[0] > 3.0 && est[1] > 3.0 && est[2] < -3.0 && est[3] < -3.0, "{est:?}");

        // Trop petit : ni montré, ni accepté. Retiré et endommagé, ou deux fois : non plus.
        let petit = Batiment { forme: Forme::Rectangle([0.0, 12.0]), ..(**b).clone() };
        let mauvais = doc.ajouter(ICI, &Detail::Batiment(Box::new(petit))).unwrap();
        let (retire, abime) = (doc.objets()[2].clone(), 301_499_771);
        let double = doc.ajouter(retire.lieu, &retire.detail).unwrap();
        let aussi = doc.ajouter(retire.lieu, &Detail::Degats { batiment: abime, part: 1.0 }).unwrap();
        assert_eq!(refus(&doc).into_keys().collect::<Vec<_>>(), [mauvais, double, aussi]);
        assert_eq!(changements(&doc).1, [Id { genre: Genre::Batiment, rang: 0 }]);
    }

    #[test]
    fn un_batiment_designe() {
        use crate::batiments::tests::{bat, rect};
        let doc = Document::lire(SCENARIO).unwrap();
        let tile = pos_de(ICI).unwrap().tile;
        let ajoutes = changements(&doc).1;
        let objet = |id| objet_de(&doc, &ajoutes, 2, (tile, id)).map(|i| i.genre);
        assert_eq!(
            [301_499_771, 301_499_772, 301_499_773].map(objet),
            [Some(Genre::Retrait), Some(Genre::Degats), Some(Genre::Poche)]
        );
        // Le premier du scénario vient après les deux des mods.
        assert_eq!((objet(AJOUTE + 1), objet(AJOUTE + 2), objet(AJOUTE + 3)), (None, Some(Genre::Batiment), None));
        assert_eq!(objet(5), None);
        // À cheval sur le bord de sa tile : son lieu y reste.
        let t = Touche::new(tile, &bat(5, rect(495.0, 0.0, 30.0, 10.0))).unwrap();
        assert_eq!(pos_de(t.lieu).unwrap().tile, tile);
        assert!(Touche::new(tile, &bat(AJOUTE, rect(0.0, 0.0, 30.0, 10.0))).is_none());
    }

    #[test]
    fn etats_visibles() {
        use crate::batiments::tests::{bat, rect};
        let bats = [1, 2, 3, 4].map(|id| bat(id, rect(0.0, 0.0, 10.0, 10.0)));
        let pertes: Vec<(u64, u8)> = (1..).zip(DEGATS.map(|(_, part)| perte(part))).collect();
        assert_eq!(etats(&bats, &pertes), [BATIMENT_VITRES, BATIMENT_EVENTRE, BATIMENT_EFFONDRE, 0]);
        assert_eq!(
            [0.1, 0.3, 0.99, 1.0].map(degats),
            ["Dégâts invisibles", "Vitres soufflées", "Toit arraché", "Effondré"]
        );
    }
}
