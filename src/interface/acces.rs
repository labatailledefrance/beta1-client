//! Accessibilité appliquée à l'interface et aux couches (C-08) : échelle de l'interface
//! (`UiScale` de Bevy), repeinte des couches quand les couleurs pour daltoniens changent,
//! et contraste élevé : fonds opaques, gris éclaircis, filets plus clairs, étiquettes de la
//! carte sur fond uni, contour des icônes. Les nœuds gardent leurs couleurs d'origine, rendues
//! quand le contraste élevé cesse : comme un filtre posé sur l'affichage, qui ne change pas ce
//! que les autres systèmes écrivent. Les réglages sont dans [`crate::accessibilite`].

use bevy::prelude::*;

use crate::accessibilite::Accessibilite;
use crate::charte::*;
use crate::icones::Icone;

/// Texte posé sur la carte, le monde ou la scène du menu (lieu, commune, état du serveur) :
/// sur fond uni en contraste élevé. Il porte un `BackgroundColor`, transparent sinon.
#[derive(Component)]
pub struct EtiquetteCarte;

/// Nœud que le contraste élevé laisse tel quel (cadre de sélection : le monde se voit au travers).
#[derive(Component)]
pub struct SansContraste;

/// Couleur d'origine d'un nœud repeint par le contraste élevé : son fond, son texte ou ses traits.
#[derive(Component)]
pub(crate) struct Origine<T>(T);
/// Contour posé sur une icône par le contraste élevé.
#[derive(Component)]
pub(crate) struct ContourAjoute;

/// Fond d'une étiquette de la carte en contraste élevé.
const FOND_ETIQUETTE: Color = ENCRE;

/// Applique les réglages quand ils changent : publiés pour la logique pure et les tâches de
/// fond ; couleurs pour daltoniens changées : les couches peintes (vue contrôle, densités,
/// population) sont repeintes. L'échelle de l'interface suit aussi la taille de la fenêtre.
pub fn appliquer(
    acces: Res<Accessibilite>,
    mut echelle: ResMut<UiScale>,
    fenetres: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut etat: MessageWriter<crate::app::ModifierEtat>,
    mut avant: Local<Option<Accessibilite>>,
) {
    let fenetre = fenetres.single().map_or((1920.0, 1080.0), |f| (f.width(), f.height()));
    let f = crate::accessibilite::echelle_effective(acces.facteur_interface(), fenetre);
    if echelle.0 != f {
        echelle.0 = f;
        crate::accessibilite::publier_echelle(f);
    }
    if !acces.is_changed() {
        return;
    }
    crate::accessibilite::publier(&acces);
    if avant.is_some_and(|a| a.daltonisme != acces.daltonisme) {
        etat.write(crate::app::ModifierEtat::Repeindre);
    }
    *avant = Some(*acces);
}

/// Nœud qui couvre tout l'écran.
fn voile(n: &Node) -> bool {
    n.width == Val::Percent(100.0) && n.height == Val::Percent(100.0)
}

/// Fond voulu en contraste élevé : une étiquette de la carte prend un fond uni.
fn fond_voulu(c: Color, etiquette: bool) -> Color {
    if etiquette && c.alpha() < 0.05 { FOND_ETIQUETTE } else { fond_contraste(c) }
}

fn bord_voulu(b: BorderColor) -> BorderColor {
    BorderColor {
        top: trait_contraste(b.top),
        right: trait_contraste(b.right),
        bottom: trait_contraste(b.bottom),
        left: trait_contraste(b.left),
    }
}

/// La couleur `c` d'un nœud et celle d'origine à garder ; `origine` : celle d'avant, s'il est déjà repeint ;
/// `voulue` : ce que devient une couleur en contraste élevé (`on`).
fn repeinte<T: Copy + PartialEq>(on: bool, c: T, origine: Option<T>, voulue: impl Fn(T) -> T) -> (T, Option<T>) {
    match (on, origine) {
        (true, Some(o)) if c == voulue(o) => (c, origine),
        // Nouveau, ou l'interface en a changé la couleur depuis.
        (true, _) => {
            let v = voulue(c);
            (v, (v != c).then_some(c))
        }
        (false, Some(o)) if c == voulue(o) => (o, None),
        (false, _) => (c, None),
    }
}

/// Repeint un nœud ([`repeinte`]) et note sa couleur d'origine. L'interface a pu demander à le retirer pendant la même image
/// (une fenêtre qui se refait) : il n'y a alors rien à noter.
fn repeindre<T: Component<Mutability = bevy::ecs::component::Mutable> + Copy + PartialEq>(
    commands: &mut Commands,
    on: bool,
    e: Entity,
    (mut c, o): (Mut<T>, Option<&Origine<T>>),
    voulue: impl Fn(T) -> T,
) {
    let avant = o.map(|o| o.0);
    let (couleur, origine) = repeinte(on, *c, avant, voulue);
    c.set_if_neq(couleur);
    match origine {
        Some(x) if avant != Some(x) => {
            commands.entity(e).try_insert(Origine(x));
        }
        None if avant.is_some() => {
            commands.entity(e).try_remove::<Origine<T>>();
        }
        _ => {}
    }
}

/// Contraste élevé : repeint les nœuds apparus ou changés (tous, quand le réglage change), et
/// rend leurs couleurs d'origine quand il cesse.
#[allow(clippy::type_complexity)]
pub fn contraster(
    mut commands: Commands,
    acces: Res<Accessibilite>,
    mut fonds: Query<
        (Entity, &mut BackgroundColor, Option<&Origine<BackgroundColor>>, Has<EtiquetteCarte>, &Node),
        Without<SansContraste>,
    >,
    mut textes: Query<(Entity, &mut TextColor, Option<&Origine<TextColor>>)>,
    mut traits: Query<(Entity, &mut BorderColor, Option<&Origine<BorderColor>>), Without<SansContraste>>,
    icones: Query<(Entity, Has<ContourAjoute>), With<Icone>>,
    mut fait: Local<bool>,
) {
    let tous = acces.is_changed() || !*fait;
    *fait = true;
    let on = acces.contraste;
    if !on && !tous {
        return;
    }
    for (e, c, o, etiquette, n) in &mut fonds {
        // Voile plein écran (sous le menu principal, sous les options) : il reste un voile, le
        // fond de la scène se voit encore ; les panneaux posés dessus sont opaques.
        if (tous || c.is_changed()) && (o.is_some() || !voile(n)) {
            repeindre(&mut commands, on, e, (c, o), |c| BackgroundColor(fond_voulu(c.0, etiquette)));
        }
    }
    for (e, c, o) in &mut textes {
        if tous || c.is_changed() {
            repeindre(&mut commands, on, e, (c, o), |c| TextColor(texte_contraste(c.0)));
        }
    }
    for (e, b, o) in &mut traits {
        if tous || b.is_changed() {
            repeindre(&mut commands, on, e, (b, o), bord_voulu);
        }
    }
    // Icônes : un contour clair, hors de leur place (il ne pousse rien).
    for (e, contour) in &icones {
        match (on, contour) {
            (true, false) => {
                commands.entity(e).try_insert((Outline::new(px(1), px(1), PAPIER), ContourAjoute));
            }
            (false, true) => {
                commands.entity(e).try_remove::<(Outline, ContourAjoute)>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couleurs_du_contraste() {
        assert_eq!(fond_contraste(PANNEAU).alpha(), 1.0, "panneaux opaques");
        assert_eq!(fond_contraste(Color::NONE), Color::NONE, "l'invisible le reste");
        assert_eq!(fond_voulu(Color::NONE, true), FOND_ETIQUETTE, "étiquette sur fond uni");
        assert_eq!(texte_contraste(DOUX), DOUX_CONTRASTE);
        assert_eq!(texte_contraste(PAPIER), PAPIER);
        assert_eq!(trait_contraste(TRAIT), TRAIT_CONTRASTE);
    }

    #[test]
    fn le_contraste_se_pose_suit_l_interface_et_se_retire() {
        let mut app = App::new();
        app.insert_resource(Accessibilite { contraste: true, ..default() }).add_systems(Update, contraster);
        let noeud = (Node::default(), BackgroundColor(PANNEAU), TextColor(DOUX), BorderColor::all(TRAIT));
        let n = app.world_mut().spawn(noeud).id();
        let couleurs = |app: &App| {
            let e = app.world().entity(n);
            let bord = e.get::<BorderColor>().unwrap().top;
            (e.get::<BackgroundColor>().unwrap().0, e.get::<TextColor>().unwrap().0, bord)
        };
        app.update();
        let repeint = (fond_contraste(PANNEAU), DOUX_CONTRASTE, TRAIT_CONTRASTE);
        assert_eq!(couleurs(&app), repeint);
        app.update();
        assert_eq!(couleurs(&app), repeint, "une seule fois");
        // L'interface change le texte pendant le contraste : c'est cette couleur qui revient.
        app.world_mut().entity_mut(n).insert(TextColor(PAPIER));
        app.update();
        assert_eq!(couleurs(&app).1, PAPIER, "déjà lisible");
        app.world_mut().resource_mut::<Accessibilite>().contraste = false;
        app.update();
        assert_eq!(couleurs(&app), (PANNEAU, PAPIER, TRAIT));
    }

    /// Un nœud retiré pendant l'image même où le contraste le repeint, ou rend ses couleurs : rien à noter, et pas d'erreur.
    #[test]
    fn un_noeud_retire_dans_la_meme_image() {
        fn retirer(mut commands: Commands, noeuds: Query<Entity, With<Node>>) {
            noeuds.iter().for_each(|e| commands.entity(e).despawn());
        }
        for repeint in [false, true] {
            let mut app = App::new();
            app.insert_resource(Accessibilite { contraste: true, ..default() });
            app.add_systems(Update, contraster).add_systems(PostUpdate, (retirer, contraster).chain_ignore_deferred());
            let noeud = (
                Node::default(),
                BackgroundColor(PANNEAU),
                TextColor(DOUX),
                BorderColor::all(TRAIT),
                Icone(String::new()),
            );
            if repeint {
                app.world_mut().spawn(noeud);
                app.world_mut().run_schedule(Update);
                app.world_mut().resource_mut::<Accessibilite>().contraste = false;
            } else {
                app.world_mut().spawn(noeud);
            }
            app.world_mut().run_schedule(PostUpdate);
            assert_eq!(app.world_mut().query::<&Node>().iter(app.world()).count(), 0);
        }
    }
}
