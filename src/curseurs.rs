//! Curseurs du jeu : chacun dit ce que fera le prochain clic ([`crate::designation`]). Dessinés
//! ici en pixels, donc les mêmes sous Linux et Windows : la flèche, et à côté d'elle le
//! dessin de l'ordre ; un viseur pour une zone ou un axe. La forme suffit à les distinguer, la
//! couleur ne fait que l'appuyer (C-08). Sans ordre à donner, le curseur du système.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{CursorIcon, CustomCursor, CustomCursorImage, PrimaryWindow, SystemCursorIcon};

use crate::charte::{AMI, ENCRE, KO, PAPIER};
use crate::designation::{Designation, Geste};

/// Côté d'un curseur (pixels, à l'échelle 1).
const COTE: usize = 32;

/// Dessins de curseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Dessin {
    Choisir,
    Aller,
    Entrer,
    Batir,
    Livrer,
    Naviguer,
    Bruler,
    Arroser,
    Loger,
    Enterrer,
    Viser,
    Lire,
    Interdit,
}

/// Dessin de chaque geste ; `None` : le curseur du système.
fn dessin(g: Geste) -> Option<Dessin> {
    Some(match g {
        Geste::Rien => return None,
        Geste::Choisir | Geste::Puiser | Geste::Fiche => Dessin::Choisir,
        Geste::Aller | Geste::Passage | Geste::Boucler | Geste::AllerEnGare | Geste::Decoller => Dessin::Aller,
        Geste::Embarquer | Geste::Apponter | Geste::Entrer | Geste::Treuiller | Geste::Poster => Dessin::Entrer,
        Geste::ChercherColons | Geste::SePoser => Dessin::Entrer,
        Geste::Batir | Geste::Construire | Geste::Reparer | Geste::Depanner | Geste::Porter => Dessin::Batir,
        Geste::Demonter | Geste::Garder | Geste::Prendre | Geste::RemettreEnRoute(_) => Dessin::Batir,
        Geste::Approvisionner | Geste::Livrer | Geste::Decharger => Dessin::Livrer,
        Geste::Ravitailler | Geste::Transvaser => Dessin::Livrer,
        Geste::Vider | Geste::Debarquer | Geste::Traverser => Dessin::Naviguer,
        Geste::Rembarquer | Geste::Attendre | Geste::Reprendre => Dessin::Naviguer,
        Geste::Incinerer => Dessin::Bruler,
        Geste::Eteindre => Dessin::Arroser,
        Geste::Installer | Geste::Mobiliser => Dessin::Loger,
        Geste::Enterrer => Dessin::Enterrer,
        Geste::Decontaminer | Geste::Securiser | Geste::Tracer => Dessin::Viser,
        Geste::Consulter => Dessin::Lire,
        Geste::Refus(_) | Geste::Bloque => Dessin::Interdit,
    })
}

const FLECHE: &[&str] = &[
    "#",
    "##",
    "###",
    "####",
    "#####",
    "######",
    "#######",
    "########",
    "#########",
    "######",
    "## ###",
    "#  ###",
    "    ###",
    "    ###",
    "     ##",
];

/// Une maison : loger des colons.
const MAISON: &[&str] = &[
    "     #     ",
    "    ###    ",
    "   #####   ",
    "  #######  ",
    " ######### ",
    "###########",
    " #       # ",
    " #   ##  # ",
    " #   ##  # ",
    " #   ##  # ",
    " ######### ",
];

/// Un point d'interrogation.
const QUESTION: &[&str] = &[
    "  ######  ",
    " ######## ",
    "###    ###",
    "       ###",
    "      ### ",
    "    ####  ",
    "    ###   ",
    "    ###   ",
    "          ",
    "    ###   ",
    "    ###   ",
];

/// Viseur, dessiné seul : le point visé est son centre.
const VISEUR: &[&str] = &[
    "          ###          ",
    "          ###          ",
    "       #########       ",
    "     ####     ####     ",
    "    ##           ##    ",
    "   ##             ##   ",
    "   ##             ##   ",
    "  ##               ##  ",
    "  ##               ##  ",
    "  #                 #  ",
    "####       #       ####",
    "####      ###      ####",
    "####       #       ####",
    "  #                 #  ",
    "  ##               ##  ",
    "  ##               ##  ",
    "   ##             ##   ",
    "   ##             ##   ",
    "    ##           ##    ",
    "     ####     ####     ",
    "       #########       ",
    "          ###          ",
    "          ###          ",
];

impl Dessin {
    const TOUS: [Dessin; 13] = [
        Dessin::Choisir,
        Dessin::Aller,
        Dessin::Entrer,
        Dessin::Batir,
        Dessin::Livrer,
        Dessin::Naviguer,
        Dessin::Bruler,
        Dessin::Arroser,
        Dessin::Loger,
        Dessin::Enterrer,
        Dessin::Viser,
        Dessin::Lire,
        Dessin::Interdit,
    ];

    /// Le pictogramme, sans son contour.
    fn lignes(self) -> &'static [&'static str] {
        match self {
            // Quatre coins : ce qu'on cadre.
            Dessin::Choisir => &[
                "####   ####",
                "#         #",
                "#         #",
                "#         #",
                "           ",
                "           ",
                "           ",
                "#         #",
                "#         #",
                "#         #",
                "####   ####",
            ],
            // Un fanion planté.
            Dessin::Aller => &[
                "##        ",
                "#####     ",
                "########  ",
                "##########",
                "########  ",
                "#####     ",
                "##        ",
                "##        ",
                "##        ",
                "##        ",
                "##        ",
            ],
            // Une flèche qui passe la porte.
            Dessin::Entrer => &[
                "     ######",
                "     #    #",
                "   #      #",
                "   ##     #",
                "#######   #",
                "########  #",
                "#######   #",
                "   ##     #",
                "   #      #",
                "     #    #",
                "     ######",
            ],
            // Un marteau.
            Dessin::Batir => &[
                " ########  ",
                "########## ",
                "########## ",
                " ########  ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
                "    ###    ",
            ],
            // Une caisse qu'on pose.
            Dessin::Livrer => &[
                "    ###    ",
                "    ###    ",
                "  #######  ",
                "   #####   ",
                "    ###    ",
                "#    #    #",
                "#         #",
                "##       ##",
                "###########",
                "###########",
            ],
            // Un bateau.
            Dessin::Naviguer => &[
                "     #     ",
                "     ##    ",
                "     ####  ",
                "     ##### ",
                "     #     ",
                "     #     ",
                "###########",
                " ######### ",
                "  #######  ",
            ],
            // Une flamme.
            Dessin::Bruler => &[
                "    #      ",
                "    ##     ",
                "   ####    ",
                "  ##### #  ",
                " ######### ",
                " ###  #### ",
                "###    ####",
                "###    ####",
                " ###  #### ",
                "  #######  ",
            ],
            // Une goutte.
            Dessin::Arroser => &[
                "     #     ",
                "     #     ",
                "    ###    ",
                "   #####   ",
                "  #######  ",
                " ######### ",
                " ######### ",
                " ## ###### ",
                " ##  ##### ",
                "  ##  ###  ",
                "   #####   ",
            ],
            Dessin::Loger => MAISON,
            // Une pelle.
            Dessin::Enterrer => &[
                "   #####   ",
                "     #     ",
                "     #     ",
                "     #     ",
                "     #     ",
                "  #######  ",
                "  #######  ",
                "  #######  ",
                "   #####   ",
                "    ###    ",
                "     #     ",
            ],
            Dessin::Viser => VISEUR,
            Dessin::Lire => QUESTION,
            // Un rond barré.
            Dessin::Interdit => &[
                "   #####   ",
                " ######### ",
                " ##    ### ",
                "##    #####",
                "##   ### ##",
                "##  ###  ##",
                "## ###   ##",
                "#####    ##",
                " ###    ## ",
                " ######### ",
                "   #####   ",
            ],
        }
    }

    fn couleur(self) -> Color {
        match self {
            Dessin::Interdit => KO,
            Dessin::Choisir | Dessin::Viser | Dessin::Lire => PAPIER,
            _ => AMI,
        }
    }

    /// Pixels (RVBA) à l'échelle 1, et point actif.
    fn peindre(self) -> (Vec<u8>, (u16, u16)) {
        let mut px = vec![0u8; COTE * COTE * 4];
        if self == Dessin::Viser {
            poser(&mut px, self.lignes(), (4, 4), self.couleur());
            return (px, (15, 15));
        }
        poser(&mut px, FLECHE, (1, 1), PAPIER);
        poser(&mut px, self.lignes(), (14, 16), self.couleur());
        (px, (1, 1))
    }
}

/// Pose un dessin, cerné d'encre : lisible sur la neige comme de nuit.
fn poser(px: &mut [u8], lignes: &[&str], (x0, y0): (usize, usize), couleur: Color) {
    let plein = |x: i32, y: i32| {
        let ligne = usize::try_from(y).ok().and_then(|y| lignes.get(y));
        ligne.zip(usize::try_from(x).ok()).is_some_and(|(l, x)| l.as_bytes().get(x) == Some(&b'#'))
    };
    let large = lignes.iter().map(|l| l.len()).max().unwrap_or(0) as i32;
    for y in -1..=lignes.len() as i32 {
        for x in -1..=large {
            let bord = (-1..=1).any(|i| (-1..=1).any(|j| plein(x + i, y + j)));
            let c = match (plein(x, y), bord) {
                (true, _) => couleur,
                (false, true) => ENCRE,
                _ => continue,
            };
            let (i, j) = (x0 as i32 + x, y0 as i32 + y);
            if (0..COTE as i32).contains(&i) && (0..COTE as i32).contains(&j) {
                let k = (j as usize * COTE + i as usize) * 4;
                px[k..k + 4].copy_from_slice(&c.to_srgba().to_u8_array());
            }
        }
    }
}

/// Agrandit `k` fois, sans lisser.
fn agrandir(px: &[u8], k: usize) -> Vec<u8> {
    let n = COTE * k;
    let pixel = |i: usize| ((i / n / k) * COTE + i % n / k) * 4;
    (0..n * n).flat_map(|i| px[pixel(i)..pixel(i) + 4].iter().copied()).collect()
}

/// Curseurs peints, à l'échelle en vigueur.
#[derive(Resource, Default)]
pub struct Curseurs {
    echelle: usize,
    images: HashMap<Dessin, (Handle<Image>, (u16, u16))>,
    /// Celui de la fenêtre.
    pose: Option<(Dessin, usize)>,
}

/// Prépare la ressource ; les images sont peintes à la première image affichée.
pub fn preparer(mut commands: Commands) {
    commands.init_resource::<Curseurs>();
}

/// Échelle des curseurs : celle de l'interface, et celle de l'écran.
fn echelle(ecran: f32) -> usize {
    ((ecran * crate::accessibilite::echelle_ui()).round() as usize).clamp(1, 4)
}

/// Met à la fenêtre le curseur du prochain clic.
pub fn appliquer(
    mut commands: Commands,
    d: Res<Designation>,
    mut c: ResMut<Curseurs>,
    mut images: ResMut<Assets<Image>>,
    fenetres: Query<(Entity, &Window), With<PrimaryWindow>>,
) {
    let Ok((e, f)) = fenetres.single() else { return };
    let k = echelle(f.scale_factor());
    if c.echelle != k {
        c.echelle = k;
        c.images = Dessin::TOUS
            .iter()
            .map(|d| {
                let (px, (x, y)) = d.peindre();
                let n = (COTE * k) as u32;
                let taille = Extent3d { width: n, height: n, depth_or_array_layers: 1 };
                let image = Image::new(
                    taille,
                    TextureDimension::D2,
                    agrandir(&px, k),
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::MAIN_WORLD,
                );
                (*d, (images.add(image), (x * k as u16, y * k as u16)))
            })
            .collect();
    }
    let voulu = dessin(d.prevision.geste).map(|d| (d, k));
    if voulu == c.pose {
        return;
    }
    c.pose = voulu;
    let icone = match voulu.and_then(|(d, _)| c.images.get(&d)) {
        Some((handle, hotspot)) => CursorIcon::Custom(CustomCursor::Image(CustomCursorImage {
            handle: handle.clone(),
            hotspot: *hotspot,
            ..default()
        })),
        None => CursorIcon::System(SystemCursorIcon::Default),
    };
    commands.entity(e).insert(icone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_dessin_tient_et_se_distingue_sans_couleur() {
        let formes: Vec<Vec<bool>> = Dessin::TOUS
            .iter()
            .map(|d| {
                let (px, (x, y)) = d.peindre();
                let opaque: Vec<bool> = px.chunks(4).map(|p| p[3] > 0).collect();
                // Le point actif est sur le dessin, qui tient dans l'image, contour compris.
                assert!(opaque[usize::from(y) * COTE + usize::from(x)], "{d:?}");
                let n = opaque.iter().filter(|o| **o).count();
                assert!((150..900).contains(&n), "{d:?} : {n}");
                for l in d.lignes() {
                    let large = if *d == Dessin::Viser { COTE - 5 } else { COTE - 15 };
                    assert!(l.len() <= large, "{d:?} : {l:?}");
                }
                // Sans la couleur ni le contour : le dessin seul.
                px.chunks(4).map(|p| p[3] > 0 && p != ENCRE.to_srgba().to_u8_array()).collect()
            })
            .collect();
        for (i, a) in formes.iter().enumerate() {
            for b in &formes[..i] {
                let differents = a.iter().zip(b).filter(|(x, y)| x != y).count();
                assert!(differents > 20, "{differents} pixels");
            }
        }
    }

    #[test]
    fn agrandi_sans_lisser() {
        let (px, _) = Dessin::Aller.peindre();
        let g = agrandir(&px, 3);
        assert_eq!(g.len(), px.len() * 9);
        for (x, y) in [(1, 1), (14, 16), (31, 31)] {
            let (a, b) = ((y * COTE + x) * 4, ((y * 3 + 2) * COTE * 3 + x * 3 + 1) * 4);
            assert_eq!(px[a..a + 4], g[b..b + 4]);
        }
    }
}
