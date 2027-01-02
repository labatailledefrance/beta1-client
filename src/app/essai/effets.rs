//! Les effets du rendu devant le port de Lampaul (E-01) : chacun s'éteint seul, puis tous, puis la passe pixel art avec
//! eux, et se rallument. Un pipeline refusé dans une seule de ces images arrêterait l'essai.

use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::pbr::SsaoBindGroups;

use super::*;
use crate::effets::Miroir;
use crate::options::Graphismes;
use crate::options::effets::Effet;

/// Le port de Lampaul, à Ouessant : une jetée, des maisons, la mer au milieu de l'écran.
const PORT: Pos = Pos { tile: TileId { ix: 102, iy: 6847 }, local: [-136.0, 300.0] };

/// Dessine le port avec les graphismes que `changer` en a faits.
fn dessiner(b: &mut Banc, quand: &str, changer: impl Fn(&mut Graphismes)) {
    changer(&mut b.app.world_mut().resource_mut::<Graphismes>());
    b.dessiner(2, quand);
}

/// Le reflet de la mer se dessine, et l'occlusion ambiante a ses normales.
fn poses(b: &Banc) -> (bool, bool) {
    let mut q = b.monde().try_query_filtered::<(), (With<CameraPrincipale>, With<NormalPrepass>)>().unwrap();
    (b.monde().resource::<Miroir>().0, q.iter(b.monde()).count() == 1)
}

/// Les calculs de l'occlusion ambiante ont ce qu'il leur faut pour avoir lieu : sinon, Bevy les saute.
fn occlusion(b: &Banc) -> bool {
    let rendu = b.app.sub_app(RenderApp).world();
    rendu.try_query::<&SsaoBindGroups>().is_some_and(|mut q| q.iter(rendu).count() > 0)
}

#[test]
fn chaque_effet_s_eteint_a_part_devant_le_port() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let (mut b, donnees, messages) = combat(tiles, messages);
        b.app.world_mut().insert_resource(Graphismes::default());
        b.derouler(messages.into_iter().take(60), "le combat");
        b.regarder(PORT, 0.2, "tous les effets");
        // Le reflet attend que la tile du port dise où est la mer.
        b.attendre("la mer du port", |m| m.resource::<Miroir>().0);
        b.dessiner(3, "tous les effets");
        assert_eq!(poses(&b), (true, true), "tous les effets");
        for e in Effet::TOUS {
            dessiner(&mut b, &format!("{e:?} éteint"), |g| g.effets.mettre(e, false));
            assert_eq!(poses(&b), (e != Effet::Reflets, e != Effet::Occlusion), "{e:?} éteint");
            dessiner(&mut b, &format!("{e:?} rallumé"), |g| g.effets.mettre(e, true));
        }
        let eteindre = |g: &mut Graphismes| Effet::TOUS.into_iter().for_each(|e| g.effets.mettre(e, false));
        dessiner(&mut b, "aucun effet", eteindre);
        assert_eq!(poses(&b), (false, false), "aucun effet");
        dessiner(&mut b, "ni effet ni passe pixel art", |g| g.pixel = false);
        dessiner(&mut b, "tout rallumé", |g| *g = Graphismes::default());
        assert_eq!(poses(&b), (true, true), "tout rallumé");
        assert!(occlusion(&b), "le port");
        // Sur la carte, plus rien à refléter ni à assombrir ; les normales restent, et les pipelines avec elles.
        b.regarder(PORT, 20.0, "la carte");
        assert_eq!((poses(&b), occlusion(&b)), ((false, true), false), "la carte");
        b.regarder(PORT, 0.2, "le port, au retour");
        assert!(occlusion(&b), "le port, au retour");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
    });
}

/// Le rendu le plus léger, celui d'une machine sans carte graphique : ses shaders se compilent, sans prépasse, et le monde
/// se réduit. Les matières se choisissent au lancement : cet essai a son processus (nextest).
#[test]
fn le_rendu_le_plus_leger_se_dessine() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let mut leger = Graphismes {
            echelle: 50,
            matieres: false,
            nuages: false,
            fumees: false,
            finesse: 0,
            modeles: 0,
            relief: 2.0,
            ..default()
        };
        Effet::TOUS.into_iter().for_each(|e| leger.effets.mettre(e, false));
        crate::options::publier(&leger);
        assert!(crate::options::surfaces_unies(), "un autre essai du même processus a choisi les matières");
        let (mut b, _, messages) = combat(tiles, messages);
        b.app.world_mut().insert_resource(leger);
        b.derouler(messages.into_iter().take(60), "le combat");
        b.regarder(PORT, 0.2, "le port");
        b.dessiner(3, "le port");
        let prepasses = |b: &Banc| {
            let mut q = b.monde().try_query_filtered::<(), (With<CameraPrincipale>, With<DepthPrepass>)>().unwrap();
            q.iter(b.monde()).count()
        };
        assert_eq!(prepasses(&b), 0, "rien ne la lit");
        dessiner(&mut b, "avec la passe pixel art et les ombres", |g| (g.pixel, g.ombres) = (true, true));
        dessiner(&mut b, "les nuages reviennent", |g| g.nuages = true);
        assert_eq!(prepasses(&b), 1, "les nuages la lisent");
        dessiner(&mut b, "sans eux", |g| g.nuages = false);
        b.regarder(PORT, 20.0, "la carte");
        b.dessiner(2, "la carte");
    });
}
