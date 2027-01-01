//! La boussole comme un joueur s'en sert : elle est en vue directe, pas sur la carte, ne couvre rien, et un clic remet le
//! nord en haut sans rien choisir.

use super::*;
use crate::interface::boussole::PanneauBoussole;
use crate::vue::CAP_NORD;

/// Son cadre, si elle est à l'écran : elle n'en couvre aucun autre.
fn cadre(b: &mut Banc, quand: &str) -> Option<Rect> {
    let (_, ici) = vus::<With<PanneauBoussole>>(b).pop()?;
    for (dit, r) in vus::<(With<Bloque>, Without<PanneauBoussole>)>(b) {
        assert!(ici.intersect(r).is_empty(), "{quand} : la boussole, en {ici:?}, couvre « {dit} », en {r:?}");
    }
    Some(ici)
}

fn cap(b: &Banc) -> f32 {
    b.monde().resource::<VueRes>().0.as_ref().unwrap().cap
}

#[test]
fn un_clic_sur_la_boussole_remet_le_nord_en_haut() {
    dans_un_fil(|| {
        let quand = "boussole";
        let mut b = partie();
        b.regarder(BREST, 0.2, quand);
        situer(&mut b, Affichage::Commandement, &[1], quand);
        b.app.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().cap = 1.0;
        b.images(3, quand);
        let ici = cadre(&mut b, quand).expect("en vue directe");
        assert_eq!(cap(&b), 1.0);
        b.clic(MouseButton::Left, ici.center(), quand);
        b.images(2, quand);
        assert_eq!(cap(&b), CAP_NORD);
        assert_eq!(b.monde().resource::<SelectionRes>().selection.numeros(), [1], "le clic ne va pas plus loin");

        // Sur la carte, le nord est toujours en haut.
        b.regarder(BREST, 30.0, "carte");
        assert_eq!(cadre(&mut b, "carte"), None);
    });
}
