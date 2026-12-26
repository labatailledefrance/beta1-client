//! Vue contrôle et couche « Électricité » (C-02, A-19, G-04), compteurs du bandeau (D-04).
//!
//! La carte, découpée par **commune** (le code de commune de chaque pixel des tuiles de la
//! carte), prend une couleur opaque par commune selon son état, reçu du serveur
//! ([`beta1_common::protocol::ServerMessage::Controle`]) : **rouge** s'il reste des zombies
//! en vie, sinon **jaune** s'il reste des cadavres, **vert** sans zombie ni cadavre et la
//! mairie reprise ; l'outre-mer, sans zombie, est vert d'office. Une **étiquette** par
//! commune proche de la vue : son nom (`communes.bin` de la publication), ses zombies en vie
//! et ses cadavres, et ses colons si elle en a (A-15). Le bandeau du haut donne les totaux de la partie.
//!
//! La couche **« Électricité »** peint les mêmes communes selon le courant de leur région : claires s'il est
//! revenu, sombres et hachurées sinon, à hachures claires tant que leur centrale redémarre. Une seule des deux
//! à la fois : elles sont opaques.
//!
//! Une étiquette prend la taille de son texte, quelle que soit la police (VT323, ou
//! OpenDyslexic, bien plus large) : centrée sur la mairie, sans largeur imposée. Pour écarter
//! celles qui se chevauchent, sa taille est celle que la mise en page a mesurée à l'image
//! d'avant ; pas encore mesurée, elle est estimée avec une largeur de caractère recalibrée
//! sur les mesures ([`Gabarit`]).
//!
//! Couleurs pour daltoniens (C-08) : rouge, jaune et vert sont le pire cas pour la
//! protanopie et la deutéranopie ; elles deviennent vermillon, jaune et bleu (palette
//! d'Okabe et Ito, de luminances bien distinctes), et les communes aux zombies sont
//! hachurées : l'état se lit sans la couleur (WCAG 1.4.1).
//!
//! Logique pure ici (couleurs, pixels, textes) ; les couches de la carte sont posées par
//! `app` avec les tuiles, les étiquettes et le bandeau par ce module.

use bevy::prelude::*;

use beta1_common::carte::{N, SANS_COMMUNE, Tuile};
use beta1_common::communes::{Commune, Communes};
use beta1_common::protocol::EtatCommune;
use beta1_common::tile::codes::outre_mer;

use crate::app::{CameraPrincipale, GlobeRes, StateRes, VueRes};
use crate::calques::ParCommune;
use crate::carte_lieux::CarteLieux;
use crate::communes::CommunesRes;
use crate::energie::{Etape, Region};
use crate::nombres::milliers;
use crate::state::ClientState;
use crate::terrain::Terrain;

/// Couleurs des états (sRGB) : rouge, jaune, vert.
pub const ROUGE: [u8; 3] = [168, 52, 44];
pub const JAUNE: [u8; 3] = [196, 164, 64];
pub const VERT: [u8; 3] = [72, 138, 76];
/// Pour daltoniens : vermillon, jaune, bleu (Okabe et Ito), un peu assombris sous les étiquettes.
pub const ROUGE_DALTONIEN: [u8; 3] = [200, 88, 0];
pub const JAUNE_DALTONIEN: [u8; 3] = [226, 214, 62];
pub const VERT_DALTONIEN: [u8; 3] = [0, 107, 168];
/// Hachures des communes aux zombies (pour daltoniens) : un trait sombre toutes les
/// [`PAS_HACHURES`] pixels, en diagonale.
const HACHURE: [u8; 3] = [110, 46, 0];
/// Couche « Électricité » : commune alimentée, sans courant, et les hachures de celle-ci, à l'arrêt ou quand sa
/// centrale redémarre.
const ALLUMEE: [u8; 3] = [226, 196, 96];
const ETEINTE: [u8; 3] = [54, 60, 80];
const HACHURE_ETEINTE: [u8; 3] = [30, 33, 46];
const HACHURE_REDEMARRE: [u8; 3] = [168, 146, 74];
const PAS_HACHURES: usize = 6;
/// Limite entre deux communes.
const LIMITE: [u8; 3] = [32, 28, 30];
/// Échelle au plus (m/px) des étiquettes : une commune de quelques kilomètres y fait une
/// cinquantaine de pixels.
pub const ECHELLE_ETIQUETTES: f32 = 80.0;
/// Étiquettes au plus à l'écran.
const ETIQUETTES: usize = 120;
/// Largeur d'un caractère et hauteur d'une ligne des étiquettes en VT323 (px), avant toute
/// mesure.
const CARACTERE: f32 = 7.5;
const LIGNE: f32 = 18.0;
/// Marge de chaque côté du texte d'une étiquette (px), dans son fond en contraste élevé.
const MARGE: f32 = 4.0;

/// Nombre de caractères de la plus longue ligne.
fn colonnes(texte: &str) -> usize {
    texte.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

/// Rectangle d'une étiquette de taille `taille` centrée sur `s` (px) : (gauche, haut,
/// largeur, hauteur).
pub fn rectangle(s: Vec2, taille: Vec2) -> [f32; 4] {
    [s.x - taille.x / 2.0, s.y - taille.y / 2.0, taille.x, taille.y]
}

/// Taille des étiquettes : celles mesurées par la mise en page, et l'estimation des autres.
#[derive(Debug, Clone, PartialEq)]
pub struct Gabarit {
    /// Taille mesurée de l'étiquette de chaque commune (px de l'interface), marges comprises.
    pub mesures: std::collections::HashMap<usize, Vec2>,
    /// Largeur et hauteur d'un caractère, recalibrées sur les mesures (px).
    pub caractere: Vec2,
}

impl Default for Gabarit {
    fn default() -> Gabarit {
        Gabarit { mesures: Default::default(), caractere: Vec2::new(CARACTERE, LIGNE) }
    }
}

impl Gabarit {
    /// Taille estimée d'un texte, sans mesure.
    pub fn estimee(&self, texte: &str) -> Vec2 {
        let lignes = texte.lines().count().max(1) as f32;
        Vec2::new(colonnes(texte) as f32 * self.caractere.x + 2.0 * MARGE, lignes * self.caractere.y)
    }

    /// Taille de l'étiquette de la commune `k`, de texte `texte` : mesurée, sinon estimée.
    pub fn taille(&self, k: usize, texte: &str) -> Vec2 {
        self.mesures.get(&k).copied().unwrap_or_else(|| self.estimee(texte))
    }

    /// Retient la taille mesurée de l'étiquette de la commune `k`, qui montrait `texte`, et
    /// recalibre le caractère (moyenne glissante : la police peut changer).
    pub fn mesurer(&mut self, k: usize, texte: &str, taille: Vec2) {
        let (n, lignes) = (colonnes(texte), texte.lines().count());
        if taille.x <= 2.0 * MARGE || taille.y <= 0.0 || n == 0 || lignes == 0 {
            return;
        }
        self.mesures.insert(k, taille);
        let c = Vec2::new((taille.x - 2.0 * MARGE) / n as f32, taille.y / lignes as f32);
        self.caractere = self.caractere * 0.9 + c * 0.1;
    }

    /// La police a changé : tout est à remesurer.
    pub fn oublier(&mut self) {
        *self = Gabarit::default();
    }
}

/// Les étiquettes qui tiennent sans se chevaucher, dans l'ordre donné (les plus proches du
/// centre d'abord) : rend leurs rangs.
pub fn sans_chevauchement(rects: &[[f32; 4]]) -> Vec<usize> {
    let mut poses: Vec<[f32; 4]> = Vec::new();
    let mut gardes = Vec::new();
    for (k, r) in rects.iter().enumerate() {
        let chevauche =
            poses.iter().any(|p| r[0] < p[0] + p[2] && p[0] < r[0] + r[2] && r[1] < p[1] + p[3] && p[1] < r[1] + r[3]);
        if !chevauche {
            poses.push(*r);
            gardes.push(k);
        }
    }
    gardes
}

/// État d'une commune dans la vue contrôle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Statut {
    Rouge,
    Jaune,
    Vert,
}

/// Statut de la commune `code` d'après son état reçu (`None` : pas encore reçu).
pub fn statut(code: u32, e: Option<&EtatCommune>) -> Option<Statut> {
    let e = e?;
    Some(if e.zombies > 0 {
        Statut::Rouge
    } else if e.corps > 0 {
        Statut::Jaune
    } else if e.mairie || outre_mer(code) {
        Statut::Vert
    } else {
        // Sans zombie ni cadavre, mairie pas encore reprise (mairies.md, question ouverte).
        Statut::Jaune
    })
}

/// Couleur d'un statut, pour daltoniens ou non.
pub fn couleur(s: Statut, daltonisme: bool) -> [u8; 3] {
    match (s, daltonisme) {
        (Statut::Rouge, false) => ROUGE,
        (Statut::Jaune, false) => JAUNE,
        (Statut::Vert, false) => VERT,
        (Statut::Rouge, true) => ROUGE_DALTONIEN,
        (Statut::Jaune, true) => JAUNE_DALTONIEN,
        (Statut::Vert, true) => VERT_DALTONIEN,
    }
}

/// Couleur d'une commune, et celle de ses hachures si elle en a.
pub type Teinte = ([u8; 3], Option<[u8; 3]>);

/// Teinte d'une commune dans la vue contrôle : celle de son statut, hachurée s'il y a des zombies (couleurs pour
/// daltoniens).
pub fn teinte(s: Statut, daltonisme: bool) -> Teinte {
    (couleur(s, daltonisme), (daltonisme && s == Statut::Rouge).then_some(HACHURE))
}

/// Teinte d'une commune sur la couche « Électricité » : les hachures disent l'absence de courant sans la couleur.
pub fn teinte_electrique(r: Region) -> Teinte {
    match r {
        r if r.alimentee() => (ALLUMEE, None),
        Region::Centrale { etape: Etape::Redemarre(_), .. } => (ETEINTE, Some(HACHURE_REDEMARRE)),
        _ => (ETEINTE, Some(HACHURE_ETEINTE)),
    }
}

/// Teinte de la commune `code` sur la couche `couche` ; `None` : son état n'est pas encore connu.
pub(crate) fn teinte_de(couche: ParCommune, s: &ClientState, communes: Option<&Communes>, code: u32) -> Option<Teinte> {
    match couche {
        ParCommune::Controle => {
            statut(code, s.communes.get(&code)).map(|x| teinte(x, crate::accessibilite::daltonisme()))
        }
        ParCommune::Electricite => {
            let communes = communes?;
            Some(teinte_electrique(s.energie.region(communes, communes.commune(code)?)))
        }
    }
}

/// Communes d'une tuile de la carte, en palette : ce qu'il en faut garder pour repeindre la
/// vue contrôle sans garder la tuile (60 ko au lieu de 300).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunesTuile {
    /// Codes présents.
    pub palette: Vec<u32>,
    /// Indice dans la palette de chaque pixel, ligne 0 au nord ; `u16::MAX` : aucune commune.
    pub indices: Vec<u16>,
}

impl CommunesTuile {
    /// Depuis une tuile décodée.
    pub fn de(t: &Tuile) -> CommunesTuile {
        let mut palette: Vec<u32> = t.commune.iter().copied().filter(|&c| c != SANS_COMMUNE).collect();
        palette.sort_unstable();
        palette.dedup();
        let indices = t
            .commune
            .iter()
            .map(|c| palette.binary_search(c).map_or(u16::MAX, |k| k.min(usize::from(u16::MAX - 1)) as u16))
            .collect();
        CommunesTuile { palette, indices }
    }
}

/// Pixels RGBA (sRGB) d'une tuile de la carte découpée par commune : chacune opaque de sa teinte
/// (`teinte(code)`), ses limites plus sombres ; transparent hors des communes ou pour une
/// commune dont l'état n'est pas encore connu.
pub fn pixels(t: &CommunesTuile, teinte: impl Fn(u32) -> Option<Teinte>) -> Vec<u8> {
    let teintes: Vec<Option<Teinte>> = t.palette.iter().map(|&c| teinte(c)).collect();
    let mut px = vec![0u8; N * N * 4];
    for j in 0..N {
        for i in 0..N {
            let k = j * N + i;
            let x = t.indices[k];
            let Some(Some((rgb, hachures))) = teintes.get(usize::from(x)) else { continue };
            let limite = (i + 1 < N && t.indices[k + 1] != x && t.indices[k + 1] != u16::MAX)
                || (j + 1 < N && t.indices[k + N] != x && t.indices[k + N] != u16::MAX);
            let rgb = if limite { LIMITE } else { hachures.filter(|_| (i + j) % PAS_HACHURES < 2).unwrap_or(*rgb) };
            px[k * 4..k * 4 + 3].copy_from_slice(&rgb);
            px[k * 4 + 3] = 255;
        }
    }
    px
}

/// Texte de l'étiquette d'une commune : son nom, puis ses zombies en vie, ses cadavres, et si elle en a, ses colons
/// et ceux qui travaillent (A-15), ses malades et ce qui les rend malades (A-17).
pub fn etiquette(nom: &str, e: Option<&EtatCommune>) -> String {
    match e {
        Some(e) => {
            let pluriel =
                |n: u32, mot: &str| format!("{} {mot}{}", milliers(u64::from(n)), if n > 1 { "s" } else { "" });
            let colons = match (e.colons, e.travaillent) {
                (0, _) => String::new(),
                (n, 0) => format!("\n{}", crate::colons::en_mots(n)),
                (n, t) => format!("\n{}, {} au travail", crate::colons::en_mots(n), milliers(u64::from(t))),
            };
            let malades = match crate::colons::causes(e.hygiene) {
                _ if e.malades == 0 => String::new(),
                causes if causes.is_empty() => format!("\n{}", pluriel(e.malades, "malade")),
                causes => format!("\n{} : {causes}", pluriel(e.malades, "malade")),
            };
            let (zombies, corps) = (pluriel(e.zombies, "zombie"), pluriel(e.corps, "cadavre"));
            format!("{nom}\n{zombies} · {corps}{colons}{malades}")
        }
        None => nom.to_owned(),
    }
}

/// Texte des totaux du bandeau.
pub fn bilan(b: &beta1_common::protocol::Bilan) -> String {
    format!(
        "Éliminés {} · Incinérés {} · Restants {}",
        milliers(b.elimines),
        milliers(b.incineres),
        milliers(b.restants)
    )
}

/// Étiquettes posées.
#[derive(Resource, Default)]
struct ControleRes {
    /// Entité du texte, indice de la commune affichée.
    etiquettes: Vec<(Entity, Option<usize>)>,
    gabarit: Gabarit,
}

/// Texte des totaux, dans le bandeau.
#[derive(Component)]
pub struct BilanTexte;

/// Étiquettes et bandeau de la vue contrôle (jeu seulement).
pub struct ControlePlugin;

impl Plugin for ControlePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ControleRes>().add_systems(Update, (etiqueter.after(crate::app::placer_camera), bandeau));
    }
}

/// Texte de l'étiquette de la commune `c` sur la couche `couche`.
fn texte(couche: ParCommune, s: &ClientState, communes: &Communes, lieux: &CarteLieux, c: &Commune) -> String {
    match couche {
        ParCommune::Controle => etiquette(&c.nom, s.communes.get(&c.code)),
        ParCommune::Electricite => crate::energie::etiquette(&c.nom, s.energie.region(communes, c), lieux.eau(s, c)),
    }
}

/// Étiquettes des communes proches du centre de la vue, sur la carte découpée par commune.
#[allow(clippy::too_many_arguments)]
fn etiqueter(
    mut commands: Commands,
    mut c: ResMut<ControleRes>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    calques: Res<crate::calques::Calques>,
    (communes, lieux): (Res<CommunesRes>, Res<CarteLieux>),
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut textes: Query<(&mut Text, &mut Node, &mut Visibility, &ComputedNode)>,
    (acces, polices): (Res<crate::accessibilite::Accessibilite>, Option<Res<crate::app::Polices>>),
) {
    // Autre police (option pour la dyslexie, polices de la charte arrivées) : autres tailles.
    if acces.is_changed() || polices.is_some_and(|p| p.is_changed()) {
        c.gabarit.oublier();
    }
    if c.etiquettes.is_empty() {
        for _ in 0..ETIQUETTES {
            let e = commands
                .spawn((
                    Text::new(""),
                    crate::charte::Style::Texte(15.0),
                    TextColor(crate::charte::PAPIER),
                    // Fond uni en contraste élevé (transparent sinon).
                    BackgroundColor(Color::NONE),
                    crate::interface::acces::EtiquetteCarte,
                    TextLayout { justify: bevy::text::Justify::Center, linebreak: bevy::text::LineBreak::NoWrap },
                    // Sans largeur imposée : la taille du texte ; centrée sur son point.
                    Node { position_type: PositionType::Absolute, padding: UiRect::horizontal(px(MARGE)), ..default() },
                    UiTransform::from_translation(Val2::percent(-50.0, -50.0)),
                    Visibility::Hidden,
                    GlobalZIndex(-1),
                ))
                .id();
            c.etiquettes.push((e, None));
        }
        return;
    }
    let (Some(v), Ok((cam, gt)), Ok(f)) = (&vue.0, cameras.single(), fenetres.single()) else { return };
    let couche = calques.par_commune().filter(|_| !globe.actif() && v.echelle <= ECHELLE_ETIQUETTES);
    let communes = communes.lues();
    // Les communes dont la mairie est à l'écran, les plus proches du centre d'abord.
    let mut voulues: Vec<(f32, usize, Vec2)> = Vec::new();
    if couche.is_some()
        && let Some(x) = communes
    {
        let portee = f.width().max(f.height()) * v.echelle;
        for (k, com) in x.communes().iter().enumerate() {
            let Some(p) = com.mairie.filter(|p| p.tile.zone() == v.zone()) else { continue };
            let d = p.distance(v.centre);
            if d > portee {
                continue;
            }
            let m = v.monde(p);
            let monde = Vec3::new(m[0], m[1], terrain.altitude(p).unwrap_or(0.0));
            if let Ok(s) = cam.world_to_viewport(gt, monde)
                && s.x >= 0.0
                && s.y >= 0.0
                && s.x <= f.width()
                && s.y <= f.height()
            {
                voulues.push((d, k, s));
            }
        }
        voulues.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        voulues.truncate(ETIQUETTES * 3);
    }
    let ControleRes { etiquettes, gabarit } = &mut *c;
    // Tailles mesurées par la mise en page à l'image d'avant, en pixels de l'interface.
    for (e, affichee) in etiquettes.iter() {
        if let (Some(k), Ok((t, _, vis, calcule))) = (affichee, textes.get(*e))
            && *vis != Visibility::Hidden
        {
            gabarit.mesurer(*k, &t.0, calcule.size() * calcule.inverse_scale_factor());
        }
    }
    // Textes, puis seulement celles qui ne chevauchent pas une plus proche du centre ; en
    // pixels de l'interface (l'écran divisé par son échelle), comme leurs nœuds.
    let echelle = crate::accessibilite::echelle_ui();
    let avec_texte: Vec<(usize, Vec2, String)> = voulues
        .iter()
        .map(|&(d, k, s)| (d, k, s / echelle))
        .filter_map(|(_, k, s)| {
            let com = communes?.communes().get(k)?;
            Some((k, s, texte(couche?, &state.0, communes?, &lieux, com)))
        })
        .collect();
    let rects: Vec<[f32; 4]> = avec_texte.iter().map(|(k, s, t)| rectangle(*s, gabarit.taille(*k, t))).collect();
    let gardes: Vec<usize> = sans_chevauchement(&rects).into_iter().take(ETIQUETTES).collect();
    for (rang, (e, affichee)) in etiquettes.iter_mut().enumerate() {
        let Ok((mut t, mut n, mut vis, _)) = textes.get_mut(*e) else { continue };
        match gardes.get(rang).map(|&g| &avec_texte[g]) {
            Some((k, s, texte)) => {
                if t.0 != *texte {
                    t.0 = texte.clone();
                }
                *affichee = Some(*k);
                // Le centre de l'étiquette : `UiTransform` la décale de la moitié de sa taille.
                n.left = px(s.x);
                n.top = px(s.y);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
            None => {
                *affichee = None;
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                }
            }
        }
    }
}

/// Totaux de la partie dans le bandeau.
fn bandeau(state: Res<StateRes>, mut textes: Query<&mut Text, With<BilanTexte>>) {
    let v = state.0.bilan.as_ref().map(bilan).unwrap_or_default();
    for mut t in &mut textes {
        if t.0 != v {
            t.0 = v.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(zombies: u32, corps: u32, mairie: bool) -> EtatCommune {
        let hygiene = beta1_common::protocol::Hygiene::default();
        EtatCommune {
            code: 29_238,
            zombies,
            corps,
            mairie,
            incinerateur: false,
            colons: 0,
            malades: 0,
            travaillent: 0,
            hygiene,
        }
    }

    #[test]
    fn statuts() {
        assert_eq!(statut(29_238, None), None, "pas encore reçu");
        assert_eq!(statut(29_238, Some(&e(3, 0, true))), Some(Statut::Rouge));
        assert_eq!(statut(29_238, Some(&e(0, 5, true))), Some(Statut::Jaune));
        assert_eq!(statut(29_238, Some(&e(0, 0, true))), Some(Statut::Vert));
        assert_eq!(statut(29_238, Some(&e(0, 0, false))), Some(Statut::Jaune), "mairie à reprendre");
        assert_eq!(statut(97_411, Some(&e(0, 0, false))), Some(Statut::Vert), "outre-mer");
        // Ajaccio (2A004) : un code au-dessus de ceux de l'outre-mer, mais une mairie à reprendre.
        assert_eq!(statut(1_000_004, Some(&e(0, 0, false))), Some(Statut::Jaune), "Corse");
    }

    #[test]
    fn pixels_par_commune() {
        let mut t = Tuile::vide();
        // Moitié ouest 29238, moitié est 29022, une ligne de mer au nord.
        for (k, c) in t.commune.iter_mut().enumerate() {
            *c = if k < N {
                SANS_COMMUNE
            } else if k % N < N / 2 {
                29_238
            } else {
                29_022
            };
        }
        let ct = CommunesTuile::de(&t);
        assert_eq!(ct.palette, vec![29_022, 29_238]);
        let px = pixels(&ct, |c| (c == 29_238).then_some((ROUGE, None)));
        let a = |i: usize, j: usize| &px[(j * N + i) * 4..(j * N + i) * 4 + 4];
        assert_eq!(a(10, 10), [ROUGE[0], ROUGE[1], ROUGE[2], 255]);
        assert_eq!(a(N / 2 - 1, 10)[..3], LIMITE, "limite");
        assert_eq!(a(200, 10)[3], 0, "commune inconnue : transparente");
        assert_eq!(a(10, 0)[3], 0, "mer : transparente");
        // Pour daltoniens : la commune aux zombies est hachurée, les autres non.
        let (rouge, h) = teinte(Statut::Rouge, true);
        assert_eq!((h, teinte(Statut::Jaune, true).1, teinte(Statut::Rouge, false).1), (Some(HACHURE), None, None));
        let px = pixels(&ct, |c| (c == 29_238).then_some((rouge, h)));
        let a = |i: usize, j: usize| px[(j * N + i) * 4..(j * N + i) * 4 + 3].to_vec();
        assert_eq!(a(6, 6), HACHURE.to_vec());
        assert_eq!(a(7, 9), rouge.to_vec());
    }

    /// Contraste de deux couleurs (WCAG), d'après leur luminance relative.
    fn ratio(a: [u8; 3], b: [u8; 3]) -> f32 {
        let l = |c: [u8; 3]| {
            let v = |x: u8| {
                let x = f32::from(x) / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * v(c[0]) + 0.7152 * v(c[1]) + 0.0722 * v(c[2])
        };
        let (x, y) = (l(a).max(l(b)), l(a).min(l(b)));
        (x + 0.05) / (y + 0.05)
    }

    #[test]
    fn le_courant_se_lit_sans_la_couleur() {
        let teinte = |etape| teinte_electrique(Region::Centrale { nom: "Brennilis", etape });
        let (claire, sombre) = (teinte(Etape::EnMarche), teinte(Etape::Arret));
        assert_eq!(teinte_electrique(Region::Office), claire);
        assert!(claire.1.is_none() && ratio(claire.0, sombre.0) > 3.0);
        // Une centrale qui redémarre : les mêmes communes, à hachures claires.
        let redemarre = teinte(Etape::Redemarre(0.4));
        assert_eq!(redemarre.0, sombre.0);
        assert!(ratio(redemarre.1.unwrap(), sombre.1.unwrap()) > 3.0);
    }

    #[test]
    fn couleurs_pour_daltoniens_distinctes() {
        // Les trois états se distinguent sans la teinte.
        assert!(ratio(JAUNE_DALTONIEN, ROUGE_DALTONIEN) > 2.5);
        assert!(ratio(JAUNE_DALTONIEN, VERT_DALTONIEN) > 3.0);
        assert!(ratio(ROUGE_DALTONIEN, VERT_DALTONIEN) > 1.2);
    }

    #[test]
    fn etiquettes_sans_chevauchement() {
        let g = Gabarit::default();
        let t = "Roscanvel\n405 zombies · 1 cadavre";
        let a = rectangle(Vec2::new(100.0, 100.0), g.taille(0, t));
        assert!(a[2] > 150.0 && (a[0] + a[2] / 2.0 - 100.0).abs() < 1e-3, "{a:?}");
        let b = rectangle(Vec2::new(130.0, 110.0), g.taille(1, "Crozon\n3 876 zombies · 0 cadavre"));
        let c = rectangle(Vec2::new(400.0, 100.0), g.taille(2, "Lanvéoc\n903 zombies · 0 cadavre"));
        assert_eq!(sans_chevauchement(&[a, b, c]), vec![0, 2], "la deuxième chevauche la première");
    }

    #[test]
    fn tailles_mesurees_puis_estimees() {
        let mut g = Gabarit::default();
        let t = "Roscanvel\n405 zombies · 1 cadavre";
        assert_eq!(g.taille(7, t), g.estimee(t), "pas encore mesurée : estimée");
        // OpenDyslexic : bien plus large que l'estimation pour VT323.
        let mesuree = Vec2::new(300.0, 40.0);
        g.mesurer(7, t, mesuree);
        assert_eq!(g.taille(7, t), mesuree);
        // Les autres étiquettes s'estiment désormais plus larges.
        let avant = Gabarit::default().estimee("Crozon\n3 876 zombies · 0 cadavre").x;
        for _ in 0..50 {
            g.mesurer(7, t, mesuree);
        }
        let apres = g.estimee("Crozon\n3 876 zombies · 0 cadavre").x;
        assert!(apres > avant * 1.4, "{avant} → {apres}");
        assert!((g.caractere.y - 20.0).abs() < 0.5, "hauteur d'une ligne : {}", g.caractere.y);
        // Mesure vide (nœud pas encore mis en page) : ignorée.
        g.mesurer(8, t, Vec2::ZERO);
        assert!(!g.mesures.contains_key(&8));
        g.oublier();
        assert_eq!(g, Gabarit::default());
    }

    #[test]
    fn textes() {
        assert_eq!(etiquette("Roscanvel", Some(&e(405, 1, false))), "Roscanvel\n405 zombies · 1 cadavre");
        let habitee = EtatCommune { colons: 12, ..e(0, 0, true) };
        assert_eq!(etiquette("Roscanvel", Some(&habitee)), "Roscanvel\n0 zombie · 0 cadavre\n12 colons");
        assert_eq!(etiquette("Roscanvel", None), "Roscanvel");
        let au_travail = EtatCommune { travaillent: 8, ..habitee };
        assert!(etiquette("Roscanvel", Some(&au_travail)).ends_with("\n12 colons, 8 au travail"));
        let malades = EtatCommune { malades: 2, ..habitee };
        assert!(etiquette("Roscanvel", Some(&malades)).ends_with("\n12 colons\n2 malades"));
        let mut serree = EtatCommune { malades: 1, ..habitee };
        (serree.hygiene.eaux_usees, serree.hygiene.entasses) = (true, true);
        let texte = etiquette("Roscanvel", Some(&serree));
        assert!(texte.ends_with("\n1 malade : logements trop pleins, eaux usées"), "{texte}");
        let b = beta1_common::protocol::Bilan { elimines: 1_250, incineres: 0, restants: 41_000, refugies: [0; 6] };
        assert_eq!(bilan(&b), "Éliminés 1\u{202f}250 · Incinérés 0 · Restants 41\u{202f}000");
    }
}
