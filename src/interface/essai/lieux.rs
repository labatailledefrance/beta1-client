//! Les lieux de la carte dans une vraie partie : un de chaque type du catalogue, autour de la caméra. Chacun dit ce qu'il
//! est et ce qui lui manque ; tenus, les usines se commandent et les navires y font escale.

use beta1_common::lieux::Lieu;
use beta1_common::protocol::{EtatProduction, GarnisonVue, GesteFile, InstallationVue, ProductionVue, TacheVue};

use super::*;
use crate::carte_lieux::CarteLieux;
use crate::interface::barre::{BoutonMenu, MenuBarre};
use crate::interface::production::BoutonSite;
use crate::state::StateRes;

/// Écart entre deux lieux posés (m), et combien par rangée.
const PAS: f32 = 200.0;
const PAR_RANGEE: usize = 6;

/// Pose un lieu de chaque type du catalogue autour de la caméra, comme s'ils venaient de la publication. Aucun n'est tenu
/// ni ne produit : ce que la partie en a dit valait pour ceux du serveur.
pub(super) fn poser(b: &mut Banc) {
    let centre = b.monde().resource::<VueRes>().0.as_ref().unwrap().centre;
    let c = b.monde().resource::<StateRes>().0.catalogue.clone().unwrap();
    let rangees = c.lieux().len().div_ceil(PAR_RANGEE);
    let lieu = |(k, t): (usize, &beta1_common::catalogue::TypeLieu)| {
        let au_milieu = |i: usize, n: usize| (i as f32 - (n as f32 - 1.0) / 2.0) * PAS;
        let pos = centre.offset([au_milieu(k % PAR_RANGEE, PAR_RANGEE), au_milieu(k / PAR_RANGEE, rangees)]);
        let l = Lieu { categorie: t.categorie, pos, nom: format!("Essai {k} {}", t.noms.first().map_or("", |n| n)) };
        assert_eq!(c.type_lieu(&l).map(|x| &x.id), Some(&t.id), "{l:?}");
        l
    };
    let lieux = c.lieux().iter().enumerate().map(lieu).collect();
    b.app.world_mut().resource_mut::<CarteLieux>().poser(beta1_common::lieux::Lieux::new(lieux).unwrap());
    let tick = b.monde().resource::<StateRes>().0.tick.unwrap();
    b.envoyer(&ServerMessage::Garnisons { tick, lieux: Vec::new() });
    b.envoyer(&ServerMessage::Production { tick, sites: Vec::new() });
    b.images(3, "lieux posés");
}

/// Les lieux qui ont un type : leur rang sur la carte, leur clé, eux-mêmes et l'identifiant de leur type.
fn types(b: &Banc) -> Vec<((u8, u32), Lieu, String)> {
    let c = b.monde().resource::<StateRes>().0.catalogue.as_ref().unwrap();
    let lieux = b.monde().resource::<CarteLieux>().connus().unwrap();
    let un = |(k, l): (usize, &Lieu)| Some((lieux.rang(k)?, l.clone(), c.type_lieu(l)?.id.clone()));
    lieux.lieux().iter().enumerate().filter_map(un).collect()
}

/// Donne à chacun la garnison qu'il lui faut.
pub(super) fn garnir(b: &mut Banc) {
    let tick = b.monde().resource::<StateRes>().0.tick.unwrap();
    let mut lieux: Vec<GarnisonVue> =
        types(b).into_iter().map(|((categorie, rang), ..)| GarnisonVue { categorie, rang, nombre: 500 }).collect();
    lieux.sort_by_key(|g| (g.categorie, g.rang));
    b.envoyer(&ServerMessage::Garnisons { tick, lieux });
    b.images(3, "lieux tenus");
}

/// Sous le curseur, chaque lieu dit son nom, ce qu'il est et sa garnison, qui manque puis qui y est.
#[test]
fn chaque_lieu_dit_ce_qu_il_est() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        let centre = b.monde().resource::<VueRes>().0.as_ref().unwrap().centre;
        let poses: Vec<(Lieu, String)> =
            types(&b).into_iter().filter(|x| x.1.nom.starts_with("Essai ")).map(|(_, l, id)| (l, id)).collect();
        assert!(poses.len() > 15, "{poses:?}");
        situer(&mut b, Affichage::Commandement, &[], "lieux");
        b.regarder(centre, 2.0, "lieux");
        let textes = b.monde().resource::<StateRes>().0.textes.clone().unwrap();
        let bulles = |b: &mut Banc, quand: &str| -> Vec<String> {
            let lire = |b: &mut Banc, (l, id): &(Lieu, String)| {
                let ou = b.a_l_ecran(l.pos);
                b.pointer(ou, quand);
                let vus = vus::<With<crate::charte::EtiquetteCarte>>(b);
                let genre = textes.texte(&format!("lieu-{id}"));
                let bulle = vus.iter().find(|x| x.0.contains(&l.nom) && x.0.contains(&genre));
                bulle
                    .unwrap_or_else(|| panic!("{quand} : pas de bulle « {genre} » pour {l:?} en {ou}, mais {vus:?}"))
                    .0
                    .clone()
            };
            poses.iter().map(|x| lire(b, x)).collect()
        };
        let vides = bulles(&mut b, "sans garnison");
        garnir(&mut b);
        let tenus = bulles(&mut b, "tenus");
        for (vide, tenu) in vides.iter().zip(&tenus) {
            println!("{}", tenu.replace('\n', " / "));
            assert!(vide.contains("à garder : 0/") && tenu.contains("tenu, garnison de 500"), "{vide}\n{tenu}");
        }
        assert!(tenus.iter().any(|x| x.contains("ne produit rien")), "{tenus:?}");
    });
}

/// Les usines tenues (A-09) : le menu Production mène à chacune, dont la fenêtre dit la file, qu'on remplit d'un clic ; elle
/// dit où elle en est, quel que soit son état.
#[test]
fn les_usines_tenues_se_commandent() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        garnir(&mut b);
        let mut debords = Debords::new();
        let quand = "usines";
        situer(&mut b, Affichage::Commandement, &[], quand);
        b.presser(|x: &BoutonMenu| x.0 == MenuBarre::Production, quand);
        b.presser(|x: &BoutonSite| matches!(x, BoutonSite::Ouvrir(..)), quand);
        // L'icône de l'usine est sous le menu ; fermé, sa fenêtre reste.
        b.touche(KeyCode::Escape, quand);
        b.images(3, quand);
        let fenetre = |b: &mut Banc| vus::<With<fenetre::PanneauFenetre>>(b).pop().map(|x| x.0);
        assert!(fenetre(&mut b).is_some_and(|x| x.to_lowercase().contains("file de production")));
        // Assez grande pour que toutes ses recettes s'y voient.
        let coin = vus::<With<fenetre::CoinFenetre>>(&mut b)[0].1.center();
        b.glisser(MouseButton::Left, [coin, coin + Vec2::splat(300.0)], quand);
        b.images(3, quand);
        let c = b.monde().resource::<StateRes>().0.catalogue.clone().unwrap();
        b.ordres();
        let ajoute = |x: &BoutonSite| matches!(x, BoutonSite::File(_, GesteFile::Ajouter { lots: 5, .. }));
        b.presser(ajoute, quand);
        let ordres = donnes(&b);
        let [(unites, Consigne::Produire { categorie, rang, geste: GesteFile::Ajouter { recette, lots: 5 } })] =
            &ordres[..]
        else {
            panic!("{ordres:?}")
        };
        assert!(unites.is_empty() && usize::from(*recette) < c.recettes().len(), "{ordres:?}");
        // Le serveur l'a mise en file, avec deux autres : elles s'avancent et se retirent.
        let tache = |lots| TacheVue { recette: *recette, lots, avancement: 90 };
        let vue = |file| ProductionVue {
            categorie: *categorie,
            rang: *rang,
            etat: EtatProduction::Marche,
            file,
            lots: 3,
            ouvriers: 40,
            qualifies: 12,
        };
        let tick = b.monde().resource::<StateRes>().0.tick.unwrap();
        b.envoyer(&ServerMessage::Production { tick, sites: vec![vue(vec![tache(5), tache(2), tache(0)])] });
        b.images(3, quand);
        b.ordres();
        for voulu in [
            GesteFile::Deplacer { place: 1, recette: *recette, vers: 0 },
            GesteFile::Retirer { place: 2, recette: *recette },
            GesteFile::Vider,
        ] {
            b.presser(|x: &BoutonSite| matches!(x, BoutonSite::File(_, g) if *g == voulu), quand);
            let ordres = donnes(&b);
            assert!(matches!(&ordres[..], [(_, Consigne::Produire { geste, .. })] if *geste == voulu), "{ordres:?}");
        }

        // Chacune dans un état différent.
        let etats = [
            EtatProduction::Marche,
            EtatProduction::SansGarnison,
            EtatProduction::SansCourant,
            EtatProduction::Manque(c.id_ressource("acier").unwrap().0),
            EtatProduction::SansEquipage,
            EtatProduction::SansPlace,
        ];
        let usine = |((categorie, rang), l, _): &((u8, u32), Lieu, String)| {
            let recette = c.type_lieu(l)?.recettes.first()?.0;
            Some((*categorie, *rang, recette))
        };
        let mut sites: Vec<(u8, u32, u16)> = types(&b).iter().filter_map(usine).collect();
        sites.sort_unstable();
        assert!(sites.len() >= etats.len(), "{sites:?}");
        let sites = sites.into_iter().zip(etats.into_iter().cycle()).map(|((categorie, rang, recette), etat)| {
            let file = vec![TacheVue { recette, lots: 0, avancement: 90 }];
            ProductionVue { categorie, rang, etat, file, lots: 3, ouvriers: 40, qualifies: 12 }
        });
        let tick = b.monde().resource::<StateRes>().0.tick.unwrap();
        b.envoyer(&ServerMessage::Production { tick, sites: sites.collect() });
        for taille in [Vec2::new(1280.0, 720.0), ECRAN] {
            b.redimensionner(taille, "fenêtre");
            situer(&mut b, Affichage::Commandement, &[], "usines en marche");
            b.presser(|x: &BoutonMenu| x.0 == MenuBarre::Production, "usines en marche");
            relever(&mut b, &format!("{taille}, usines en marche"), &mut debords);
        }
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0);
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

/// De haut, une construction qui a un rôle est un signe, et son nom sort sous le curseur.
#[test]
fn sur_la_carte_une_installation_se_nomme() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        let etat = &b.monde().resource::<StateRes>().0;
        let (c, tick) = (etat.catalogue.clone().unwrap(), etat.tick.unwrap());
        // Loin des lieux posés, dont la bulle passerait devant.
        let centre = b.monde().resource::<VueRes>().0.as_ref().unwrap().centre.offset([8_000.0, 0.0]);
        let types = c.constructions().iter().enumerate().filter(|(_, t)| t.role().is_some());
        let posees: Vec<(InstallationVue, String)> = types
            .zip(0..)
            .map(|((genre, t), k)| {
                let pos = centre.offset([(k % 6) as f32 * 1_000.0 - 2_500.0, (k / 6) as f32 * 1_000.0 - 1_000.0]);
                (InstallationVue { numero: k as u32 + 1, genre: genre as u16, pos }, format!("construction-{}", t.id))
            })
            .collect();
        assert!(posees.len() > 6, "{posees:?}");
        b.envoyer(&ServerMessage::Installations { tick, installations: posees.iter().map(|x| x.0).collect() });
        situer(&mut b, Affichage::Commandement, &[], "installations");
        b.regarder(centre, 12.0, "installations");
        let textes = b.monde().resource::<StateRes>().0.textes.clone().unwrap();
        for (x, cle) in &posees {
            let (ou, nom) = (b.a_l_ecran(x.pos), textes.texte(cle));
            b.pointer(ou, &nom);
            let vus = vus::<With<crate::charte::EtiquetteCarte>>(&mut b);
            assert!(vus.iter().any(|v| v.0 == nom), "pas de bulle « {nom} » en {ou}, mais {vus:?}");
        }
        // De près, la construction elle-même se voit : plus de signe.
        let (x, cle) = &posees[0];
        b.regarder(x.pos, 0.5, "de près");
        let (ou, nom) = (b.a_l_ecran(x.pos), textes.texte(cle));
        b.pointer(ou, "de près");
        let vus = vus::<With<crate::charte::EtiquetteCarte>>(&mut b);
        assert!(vus.iter().all(|v| v.0 != nom), "{vus:?}");
    });
}
