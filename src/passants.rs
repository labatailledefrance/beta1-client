//! Colons dans les rues (A-14, A-15) : ceux qui marchent dehors, dans les tiles sûres près de la vue. Sous le curseur, qui
//! c'est et où il va.
//!
//! Le serveur envoie leur trajet une fois ([`Trajet`](beta1_common::protocol::Trajet)) ; ici, chacun le suit à l'allure du
//! catalogue, à l'heure du serveur : tous les joueurs voient le même au même endroit. Il est un personnage comme un
//! fantassin ([`crate::fantassins`]), posé de près seulement ; son nom et ses traits se tirent de son numéro
//! ([`Civils::identite`]).

use bevy::prelude::*;

use beta1_common::affichage::civils::Civils;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Passant, Sortie};

use crate::app::{Extrapolees, SelectionRes, StateRes, TempsDuJeu, pied};
use crate::charte::{PANNEAU, PAPIER, Style};
use crate::etapes::EtapeImage;
use crate::etiquettes::Regard;
use crate::extrapolation::secondes;
use crate::fantassins::{FantassinsRes, Geste, PoseFantassin, PosesFantassins};
use crate::interface::SourisSurInterface;
use crate::options::elements::Element;
use crate::state::ClientState;
use crate::textes::Textes;

/// Plus loin que cela du point visé (m), on ne les pose pas ; et leur nombre au plus, les premiers partis d'abord.
const PORTEE: f32 = 700.0;
const AU_PLUS: usize = 300;
/// D'aussi loin que cela (m), l'œil n'en voit plus que des points : on ne les pose pas.
const OEIL: f32 = 1_200.0;
/// Écart au milieu de la rue (m), au moins et au plus : ils marchent au bord, chacun à sa place.
const BORD: (f32, f32) = (1.8, 3.2);
/// Distance (m) sur laquelle ils rejoignent le bord en sortant, et le quittent en arrivant.
const SEUIL: f32 = 8.0;
/// Au coin d'une rue, ils tournent sur ce chemin (m) avant et après.
const VIRAGE: f32 = 2.5;
/// Bit des numéros de poses des passants : ceux des unités n'y arrivent jamais.
pub(crate) const POSE: u32 = 1 << 31;
/// Du curseur à celui dont on dit le nom, au plus (px d'interface), et hauteurs de son corps et de sa bulle (m).
const SURVOL: f32 = 24.0;
const CORPS: f32 = 0.9;
const BULLE: f32 = 2.1;

/// Bulle de celui qui est sous le curseur.
#[derive(Component)]
struct Bulle;

/// Passants (jeu seulement).
pub struct PassantsPlugin;

impl Plugin for PassantsPlugin {
    fn build(&self, app: &mut App) {
        // Après `dessiner`, qui vide les poses de l'image d'avant.
        let montrer = montrer.after(EtapeImage::Dessin).before(crate::fantassins::poser);
        app.add_systems(Startup, preparer).add_systems(Update, montrer);
    }
}

fn preparer(mut commands: Commands) {
    commands.spawn((
        Bulle,
        Element::Bulles,
        Text::default(),
        Style::Texte(16.0),
        TextColor(PAPIER),
        BackgroundColor(PANNEAU),
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(px(8), px(4)),
            display: Display::None,
            ..default()
        },
        UiTransform::from_translation(Val2::percent(-50.0, -100.0)),
        crate::interface::acces::EtiquetteCarte,
    ));
}

/// Où se tient un passant à `parcouru` m de sa porte, au bord de la rue, et son cap (rad, 0 vers l'est) ; `None` : pas
/// encore parti, ou arrivé.
fn place(p: &Passant, parcouru: f32) -> Option<(Pos, f32)> {
    let (ici, droit) = p.trajet.a(parcouru).filter(|_| parcouru >= 0.0)?;
    let arrivee = *p.trajet.points().last()?;
    // Il regarde vers là où il sera, de là d'où il vient : il tourne au coin sans pivoter sur place.
    let derriere = p.trajet.a(parcouru - VIRAGE)?.0;
    let v = derriere.vector_to(p.trajet.a(parcouru + VIRAGE).map_or(arrivee, |x| x.0));
    let n = v[0].hypot(v[1]);
    let [x, y] = if n > 0.1 { [v[0] / n, v[1] / n] } else { droit };
    // Un bord ou l'autre, et plus ou moins près des murs : toujours le même pour lui.
    let alea = (p.numero.wrapping_mul(0x9E37_79B9) >> 16) as f32 / 65_536.0;
    let cote = if p.numero.is_multiple_of(2) { 1.0 } else { -1.0 };
    let reste = p.trajet.longueur() - parcouru;
    let ecart = cote * (BORD.0 + (BORD.1 - BORD.0) * alea) * (parcouru.min(reste) / SEUIL).clamp(0.0, 1.0);
    Some((ici.offset([y * ecart, -x * ecart]), y.atan2(x)))
}

/// Ce qu'on dit d'un passant : son nom, son métier, où il va.
fn dire(p: &Passant, civils: &Civils, metier: Option<String>) -> String {
    let i = civils.identite(p.numero);
    let ou = match (p.sortie, p.retour) {
        (Sortie::Travail, false) => "Va au travail",
        (Sortie::Travail, true) => "Rentre du travail",
        (Sortie::Mairie, false) => "Va chercher ses provisions à la mairie",
        (Sortie::Mairie, true) => "Rentre de la mairie avec ses provisions",
        (Sortie::Voisin, false) => "Va voir un voisin",
        (Sortie::Voisin, true) => "Rentre de chez un voisin",
    };
    let metier = metier.map(|m| format!("Métier : {m}\n")).unwrap_or_default();
    format!("{} {}\n{metier}{ou}", i.prenom, i.nom)
}

/// Le métier d'un passant, en mots.
fn metier(p: &Passant, state: &ClientState, textes: Option<&Textes>) -> Option<String> {
    let c = state.catalogue.as_ref()?;
    let nom = crate::production::metier(c, textes?, beta1_common::catalogue::IdMetier(p.metier?));
    (!nom.is_empty()).then_some(nom)
}

/// Pose ceux qui sont près du point visé, et dit qui est sous le curseur.
fn montrer(
    (state, sel, ex, jeu): (Res<StateRes>, Res<SelectionRes>, Res<Extrapolees>, Res<TempsDuJeu>),
    (regard, interface): (Regard, Res<SourisSurInterface>),
    (fantassins, mut poses): (Res<FantassinsRes>, ResMut<PosesFantassins>),
    mut bulle: Query<(&mut Text, &mut Node), With<Bulle>>,
) {
    let Ok((mut texte, mut noeud)) = bulle.single_mut() else { return };
    let s = &state.0;
    let civils = s.affichage.as_ref().and_then(|a| a.civils());
    let marche = s.catalogue.as_ref().and_then(|c| c.colons()).map(|r| r.marche);
    let mut dessous: Option<(f32, Vec2, &Passant)> = None;
    if let (Some(civils), Some(marche), Some(v), Some(t)) =
        (civils, marche, regard.de_pres(OEIL), ex.heure_serveur(jeu.0))
    {
        let curseur = regard.curseur(Element::Bulles).filter(|_| !interface.0);
        let survol = SURVOL / crate::options::elements::facteur(Element::Bulles);
        let ici = s.dehors.values().flatten().filter_map(|p| {
            let (pos, cap) = place(p, (t - secondes(p.depart)) as f32 * marche)?;
            (pos.tile.zone() == v.zone() && pos.distance(v.centre) < PORTEE).then_some((p, pos, cap))
        });
        for (p, pos, cap) in ici.take(AU_PLUS) {
            let modele = civils.identite(p.numero).modele;
            if !fantassins.a_modele(modele) {
                continue;
            }
            let pieds = pied(v, Some(&*regard.terrain), pos);
            let (numero, modele) = (p.numero | POSE, modele.to_owned());
            poses.0.push(PoseFantassin {
                numero,
                place: 0,
                modele,
                pieds,
                cap,
                pente: 0.0,
                penche: Quat::IDENTITY,
                geste: Geste::Marche,
            });
            let ecart = curseur.zip(regard.place(pieds + Vec3::Z * CORPS, Element::Bulles)).map(|(c, e)| c.distance(e));
            if let Some(d) = ecart.filter(|d| *d < survol && dessous.is_none_or(|x| *d < x.0))
                && let Some(e) = regard.place(pieds + Vec3::Z * BULLE, Element::Bulles)
            {
                dessous = Some((d, e, p));
            }
        }
    }
    let Some(((_, ecran, p), civils)) = dessous.zip(civils) else {
        crate::charte::cacher(&mut noeud);
        return;
    };
    let voulu = dire(p, civils, metier(p, s, sel.textes.as_ref()));
    if texte.0 != voulu {
        texte.0 = voulu;
    }
    crate::charte::placer(&mut noeud, ecran);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::BREST;
    use beta1_common::protocol::Trajet;

    /// Ce que dit la bulle, si elle est ouverte.
    pub(crate) fn bulle(m: &mut World) -> Option<String> {
        let mut q = m.query_filtered::<(&Text, &Node), With<Bulle>>();
        q.iter(m).find(|(_, n)| n.display != Display::None).map(|(t, _)| t.0.clone())
    }

    /// Une rue de 100 m vers l'est, puis 50 m vers le nord.
    fn passant(numero: u32, depart: u64) -> Passant {
        let trajet = Trajet::new([[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]].map(|d| BREST.offset(d))).unwrap();
        Passant { numero, sortie: Sortie::Mairie, retour: false, metier: None, depart, trajet }
    }

    #[test]
    fn au_bord_de_la_rue_et_sans_a_coup() {
        for numero in 1..40 {
            let p = passant(numero, 0);
            let ou = |m: f32| place(&p, m).map(|(x, cap)| (BREST.vector_to(x), cap));
            assert_eq!((ou(-0.1), ou(150.1)), (None, None));
            let ([x, y], cap) = ou(50.0).unwrap();
            assert!((x - 50.0).abs() < 0.1 && (BORD.0..=BORD.1).contains(&y.abs()) && cap.abs() < 1e-3, "{x} {y}");
            assert_eq!(y < 0.0, numero % 2 == 0, "à droite, les pairs");
            // De sa porte à l'autre, sans saut ni demi-tour.
            let (mut avant, mut cap_avant) = ou(0.0).unwrap();
            assert!(avant[0].hypot(avant[1]) < 0.1, "{avant:?}");
            for k in 1..1500 {
                let (ici, cap) = ou(k as f32 * 0.1).unwrap();
                assert!((ici[0] - avant[0]).hypot(ici[1] - avant[1]) < 0.35, "{numero} à {k} : {avant:?} {ici:?}");
                assert!((cap - cap_avant).abs() < 0.1, "{numero} à {k} : {cap_avant} {cap}");
                (avant, cap_avant) = (ici, cap);
            }
            assert!((avant[0] - 100.0).hypot(avant[1] - 50.0) < 0.3, "{avant:?}");
        }
    }

    #[test]
    fn son_nom_son_metier_et_ou_il_va() {
        let un = |x: &str| vec![x.to_owned()];
        let civils = Civils {
            femmes: un("Marie"),
            hommes: un("Marie"),
            familles: un("Le Gall"),
            modele_femme: "colon-femme".into(),
            modele_homme: "colon-homme".into(),
        };
        let p = passant(7, 0);
        assert_eq!(dire(&p, &civils, None), "Marie Le Gall\nVa chercher ses provisions à la mairie");
        let p = Passant { sortie: Sortie::Travail, retour: true, ..p };
        assert_eq!(dire(&p, &civils, Some("soudeur".into())), "Marie Le Gall\nMétier : soudeur\nRentre du travail");
    }
}
