//! Alt + clic (D-04) : la fiche de l'encyclopédie de ce qui est sous la souris, dans le monde comme dans un panneau. Ici,
//! quelle fiche va avec quoi, en logique pure ; [`crate::interface`] ouvre la page, et y mène depuis les panneaux.

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::Sorte;

use crate::cargaison::Chose;
use crate::designation::{Contexte, Objet};
use crate::edifice;
use crate::encyclopedie::{Entree, Rubrique, entree};
use crate::positions::Amas;
use crate::selection;
use crate::state::ClientState;
use crate::textes::Textes;

/// Rayon de clic (m) au-delà duquel on ne vise plus que des symboles : les constructions et les bâtiments ne se voient plus.
const LOIN: f32 = 30.0;

/// Ouvrir l'encyclopédie à cette fiche ; `None` : ce qu'on a cliqué n'en a pas.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub struct Consulter(pub Option<Entree>);

/// Alt est tenue : un clic consulte, il ne choisit rien et n'ordonne rien.
pub(crate) fn alt(clavier: &ButtonInput<KeyCode>) -> bool {
    clavier.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
}

/// La fiche d'un type du catalogue, par sa sorte.
pub(crate) fn du_type((sorte, genre): (Sorte, u16)) -> Entree {
    let rubrique = match sorte {
        Sorte::Unite => Rubrique::Unites,
        Sorte::Aeronef => Rubrique::Aeronefs,
        Sorte::Navire => Rubrique::Navires,
        Sorte::Train => Rubrique::Trains,
    };
    entree(rubrique, genre)
}

/// La fiche de ce que nomme une ligne d'une cargaison.
pub(crate) fn de_la_chose(c: Chose) -> Entree {
    match c {
        Chose::Ressource(r) => entree(Rubrique::Ressources, r),
        Chose::Type(sorte, genre) => du_type((sorte, genre)),
        Chose::Arme(k) => entree(Rubrique::Armes, k),
    }
}

/// L'arme que les panneaux nomment `nom`.
pub(crate) fn arme(c: &Catalogue, textes: &Textes, nom: &str) -> Option<Chose> {
    let k = c.armes().iter().position(|a| textes.texte(&format!("arme-{}", a.id)) == nom)?;
    Some(Chose::Arme(k as u16))
}

/// Sa fiche.
pub(crate) fn de_l_arme(c: &Catalogue, textes: &Textes, nom: &str) -> Option<Entree> {
    arme(c, textes, nom).map(de_la_chose)
}

/// La fiche de ce qui porte le numéro `n` : unité, aéronef, navire, train, en vue ou au loin, ou munition en vol.
pub(crate) fn du_numero(s: &ClientState, n: u32) -> Option<Entree> {
    let unite = s.unites.iter().find(|u| u.numero == n).map(|u| (Sorte::Unite, u.genre));
    let aeronef = || s.aeronefs.iter().find(|a| a.numero == n).map(|a| (Sorte::Aeronef, a.genre));
    let navire = || s.genre_navire(n).map(|g| (Sorte::Navire, g));
    let train = || s.genre_train(n).map(|g| (Sorte::Train, g));
    let au_loin = || s.positions.iter().find(|p| p.numero == n).map(|p| (p.sorte, p.genre));
    let vu = unite.or_else(aeronef).or_else(navire).or_else(train).or_else(au_loin);
    let munition = || s.munitions.iter().find(|m| m.numero == n).map(|m| entree(Rubrique::Munitions, m.bombe));
    vu.map(du_type).or_else(munition)
}

/// Ce que montre l'écran sous le curseur et qui a une fiche, du dessus au dessous : une icône de la carte (`amas`), un
/// `lieu` (son rang, sa place à l'écran), puis le monde au point `p` du sol.
pub(crate) fn sous(
    ctx: &Contexte,
    amas: Option<&Amas>,
    lieu: Option<(usize, Vec2)>,
    p: Option<Pos>,
) -> Option<(Entree, Objet)> {
    let s = ctx.state;
    if let Some(a) = amas {
        let fiche = a.numeros.iter().find_map(|n| du_numero(s, *n))?;
        return Some((fiche, Objet::Icone(a.centre)));
    }
    if let Some((k, ecran)) = lieu {
        return Some((entree(Rubrique::Lieux, ctx.lieux?.categorie(k)?.into()), Objet::Icone(ecran)));
    }
    let p = p?;
    if let Some(n) = selection::plus_proche(&ctx.cibles(), p, ctx.rayon) {
        return Some((du_numero(s, n)?, Objet::Numero(n)));
    }
    let pres = |q: Pos| q.distance(p) <= ctx.rayon;
    if ctx.rayon > LOIN {
        let proches = s.installations.iter().filter(|x| pres(x.pos));
        let x = proches.min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))?;
        return Some((entree(Rubrique::Constructions, x.genre), Objet::Sol(x.pos)));
    }
    if let Some((_, q, _)) = s.zombies.suivis(0.0).find(|z| pres(z.1)) {
        return Some((entree(Rubrique::Zombies, 0), Objet::Sol(q)));
    }
    // L'épave d'un aéronef abattu.
    if let Some(e) = s.epaves.iter().find(|e| pres(e.pos)) {
        return Some((du_type((Sorte::Aeronef, e.genre)), Objet::Sol(e.pos)));
    }
    let e = edifice::sous(s, ctx.terrain, ctx.oeil, p)?;
    let fiche = edifice::fiche_de(s, (ctx.terrain, ctx.lieux), e)?;
    Some((fiche, Objet::Contour(edifice::contour(s, ctx.terrain, e)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_numero_mene_a_son_type() {
        use crate::commandement::tests::{BREST, u};
        let s = ClientState { unites: vec![u(4, 7, [0.0; 2])], ..ClientState::default() };
        assert_eq!(du_numero(&s, 4), Some(entree(Rubrique::Unites, 7)));
        assert_eq!(du_numero(&s, 5), None);
        assert_eq!(du_type((Sorte::Train, 2)), entree(Rubrique::Trains, 2));
        assert_eq!(s.unites[0].pos.tile, BREST.tile);
    }
}
