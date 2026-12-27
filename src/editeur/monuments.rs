//! Monuments du mod (B-02, E-01), logique pure : leurs fichiers `monuments/<id>.toml`, lus et réécrits sans perte, ce que
//! le serveur en refuserait, et ceux que le monde montre.
//!
//! Un monument n'est pas un objet du scénario : il vaut pour tous ceux du mod. On l'écrit au centimètre et au dixième de
//! degré, comme le serveur le lit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use beta1_common::affichage::monuments::{BATIMENTS_MAX, Monument};
use beta1_common::catalogue::identifiant_valide;
use beta1_common::geo::ZONES;
use toml_edit::{Array, DocumentMut, Item, Table, Value};

use super::batiments::Touche;
use super::document::{Lieu, ecrire_texte, nombre, remplacer, zone};
use super::fichiers::dossier;

/// Fichier d'un monument neuf.
const NEUF: &str = "# Monument posé avec l'éditeur de scénario (B-02).\n[monument]\n";
/// Tour entier, en dixièmes de degré.
const TOUR: i32 = 3600;

/// Fichier du monument `id` du mod où est le scénario.
pub(super) fn chemin(scenario: &Path, id: &str) -> PathBuf {
    dossier(scenario, "monuments").join(format!("{id}.toml"))
}

/// Mètres, en centimètres.
pub(super) fn centimetres(m: f64) -> i32 {
    (m * 100.0).round() as i32
}

/// Degrés, en dixièmes, dans un tour.
pub(super) fn dixiemes(degres: f64) -> u16 {
    ((degres * 10.0).round() as i32).rem_euclid(TOUR) as u16
}

/// Un monument à la place du bâtiment `b`, posé à cette altitude (m) : il lui reste à prendre un nom et un modèle.
pub(super) fn neuf(b: &Touche, altitude: f32) -> Monument {
    Monument {
        id: String::new(),
        modele: String::new(),
        batiments: vec![b.batiment],
        zone: b.lieu.zone,
        position: [b.lieu.x, b.lieu.y, altitude.into()].map(centimetres),
        cap: 0,
        loin: false,
    }
}

/// Où il est posé.
pub(super) fn lieu(m: &Monument) -> Lieu {
    let [x, y] = [m.position[0], m.position[1]].map(|v| f64::from(v) / 100.0);
    Lieu { zone: m.zone, x, y }
}

/// Habille le bâtiment `b` aussi, ou ne l'habille plus.
pub(super) fn basculer(m: &mut Monument, b: u64) {
    match m.batiments.iter().position(|x| *x == b) {
        Some(k) => {
            m.batiments.remove(k);
        }
        None => m.batiments.push(b),
    }
    ranger(&mut m.batiments);
}

/// Fait du bâtiment `b` le principal : le monument tombe avec lui.
pub(super) fn promouvoir(m: &mut Monument, b: u64) {
    if let Some(k) = m.batiments.iter().position(|x| *x == b) {
        m.batiments.swap(0, k);
        ranger(&mut m.batiments);
    }
}

/// Le principal, puis les autres, croissants.
fn ranger(batiments: &mut [u64]) {
    if let Some(autres) = batiments.get_mut(1..) {
        autres.sort_unstable();
    }
}

/// Le monument `id` que décrit un fichier du mod ; `None` : le fichier décrit autre chose.
fn lire(id: &str, texte: &str) -> Result<Option<Monument>, String> {
    let doc: DocumentMut = texte.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let Some(t) = doc.get("monument").and_then(Item::as_table) else { return Ok(None) };
    Ok(Some(Monument {
        id: id.to_owned(),
        modele: t.get("modele").and_then(Item::as_str).ok_or("modele manquant")?.to_owned(),
        batiments: lire_batiments(t).ok_or("batiments : leurs numéros dans la BD TOPO attendus")?,
        zone: zone(t.get("zone").and_then(Item::as_str).ok_or("zone manquante")?)?,
        position: lire_position(t).ok_or("position = [x, y, altitude] attendue")?,
        cap: lire_cap(t).ok_or("cap manquant")?,
        loin: t.get("loin").and_then(Item::as_bool).unwrap_or(false),
    }))
}

fn lire_batiments(t: &Table) -> Option<Vec<u64>> {
    let a = t.get("batiments")?.as_array()?;
    let mut v = a.iter().map(|x| u64::try_from(x.as_integer()?).ok()).collect::<Option<Vec<u64>>>()?;
    ranger(&mut v);
    Some(v)
}

fn lire_position(t: &Table) -> Option<[i32; 3]> {
    let nombre = |x: &Value| x.as_float().or_else(|| x.as_integer().map(|i| i as f64)).filter(|x| x.is_finite());
    let v = t.get("position")?.as_array()?.iter().map(nombre).collect::<Option<Vec<f64>>>()?;
    Some(<[f64; 3]>::try_from(v).ok()?.map(centimetres))
}

fn lire_cap(t: &Table) -> Option<u16> {
    nombre(t.get("cap")).filter(|x| x.is_finite()).map(dixiemes)
}

/// Le fichier du monument, écrit sur l'`ancien` (vide : aucun) : ce qui n'a pas changé y garde son écriture et ses
/// commentaires.
pub(super) fn texte(m: &Monument, ancien: &str) -> Result<String, String> {
    let depart = if ancien.trim().is_empty() { NEUF } else { ancien };
    let mut doc: DocumentMut = depart.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let t =
        doc.get_mut("monument").and_then(Item::as_table_mut).ok_or("Ce fichier du mod ne décrit pas un monument")?;
    ecrire_texte(t, "modele", Some(&m.modele));
    if lire_batiments(t).as_ref() != Some(&m.batiments) {
        let a: Array = m.batiments.iter().map(|b| *b as i64).collect();
        remplacer(t, "batiments", Value::Array(a));
    }
    ecrire_texte(t, "zone", ZONES.get(usize::from(m.zone)).copied());
    if lire_position(t) != Some(m.position) {
        let a: Array = m.position.iter().map(|x| f64::from(*x) / 100.0).collect();
        remplacer(t, "position", Value::Array(a));
    }
    if lire_cap(t) != Some(m.cap) {
        remplacer(t, "cap", Value::from(f64::from(m.cap) / 10.0));
    }
    match (m.loin, t.get("loin").and_then(Item::as_bool)) {
        (true, Some(true)) => {}
        (true, _) => remplacer(t, "loin", Value::from(true)),
        (false, _) => {
            t.remove("loin");
        }
    }
    Ok(doc.to_string())
}

/// Les monuments du mod où est le scénario, par identifiant, et les fichiers qu'on n'a pas su lire.
pub(super) fn du_mod(scenario: &Path) -> (BTreeMap<String, Monument>, Vec<String>) {
    let (mut lus, mut illisibles) = (BTreeMap::new(), Vec::new());
    let Ok(fichiers) = std::fs::read_dir(dossier(scenario, "monuments")) else { return (lus, illisibles) };
    let chemins = fichiers.filter_map(|f| Some(f.ok()?.path()));
    for chemin in chemins.filter(|c| c.extension().is_some_and(|e| e == "toml")) {
        let Some(id) = chemin.file_stem().and_then(|s| s.to_str()) else { continue };
        match std::fs::read_to_string(&chemin).map_err(|e| e.to_string()).and_then(|t| lire(id, &t)) {
            Ok(Some(m)) => {
                lus.insert(id.to_owned(), m);
            }
            Ok(None) => {}
            Err(e) => illisibles.push(format!("{id}.toml : {e}")),
        }
    }
    illisibles.sort();
    (lus, illisibles)
}

/// Ceux que le monde montre : ceux du serveur, puis ceux du mod, qui les remplacent à identifiant égal, puis celui qu'on
/// règle, dès qu'il a un modèle.
pub(super) fn montres(
    serveur: &[Monument],
    du_mod: &BTreeMap<String, Monument>,
    en_main: Option<&Monument>,
) -> Vec<Monument> {
    let regle = en_main.filter(|m| !m.modele.is_empty() && !m.batiments.is_empty());
    let tous = serveur.iter().chain(du_mod.values()).chain(regle);
    let par_id: BTreeMap<&str, &Monument> = tous.map(|m| (m.id.as_str(), m)).collect();
    par_id.into_values().cloned().collect()
}

/// Ce qui manque à un monument, ou pourquoi le serveur le refuserait ; `autres` : ceux qu'il aura à côté de lui.
pub(super) fn refus(m: &Monument, autres: &[Monument]) -> Option<String> {
    if !identifiant_valide(&m.id) {
        return Some("Il lui faut un identifiant, en minuscules, chiffres et tirets".to_owned());
    }
    if m.modele.is_empty() {
        return Some("Il lui faut un modèle".to_owned());
    }
    if m.batiments.is_empty() {
        return Some("Il n'habille aucun bâtiment".to_owned());
    }
    if m.batiments.len() > BATIMENTS_MAX {
        return Some(format!("{} bâtiments : {BATIMENTS_MAX} au plus", m.batiments.len()));
    }
    for o in autres.iter().filter(|o| o.id != m.id) {
        if let Some(b) = m.batiments.iter().find(|b| o.batiments.contains(b)) {
            return Some(format!("Le bâtiment {b} est déjà habillé par « {} »", o.id));
        }
    }
    (!m.valide()).then(|| "Altitude hors des bornes".to_owned())
}

#[cfg(test)]
pub(super) mod tests {
    use beta1_common::geo::TileId;

    use super::*;

    const FICHIER: &str = "#:schema ../../../schema/objet.schema.json
# Château de Chambord : le donjon, puis l'enceinte.
[monument]
modele = \"chambord\"
batiments = [321896007, 321896006] # le donjon d'abord
zone = \"LAMB93\"
position = [588602.8, 6725031.2, 77.6]
cap = 49.7
";

    pub(in crate::editeur) fn touche(batiment: u64) -> Touche {
        let lieu = Lieu { zone: 0, x: 588_600.0, y: 6_725_000.0 };
        Touche { tile: TileId { ix: 588, iy: 6724 }, batiment, lieu, fiche: Vec::new() }
    }

    fn chambord() -> Monument {
        lire("chambord", FICHIER).unwrap().unwrap()
    }

    #[test]
    fn lu_et_reecrit_sans_perte() {
        let mut m = chambord();
        assert!(m.valide());
        assert_eq!((m.position, m.cap, m.loin), ([58_860_280, 672_503_120, 7_760], 497, false));
        assert_eq!(texte(&m, FICHIER).as_deref(), Ok(FICHIER));
        // Tourné et visible de loin : le reste ne bouge pas, commentaires compris.
        (m.cap, m.loin) = (dixiemes(-10.0), true);
        let t = texte(&m, FICHIER).unwrap();
        assert_eq!(t, FICHIER.replace("cap = 49.7\n", "cap = 350.0\nloin = true\n"));
        assert_eq!(lire("chambord", &t), Ok(Some(m)));
        // Un fichier qui décrit autre chose n'est ni lu, ni écrasé.
        assert_eq!(lire("x", "[plan]\nconstructions = []\n"), Ok(None));
        assert!(texte(&chambord(), "[plan]\n").is_err());
        for faux in ["cap = 49.7", "position = [588602.8, 6725031.2, 77.6]", "zone = \"LAMB93\""] {
            assert!(lire("chambord", &FICHIER.replace(faux, "")).is_err(), "{faux}");
        }
    }

    #[test]
    fn pose_a_la_place_d_un_batiment() {
        let mut m = neuf(&touche(7), 80.123);
        assert_eq!(m.position, [58_860_000, 672_500_000, 8_012]);
        assert_eq!((lieu(&m), refus(&m, &[]).is_some()), (touche(7).lieu, true));
        (m.id, m.modele) = ("chateau".into(), "essai:chateau".into());
        assert_eq!(refus(&m, &[]), None);
        // D'autres bâtiments ; le premier reste le principal, sauf si l'on en décide autrement.
        for b in [9, 3, 5] {
            basculer(&mut m, b);
        }
        assert_eq!(m.batiments, [7, 3, 5, 9]);
        promouvoir(&mut m, 5);
        assert_eq!(m.batiments, [5, 3, 7, 9]);
        basculer(&mut m, 5);
        assert_eq!(m.batiments, [3, 7, 9]);
        let t = texte(&m, "").unwrap();
        assert!(t.starts_with(NEUF) && t.contains("batiments = [3, 7, 9]") && !t.contains("loin"), "{t}");
        assert_eq!(lire("chateau", &t), Ok(Some(m)));
    }

    #[test]
    fn montres_et_refuses() {
        let (serveur, mut m) = ([chambord()], neuf(&touche(7), 0.0));
        let mut du_mod = BTreeMap::new();
        assert_eq!(montres(&serveur, &du_mod, Some(&m)), serveur, "sans modèle, rien à montrer");
        m.modele = "chateau".into();
        assert_eq!(montres(&serveur, &du_mod, Some(&m)).len(), 2);
        // Celui du mod prend la place de celui du serveur ; celui qu'on règle, la sienne.
        let tourne = Monument { cap: 0, ..chambord() };
        du_mod.insert("chambord".to_owned(), tourne.clone());
        assert_eq!(montres(&serveur, &du_mod, None), [tourne]);
        m.id = "chambord".into();
        assert_eq!(montres(&serveur, &du_mod, Some(&m)), [m.clone()]);
        // Un bâtiment n'est que dans un monument ; le sien ne compte pas.
        assert_eq!(refus(&chambord(), &serveur), None);
        let double = Monument { id: "autre".into(), ..chambord() };
        assert!(refus(&double, &serveur).unwrap().contains("« chambord »"));
        assert!(refus(&Monument { batiments: Vec::new(), ..chambord() }, &[]).is_some());
        assert!(refus(&Monument { position: [0, 0, 2_000_000], ..chambord() }, &[]).is_some());
    }
}
