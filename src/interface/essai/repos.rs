//! L'interface au repos : quand rien ne bouge, rien ne s'écrit. Un élément touché, même pour y remettre la même valeur,
//! fait refaire la mise en page ou l'affichage de l'interface entière, à chaque image ; une ressource touchée, tout ce
//! qui la guette pour ne se refaire que quand elle change.

use bevy::ecs::change_detection::Tick;

use super::alertes::Journal;
use super::barre::MenuOuvert;
use super::cargaison::Deplies;
use super::encyclopedie::Page;
use super::fenetre::Fenetre;
use super::saisie::SaisieOrdre;
use super::*;
use crate::accessibilite::Accessibilite;
use crate::accostages::Accostages;
use crate::carte_lieux::CarteLieux;
use crate::options::Graphismes;
use crate::state::StateRes;

/// Images suivies dans une situation : ce que le temps seul change (l'heure, un compte à rebours) ne change pas à la
/// plupart d'entre elles.
const IMAGES: usize = 6;

/// Ce qui s'écrit : l'élément et lequel de ses composants, ou une ressource.
type Ecrit = (Option<Entity>, &'static str);

/// Le nom du type `T`, sans son chemin.
fn nom<T>() -> &'static str {
    std::any::type_name::<T>().rsplit("::").next().unwrap()
}

/// Les éléments dont `C` a été écrit après `depuis`.
fn ecrits<C: Component>(m: &mut World, depuis: Tick, v: &mut Vec<Ecrit>) {
    let maintenant = m.change_tick();
    let mut q = m.query_filtered::<(Entity, Ref<C>), With<Node>>();
    v.extend(
        q.iter(m)
            .filter(|(_, c)| c.last_changed().is_newer_than(depuis, maintenant))
            .map(|(e, _)| (Some(e), nom::<C>())),
    );
}

/// Dit si la ressource `R` a été écrite après `depuis`.
fn ecrite<R: Resource>(m: &mut World, depuis: Tick, v: &mut Vec<Ecrit>) {
    let maintenant = m.change_tick();
    let ecrite = m.get_resource_change_ticks::<R>().unwrap().changed.is_newer_than(depuis, maintenant);
    v.extend(ecrite.then_some((None, nom::<R>())));
}

/// Ce qu'est l'élément `e` pour le jeu : ses composants à lui, sinon ceux du premier de ses parents qui en a.
pub(super) fn qui(m: &World, e: Entity) -> String {
    let siens = |e: Entity| -> Vec<String> {
        let composants = m.inspect_entity(e).into_iter().flatten().map(|(_, c)| c.name().to_string());
        composants.filter(|n| n.starts_with("beta1_client::") && !n.ends_with("charte::Style")).collect()
    };
    let (mut ici, mut chemin) = (e, String::new());
    loop {
        let noms = siens(ici);
        if !noms.is_empty() {
            return format!("{chemin}{}", noms.join(" + ").replace("beta1_client::", ""));
        }
        let Some(parent) = m.get::<ChildOf>(ici) else { return format!("{chemin}?") };
        ici = parent.parent();
        chemin.push_str("dans ");
    }
}

/// Ajoute à `v` ce que l'interface écrit à presque chaque image dans la situation `quand`.
fn suivre(b: &mut Banc, quand: &str, v: &mut BTreeMap<String, String>) {
    let mut comptes: BTreeMap<Ecrit, usize> = BTreeMap::new();
    for _ in 0..IMAGES {
        let depuis = b.app.world_mut().increment_change_tick();
        b.images(1, quand);
        let (m, mut l) = (b.app.world_mut(), Vec::new());
        ecrits::<Node>(m, depuis, &mut l);
        ecrits::<BackgroundColor>(m, depuis, &mut l);
        ecrits::<BorderColor>(m, depuis, &mut l);
        ecrits::<Text>(m, depuis, &mut l);
        ecrits::<TextColor>(m, depuis, &mut l);
        ecrits::<ImageNode>(m, depuis, &mut l);
        ecrits::<Visibility>(m, depuis, &mut l);
        ecrite::<StateRes>(m, depuis, &mut l);
        ecrite::<SelectionRes>(m, depuis, &mut l);
        ecrite::<SaisieOrdre>(m, depuis, &mut l);
        ecrite::<CarteLieux>(m, depuis, &mut l);
        ecrite::<Accostages>(m, depuis, &mut l);
        ecrite::<Affichage>(m, depuis, &mut l);
        ecrite::<Journal>(m, depuis, &mut l);
        ecrite::<MenuOuvert>(m, depuis, &mut l);
        ecrite::<Deplies>(m, depuis, &mut l);
        ecrite::<Page>(m, depuis, &mut l);
        ecrite::<Fenetre>(m, depuis, &mut l);
        ecrite::<super::groupements::Saisie>(m, depuis, &mut l);
        ecrite::<Touches>(m, depuis, &mut l);
        ecrite::<Accessibilite>(m, depuis, &mut l);
        ecrite::<Graphismes>(m, depuis, &mut l);
        for x in l {
            *comptes.entry(x).or_default() += 1;
        }
    }
    for ((e, composant), _) in comptes.into_iter().filter(|(_, n)| *n > IMAGES / 2) {
        let qui = e.map_or_else(|| "ressource".to_owned(), |e| qui(b.monde(), e));
        v.entry(format!("{qui} : {composant}")).or_insert_with(|| quand.to_owned());
    }
}

#[test]
fn au_repos_l_interface_ne_s_ecrit_pas() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut v = BTreeMap::new();
        for affichage in AFFICHAGES {
            for (nom, choix) in CHOIX {
                let quand = format!("{affichage:?}, {nom}");
                situer(&mut b, affichage, choix, &quand);
                suivre(&mut b, &quand, &mut v);
            }
        }
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], "les panneaux");
        for a in
            [Action::JournalAlertes, Action::Filtres, Action::Encyclopedie, Action::Previsions, Action::Organigramme]
        {
            let k = b.monde().resource::<Touches>().de(a)[0].unwrap();
            b.touche(k, a.nom());
            b.images(4, a.nom());
            suivre(&mut b, a.nom(), &mut v);
            b.touche(k, a.nom());
        }
        // De haut, les unités et les lieux sont des icônes et des noms posés sur la carte.
        b.regarder(BREST, 10.0, "la carte");
        suivre(&mut b, "la carte", &mut v);
        assert!(v.is_empty(), "écrits à chaque image alors que rien ne bouge, et où : {v:#?}");
    });
}
