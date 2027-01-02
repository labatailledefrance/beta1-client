//! Images des symboles ([`crate::symboles`]) : ceux des unités de tous au démarrage, ceux de chaque joueur quand il prend un
//! régiment (H-03).

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::commandement;
use crate::state::StateRes;
use crate::symboles::{Peint, Symbole, Symboles, ranger};

pub(super) struct SymbolesPlugin;

impl Plugin for SymbolesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Symboles>()
            .add_message::<Peint>()
            .add_systems(Startup, (peindre, ranger).chain())
            .add_systems(Update, (peindre, ranger).chain());
    }
}

fn peindre(
    mut images: ResMut<Assets<Image>>,
    (state, faits): (Option<Res<StateRes>>, Res<Symboles>),
    mut peints: MessageWriter<Peint>,
) {
    let joueurs = state.iter().flat_map(|e| e.0.verrous.joueurs());
    for joueur in std::iter::once(0).chain(joueurs) {
        if faits.a(joueur) {
            continue;
        }
        let teintes = if joueur == 0 { commandement::AMIE } else { commandement::teintes_de(joueur) };
        for symbole in Symbole::TOUS {
            let (l, h) = (40, 28);
            let mut img = Image::new(
                Extent3d { width: l, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                commandement::pixels(symbole, (l, h), teintes),
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            );
            img.sampler = ImageSampler::nearest();
            peints.write(Peint { symbole, joueur, image: images.add(img) });
        }
    }
}
