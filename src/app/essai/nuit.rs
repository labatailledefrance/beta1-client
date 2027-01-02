//! La nuit dans Brest : une région sans courant, puis rallumée (G-04) ; un mât d'éclairage et une fusée éclairante, un
//! orage, des colons qui rentrent chez eux (A-11, A-15) ; au matin, les coupures de la ville (B-05).

use beta1_common::catalogue::Electrique;
use beta1_common::protocol::{
    C_EN_SERVICE, CarteMeteo, CoupuresTile, CratereVue, EN_MARCHE, InstallationVue, MunitionVue, NavireVue,
    PONT_DETRUIT, PONT_ENDOMMAGE, Passant, PassantsTile, PontVue, Sortie, Trajet,
};

use super::*;
use crate::calques::Couche;
use crate::ciel_rendu::{HeureImposee, Nuit};
use crate::communes::CommunesRes;
use crate::fantassins::PosesFantassins;
use crate::grondement::Tonnerre;
use crate::mobilier::Lampe;
use crate::state::StateRes;
use crate::{calques, lueurs, lumieres, orages, passants, sillage};

/// Numéro du passant dont on lit la bulle.
const PASSANT: u32 = 41;
/// Depuis quand il est parti (s).
const PARTI: u64 = 10;

/// Tick du dernier état reçu, et heure de la partie (s).
fn heure(b: &Banc) -> (u64, f64) {
    let s = &b.monde().resource::<StateRes>().0;
    (s.tick.unwrap(), s.heure(0.0).unwrap() as f64 / 1000.0)
}

/// Un état du serveur à ce tick, où rien ne bouge que ces `munitions` en l'air et ces `navires`.
fn passer(b: &Banc, tick: u64, munitions: Vec<MunitionVue>, navires: &[NavireVue]) {
    b.envoyer(&ServerMessage::State { tick, joueurs: 3, cadence: 100 });
    b.envoyer(&ServerMessage::Unites {
        tick,
        unites: Ecarts::default(),
        aeronefs: Ecarts::default(),
        navires: Ecarts::entiers(navires),
        trains: Ecarts::default(),
        tirs: vec![],
        explosions: vec![],
        munitions,
        plateformes: vec![],
        batiments: None,
    });
}

/// Rang, dans le catalogue du serveur, de l'objet que `rang` y trouve.
fn du_catalogue(b: &Banc, rang: impl Fn(&Catalogue) -> Option<usize>) -> u16 {
    rang(b.monde().resource::<StateRes>().0.catalogue.as_ref().unwrap()).unwrap() as u16
}

/// Lampadaires allumés.
fn lampes(m: &World) -> usize {
    let mut q = m.try_query::<(&Lampe, &Visibility)>().unwrap();
    q.iter(m).filter(|(_, v)| **v != Visibility::Hidden).count()
}

/// Colons posés dans les rues.
fn colons(m: &World) -> Vec<Vec3> {
    m.resource::<PosesFantassins>().0.iter().filter(|p| p.numero == PASSANT | passants::POSE).map(|p| p.pieds).collect()
}

/// Le courant revient dans la région : ses lampadaires s'allument, leurs halos se posent.
fn rallumer(b: &mut Banc) {
    let centrales = b.monde().resource::<CommunesRes>().lues().unwrap().centrales().len();
    let (tick, _) = heure(b);
    let courant = |etape: u8| ServerMessage::Energie { tick, centrales: vec![etape; centrales], secours: vec![] };
    b.envoyer(&courant(0));
    b.regarder(BREST, 0.1, "une nuit sans courant");
    assert_eq!(b.monde().resource::<Nuit>().0, 1.0, "à 2 h, le crépuscule est loin en toute saison");
    assert_eq!((lampes(b.monde()), lumieres::tests::halos(b.monde())), (0, 0), "sans courant");
    b.envoyer(&courant(EN_MARCHE));
    b.attendre("les lampadaires", |m| lampes(m) > 0 && lumieres::tests::halos(m) > 0);
    b.dessiner(2, "les lampadaires");
}

/// Un éclair tombe tout près, sous l'orage le plus fort ; son tonnerre arrive quelques secondes après.
fn tonner(b: &mut Banc, munitions: Vec<MunitionVue>) {
    let (tick, _) = heure(b);
    let meteo = MeteoLocale { nuages: 100, pluie: 250, temperature: 20, etages: [100; 3], ..MeteoLocale::CALME };
    b.envoyer(&ServerMessage::Meteo { tick, meteo });
    let (tick, maintenant) = heure(b);
    let juste_avant = orages::tests::tout_pres(maintenant + 1.0, BREST) - 0.3;
    let tick = tick + ((juste_avant - maintenant) * f64::from(TICKS_PER_SECOND)) as u64;
    passer(b, tick, munitions.clone(), &[]);
    b.attendre("un éclair", |m| m.resource::<orages::Foudre>().eclat > 0.2);
    b.dessiner(2, "sous l'éclair");
    passer(b, tick + 10 * u64::from(TICKS_PER_SECOND), munitions, &[]);
    b.attendre("le tonnerre", |m| !m.resource::<Assets<Tonnerre>>().is_empty());
}

/// Un colon rentre chez lui, le curseur le nomme.
fn croiser(b: &mut Banc) {
    let (tick, _) = heure(b);
    let trajet = Trajet::new([-30.0, 60.0].map(|x| BREST.offset([x, 0.0]))).unwrap();
    let depart = tick - PARTI * u64::from(TICKS_PER_SECOND);
    let passant = Passant { numero: PASSANT, sortie: Sortie::Travail, retour: true, metier: Some(0), depart, trajet };
    b.envoyer(&ServerMessage::Passants {
        tick,
        tiles: vec![PassantsTile { tile: BREST.tile, passants: vec![passant] }],
    });
    b.attendre("un colon", |m| !colons(m).is_empty());
    let pieds = colons(b.monde())[0];
    let ou = b.monde().resource::<VueRes>().0.as_ref().unwrap().position([pieds.x, pieds.y]);
    let ecran = b.a_l_ecran(ou);
    b.pointer(ecran, "un colon");
    let bulle = passants::tests::bulle(b.app.world_mut()).expect("sa bulle");
    assert!(bulle.contains("Métier : ") && bulle.ends_with("Rentre du travail"), "{bulle}");
}

/// Un navire avance de 20 m par seconde : son sillage le suit.
fn naviguer(b: &mut Banc) {
    let (tick, _) = heure(b);
    for k in 1..=20u16 {
        passer(b, tick + 2 * u64::from(k), vec![], &[n(7003, 0, 100.0 + 2.0 * f32::from(k))]);
        b.images(2, "un navire en route");
    }
    b.dessiner(2, "un sillage");
    assert!(sillage::tests::trace(b.monde()) >= 6, "l'écume et les deux bras");
}

/// Sur la carte, ce que chaque couche ajoute se dessine : les constructions qui ont un rôle, le temps qu'il fait.
fn cartographier(b: &mut Banc) {
    let (tick, _) = heure(b);
    let genre = du_catalogue(b, |c| c.constructions().iter().position(|t| t.role().is_some()));
    let installations = vec![InstallationVue { numero: 7004, genre, pos: BREST }];
    b.envoyer(&ServerMessage::Installations { tick, installations });
    let points = vec![MeteoLocale { vent: [20, 0], pluie: 40, nuages: 90, ..MeteoLocale::CALME }; 4];
    let carte = CarteMeteo { sud: 47_000, ouest: -6_000, pas: 2_000, lignes: 2, colonnes: 2, points };
    b.envoyer(&ServerMessage::CarteMeteo { tick, carte });
    b.regarder(BREST, 60.0, "la carte");
    for couche in [Couche::Installations, Couche::Meteo] {
        let [sans, avec] = [false, true].map(|montre| {
            b.app.insert_resource(calques::tests::regles(couche, montre));
            b.images(2, "une couche");
            b.traits("une couche")
        });
        assert!(avec > sans, "{couche:?} : {avec} traits, {sans} sans elle");
    }
}

#[test]
fn une_nuit_d_orage_dans_brest_rallumee() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let (mut b, donnees, messages) = combat(tiles, messages);
        b.app.insert_resource(HeureImposee(Some(2.0)));
        b.derouler(messages.into_iter().take(60), "le soir");
        rallumer(&mut b);

        // Un mât d'éclairage qui a du courant, une fusée ouverte au-dessus de lui.
        let mat = du_catalogue(&b, |c| {
            c.constructions().iter().position(|t| matches!(t.electrique, Some(Electrique::Eclairage(_))))
        });
        let bombe = du_catalogue(&b, |c| c.bombes().iter().position(|t| t.fusee.is_some()));
        let (tick, _) = heure(&b);
        let mat = ConstructionVue {
            numero: 7001,
            genre: mat,
            local: [20.0, 30.0],
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux: C_EN_SERVICE,
            vie: INTACTE,
        };
        let tiles = vec![ConstructionsTile { tile: BREST.tile, liste: vec![mat], manques: vec![] }];
        b.envoyer(&ServerMessage::Constructions { tick, tiles });
        let fusee =
            MunitionVue { numero: 7002, bombe, pos: BREST, hauteur: 3000, cap: 0, tireur: 1, but: BREST, reste: 0 };
        tonner(&mut b, vec![fusee]);
        assert_eq!(lueurs::tests::allumees(b.monde()), 2, "le mât et la fusée");
        croiser(&mut b);

        // La fusée s'est éteinte ; la carte dit qui a du courant.
        let (tick, _) = heure(&b);
        passer(&b, tick + 1, vec![], &[]);
        b.images(2, "la fusée éteinte");
        assert_eq!(lueurs::tests::allumees(b.monde()), 1, "le mât seul");
        for (couche, dit) in [(Couche::Electricite, "électricité : CNPE de Flamanville"), (Couche::Controle, "zombie")]
        {
            b.app.insert_resource(calques::tests::regles(couche, true));
            b.regarder(BREST, 20.0, dit);
            let mut q = b.monde().try_query::<(&Text, &Visibility)>().unwrap();
            let etiquettes = q.iter(b.monde()).filter(|(_, v)| **v != Visibility::Hidden).map(|(t, _)| &t.0);
            let etiquettes: Vec<_> = etiquettes.filter(|t| t.starts_with("Brest\n")).collect();
            assert!(etiquettes.iter().any(|t| t.contains(dit)), "{dit} : {etiquettes:?}");
        }

        // Au matin : ponts, routes et voies coupés, une épave en travers.
        b.app.insert_resource(HeureImposee(Some(13.0)));
        let pont = |x: f32, etat| PontVue { local: [x, 0.0], etat, tabliers: vec![] };
        let coupures = CoupuresTile {
            tile: BREST.tile,
            crateres: vec![CratereVue { local: [-60.0, 20.0], rayon: 5.0, coupe: true }],
            ponts: vec![pont(-20.0, PONT_DETRUIT), pont(20.0, PONT_ENDOMMAGE)],
            voies: vec![[60.0, 0.0]],
            epaves_degagees: vec![],
            barrages: vec![[0.0, 60.0]],
        };
        b.envoyer(&ServerMessage::Coupures { tick, tiles: vec![coupures] });
        b.envoyer(&ServerMessage::Meteo { tick, meteo: MeteoLocale::CALME });
        b.regarder(BREST, 0.3, "au matin");
        assert_eq!((lampes(b.monde()), lumieres::tests::halos(b.monde())), (0, 0), "en plein jour");
        naviguer(&mut b);
        cartographier(&mut b);
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0, "messages du serveur refusés");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
    });
}
