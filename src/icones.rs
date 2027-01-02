//! Icônes de l'interface (`icones/<categorie>/<id>.png` de la publication d'assets,
//! provisoires de beta1-assets en attendant les vraies) : ordres, catégories de lieux,
//! couches de la carte. Un nœud [`Icone`] demande la sienne à son apparition ; il ne prend
//! aucune place jusqu'à son arrivée, ni pour de bon si elle manque à la publication
//! (publication d'avant les icônes) : l'interface reste celle d'avant, en texte.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;

use crate::donnees::DonneesRes;
use crate::reseau::Requetes;

/// Taille maximale d'une icône reçue (octets) et de son côté (px).
const OCTETS_MAX: usize = 1 << 20;
const COTE_MAX: u32 = 256;

/// Icône d'un nœud d'image : `<categorie>/<id>` dans `icones/` de la publication.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Icone(pub String);

impl Icone {
    pub fn de(categorie: &str, id: &str) -> Icone {
        Icone(format!("{categorie}/{id}"))
    }
}

/// Un nœud d'image de `cote` pixels pour l'icône `<categorie>/<id>`, sans place jusqu'à son
/// arrivée.
pub(crate) fn noeud(categorie: &str, id: &str, cote: f32) -> impl Bundle {
    (
        Icone::de(categorie, id),
        ImageNode::default(),
        Node { width: px(cote), height: px(cote), display: Display::None, ..default() },
    )
}

#[derive(Resource, Default)]
pub(crate) struct IconesRes {
    /// Icônes : reçue (`Some(Some)`), absente (`Some(None)`), demandée (`None`).
    recues: HashMap<String, Option<Handle<Image>>>,
    noms: Vec<String>,
}

#[derive(Clone, Copy)]
struct ReqIcone(usize);

pub struct IconesPlugin;

impl Plugin for IconesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IconesRes>().insert_non_send(Requetes::<ReqIcone>::new()).add_systems(Update, charger);
    }
}

/// Chemin d'icône sûr : `<categorie>/<id>`, chacun en `[a-z0-9-]`.
fn sur(chemin: &str) -> bool {
    let Some((c, i)) = chemin.split_once('/') else { return false };
    [c, i].iter().all(|x| {
        !x.is_empty() && x.len() <= 64 && x.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-')
    })
}

/// Image d'une icône reçue : un PNG de taille raisonnable, en pixels nets.
fn decoder(octets: &[u8]) -> Result<Image, String> {
    if octets.len() > OCTETS_MAX {
        return Err(format!("{} octets", octets.len()));
    }
    let image = Image::from_buffer(
        octets,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::nearest(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|e| format!("{e:?}"))?;
    let s = image.size();
    if s.x > COTE_MAX || s.y > COTE_MAX {
        return Err(format!("{} × {} px", s.x, s.y));
    }
    Ok(image)
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqIcone>>,
    mut r: ResMut<IconesRes>,
    mut images: ResMut<Assets<Image>>,
    mut noeuds: Query<(&Icone, &mut ImageNode, &mut Node)>,
) {
    let r = &mut *r;
    if let Some(p) = &donnees.0.publications {
        for (icone, ..) in &noeuds {
            if r.recues.contains_key(&icone.0) || r.noms.contains(&icone.0) {
                continue;
            }
            if sur(&icone.0) {
                requetes.get_en_file(ReqIcone(r.noms.len()), &p.url_assets(&format!("icones/{}.png", icone.0)));
                r.noms.push(icone.0.clone());
            } else {
                r.recues.insert(icone.0.clone(), None);
            }
        }
    }
    for (ReqIcone(k), rep) in requetes.drain() {
        let Some(nom) = r.noms.get(k).cloned() else { continue };
        let image = match rep.map_err(|e| format!("{e:?}")).and_then(|o| decoder(&o.octets)) {
            Ok(i) => Some(images.add(i)),
            Err(_) => None,
        };
        r.recues.insert(nom, image);
    }
    for (icone, mut img, mut node) in &mut noeuds {
        let (image, display) = match r.recues.get(&icone.0) {
            Some(Some(h)) => (Some(h), Display::Flex),
            _ => (None, Display::None),
        };
        if let Some(h) = image
            && img.image != *h
        {
            img.image = h.clone();
        }
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins_surs() {
        assert!(sur("ordres/deplacer") && sur("lieux/eau-potable"));
        assert!(!sur("../x") && !sur("ordres") && !sur("ordres/a/b") && !sur("Ordres/x"));
    }

    #[test]
    fn refuse_ce_qui_n_est_pas_une_icone() {
        assert!(decoder(b"pas un png").is_err());
        assert!(decoder(&vec![0; OCTETS_MAX + 1]).is_err());
    }
}
