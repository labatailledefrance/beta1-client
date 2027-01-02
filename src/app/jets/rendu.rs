//! Les morceaux de [`super::Jets`] en un seul maillage, refait à chaque image qui en a : rubans, voiles et nuages tournés
//! vers la caméra, dont `jets.wesl` calcule le motif. Rien n'écrit la profondeur, rien ne fait d'ombre.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat,
};
use bevy::shader::ShaderRef;

use super::*;
use crate::rendu::Soleil;

/// Segments d'un ruban.
const SEGMENTS: usize = 24;
/// Demi-largeur d'un jet à la bouche de la lance (m), et au bout, en part de sa longueur : l'eau, puis les flammes.
const BOUCHE: f32 = 0.035;
const BOUT_EAU: f32 = 0.02;
const BOUT_FEU: f32 = 0.036;
/// Demi-largeur au moins, en part de la distance à la caméra : de loin, un jet reste un trait.
const FINESSE: f32 = 0.0007;
/// Éclat des flammes, et en mode épilepsie (C-08).
const ECLAT: f32 = 1.8;
const ECLAT_DOUX: f32 = 0.7;

/// Part du chemin, de la chute ou de l'âge ; genre ; graine.
const ETAT: MeshVertexAttribute = MeshVertexAttribute::new("Etat_Jet", 0x4c42_4446_0002, VertexFormat::Float32x3);

/// Teinte et opacité, en plein jour.
pub(super) fn teinte(m: Matiere) -> Color {
    match m {
        Matiere::Eau => Color::srgba(0.86, 0.92, 0.97, 0.85),
        Matiere::Retardant => Color::srgba(0.72, 0.15, 0.09, 0.85),
        Matiere::Feu => Color::srgba(1.0, 0.5, 0.15, 0.9),
        Matiere::Poussiere => Color::srgba(0.73, 0.68, 0.6, 0.8),
        Matiere::Eclair => Color::WHITE,
        Matiere::Fumee => Color::srgba(0.8, 0.79, 0.76, 0.3),
        Matiere::Laiton => Color::srgb(0.82, 0.64, 0.27),
        Matiere::Terre => Color::srgba(0.45, 0.38, 0.29, 0.75),
        Matiere::Suie => Color::srgba(0.24, 0.22, 0.2, 0.7),
        Matiere::Sang => Color::srgba(0.3, 0.025, 0.02, 0.9),
    }
}

/// Matériau des jets : éclat des flammes ; distances du brouillard (m).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct MatJet {
    #[uniform(0)]
    reglage: Vec4,
}

impl Material for MatJet {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/jets.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/jets.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        d: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let attributs = [
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            ETAT.at_shader_location(2),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(3),
        ];
        crate::rendu::effet(d, layout, &attributs, 0)
    }
}

/// Jets d'eau et de flammes, largages, poussière, coups de feu.
pub(in crate::app) struct JetsPlugin;

impl Plugin for JetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<MatJet>::default())
            .init_resource::<Jets>()
            .init_resource::<poussiere::Poussieres>()
            .add_systems(
                Update,
                (poussiere::lever, coups::lever, (poser, coups::eclairer))
                    .chain()
                    .after(EtapeImage::Dessin)
                    .in_set(EtapeImage::Scene),
            );
    }
}

/// L'œil et les axes de l'image, dans le repère du rendu.
#[derive(Debug, Clone, Copy)]
struct Regard {
    place: Vec3,
    droite: Vec3,
    haut: Vec3,
}

/// Sommets du maillage, autour de `centre`.
#[derive(Default)]
struct Sommets {
    centre: Vec3,
    places: Vec<[f32; 3]>,
    motifs: Vec<[f32; 2]>,
    etats: Vec<[f32; 3]>,
    teintes: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Sommets {
    fn de(pieces: &[Piece], oeil: &Regard, clarte: f32) -> Sommets {
        let centre = pieces.first().map_or(Vec3::ZERO, |p| match p.forme {
            Forme::Jet { vers, .. } => vers,
            Forme::Voile { bas, .. } => bas,
            Forme::Nuage { centre, .. } | Forme::Motif { centre, .. } | Forme::Flaque { centre, .. } => centre,
        });
        let mut s = Sommets { centre, ..Sommets::default() };
        for p in pieces {
            let mut t = teinte(p.matiere).to_linear();
            if !p.matiere.luit() {
                t = LinearRgba { alpha: t.alpha, ..t * clarte };
            }
            let t = t.to_f32_array();
            match p.forme {
                Forme::Jet { .. } => s.ruban(p, oeil, t),
                Forme::Voile { bas, demi, chute, graine } => {
                    // L'eau est en bas, ce qu'elle laisse derrière elle au-dessus.
                    s.panneau(bas + oeil.haut * 0.7 * demi.y, demi, [chute, 2.0, graine], oeil, t);
                }
                Forme::Nuage { centre, demi, age, graine } => s.panneau(centre, demi, [age, 3.0, graine], oeil, t),
                Forme::Motif { motif, centre, demi, age, graine } => {
                    s.panneau(centre, demi, [age, f32::from(motif as u8), graine], oeil, t);
                }
                Forme::Flaque { centre, normale, rayon, age, graine } => {
                    // À plat sur la pente : les axes du sol, au lieu de ceux de l'image.
                    let droite = normale.any_orthonormal_vector();
                    let sol = Regard { droite, haut: normale.cross(droite), ..*oeil };
                    s.panneau(centre, Vec2::splat(rayon), [age, 7.0, graine], &sol, t);
                }
            }
        }
        s
    }

    /// Une paire de sommets de part et d'autre de `p`, à `demi` de lui ; `long` : sa place dans le motif.
    fn paire(&mut self, p: Vec3, demi: Vec3, long: f32, etat: [f32; 3], teinte: [f32; 4]) {
        for cote in [-1.0, 1.0] {
            self.places.push((p + demi * cote - self.centre).to_array());
            self.motifs.push([long, cote]);
            self.etats.push(etat);
            self.teintes.push(teinte);
        }
    }

    /// Deux triangles entre la dernière paire et celle d'avant.
    fn relier(&mut self) {
        let n = self.places.len() as u32;
        self.indices.extend([n - 4, n - 3, n - 2, n - 2, n - 3, n - 1]);
    }

    /// Le ruban d'un jet, de sa queue à sa tête.
    fn ruban(&mut self, p: &Piece, oeil: &Regard, teinte: [f32; 4]) {
        let Forme::Jet { de, vers, queue, tete, coule } = p.forme else { return };
        let (genre, bout) = if p.matiere == Matiere::Feu { (1.0, BOUT_FEU) } else { (0.0, BOUT_EAU) };
        let longueur = de.distance(vers);
        for k in 0..=SEGMENTS {
            let x = queue + (tete - queue) * k as f32 / SEGMENTS as f32;
            let c = cloche(de, vers, x);
            let route = cloche(de, vers, x + 0.01) - cloche(de, vers, x - 0.01);
            let travers = route.cross(oeil.place - c).try_normalize().unwrap_or(oeil.haut);
            let demi = (BOUCHE + bout * longueur * x.powf(1.4)).max(FINESSE * c.distance(oeil.place));
            self.paire(c, travers * demi, x * longueur - coule, [x, genre, 0.0], teinte);
            if k > 0 {
                self.relier();
            }
        }
    }

    /// Un panneau face à l'image, de demi-côtés `demi`.
    fn panneau(&mut self, centre: Vec3, demi: Vec2, etat: [f32; 3], oeil: &Regard, teinte: [f32; 4]) {
        for cote in [-1.0, 1.0] {
            // Une paire en hauteur : son motif va de bas en haut.
            self.paire(centre + oeil.droite * demi.x * cote, oeil.haut * demi.y, cote, etat, teinte);
        }
        self.relier();
    }

    fn maillage(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.places)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.motifs)
            .with_inserted_attribute(ETAT, self.etats)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.teintes)
            .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// Le maillage des jets à l'écran.
struct Pose {
    entite: Entity,
    mesh: Handle<Mesh>,
    materiau: Handle<MatJet>,
}

/// Refait le maillage des morceaux de l'image ; caché quand il n'y en a pas (Bevy refuse un maillage vide).
fn poser(
    mut commands: Commands,
    (jets, acces): (Res<Jets>, Res<crate::accessibilite::Accessibilite>),
    cameras: Query<(&Transform, Option<&DistanceFog>), With<CameraPrincipale>>,
    soleil: Query<&DirectionalLight, With<Soleil>>,
    mut pose: Local<Option<Pose>>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatJet>>),
    mut places: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
) {
    let camera = cameras.single().ok().filter(|_| !jets.pieces.is_empty());
    let Some((camera, brouillard)) = camera else {
        if let Some((_, mut vis)) = pose.as_ref().and_then(|p| places.get_mut(p.entite).ok()) {
            vis.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    let oeil = Regard { place: camera.translation, droite: *camera.right(), haut: *camera.up() };
    let sommets = Sommets::de(&jets.pieces, &oeil, crate::rendu::clarte(&soleil));
    let place = Transform::from_translation(sommets.centre);
    let (debut, fin) = crate::lumieres::brume(brouillard);
    let eclat = if acces.epilepsie { ECLAT_DOUX } else { ECLAT };
    let reglage = Vec4::new(eclat, 0.0, debut, fin);
    let Some(p) = &*pose else {
        let (mesh, materiau) = (meshes.add(sommets.maillage()), mats.add(MatJet { reglage }));
        let e = commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(materiau.clone()),
            place,
            NoFrustumCulling,
            NotShadowCaster,
        ));
        *pose = Some(Pose { entite: e.id(), mesh, materiau });
        return;
    };
    let _ = meshes.insert(p.mesh.id(), sommets.maillage());
    if mats.get(&p.materiau).is_some_and(|m| m.reglage != reglage)
        && let Some(mut m) = mats.get_mut(&p.materiau)
    {
        m.reglage = reglage;
    }
    if let Ok((mut t, mut vis)) = places.get_mut(p.entite) {
        t.set_if_neq(place);
        vis.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// À 100 m au sud, qui regarde vers le nord.
    const OEIL: Regard = Regard { place: Vec3::new(0.0, -100.0, 0.0), droite: Vec3::X, haut: Vec3::Z };

    fn sommets(matiere: Matiere, forme: Forme, clarte: f32) -> Sommets {
        let s = Sommets::de(&[Piece { matiere, forme }], &OEIL, clarte);
        assert!(s.indices.len().is_multiple_of(3) && s.indices.iter().all(|&k| (k as usize) < s.places.len()));
        s
    }

    #[test]
    fn un_ruban_s_elargit_de_la_lance_au_bout() {
        let (de, vers) = (Vec3::new(0.0, 0.0, 1.5), Vec3::new(40.0, 0.0, 0.0));
        let s = sommets(Matiere::Eau, Forme::Jet { de, vers, queue: 0.0, tete: 1.0, coule: 3.0 }, 1.0);
        assert_eq!(s.places.len(), 2 * (SEGMENTS + 1));
        let largeur = |k: usize| Vec3::from(s.places[2 * k]).distance(Vec3::from(s.places[2 * k + 1]));
        assert!(largeur(0) < 0.2 && largeur(SEGMENTS) > 1.5, "{} puis {}", largeur(0), largeur(SEGMENTS));
        // Dans le plan de l'image, autour de sa route ; l'eau y avance.
        let milieu = |k: usize| (Vec3::from(s.places[2 * k]) + Vec3::from(s.places[2 * k + 1])) / 2.0 + s.centre;
        assert!(milieu(0).distance(de) < 1e-3 && milieu(SEGMENTS).distance(vers) < 1e-3);
        assert_eq!(s.motifs[0], [-3.0, -1.0]);
    }

    #[test]
    fn un_voile_est_au_dessus_de_l_eau_qui_tombe() {
        let forme =
            Forme::Voile { bas: Vec3::new(5.0, 0.0, 30.0), demi: Vec2::new(8.0, 10.0), chute: 0.5, graine: 1.0 };
        let s = sommets(Matiere::Retardant, forme, 0.5);
        let z = s.places.iter().map(|p| p[2] + s.centre.z);
        assert!(z.clone().fold(f32::MAX, f32::min) > 26.0 && z.fold(f32::MIN, f32::max) > 46.0);
        assert_eq!(s.motifs, [[-1.0, -1.0], [-1.0, 1.0], [1.0, -1.0], [1.0, 1.0]]);
        // La nuit l'assombrit sans le rendre transparent ; des flammes, elle ne change rien.
        let jour = sommets(Matiere::Retardant, forme, 1.0);
        assert!((s.teintes[0][0] - 0.5 * jour.teintes[0][0]).abs() < 1e-4 && s.teintes[0][3] == jour.teintes[0][3]);
        assert_eq!(sommets(Matiere::Feu, forme, 0.1).teintes, sommets(Matiere::Feu, forme, 1.0).teintes);
    }

    /// Un shader refusé ne se verrait qu'à l'écran : plus d'eau, sans erreur du jeu.
    #[test]
    fn les_motifs_sont_un_shader_valide() {
        let shader = include_str!("../../shaders/jets.wesl");
        let (_, motifs) = shader.split_once("aucun import ici)").unwrap();
        let source = format!(
            "{motifs}\n@fragment fn essai(@location(0) m: vec2<f32>, @location(1) e: vec3<f32>) -> @location(0) vec4<f32> \
             {{\n return vec4(matiere(m, e), 0.0, 1.0);\n}}\n"
        );
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
        if let Err(e) = v.validate(&module) {
            panic!("{}", e.emit_to_string(&source));
        }
    }
}
