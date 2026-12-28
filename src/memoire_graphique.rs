//! Mémoire de la carte graphique : des tampons et des blocs petits, rendus dès qu'ils sont vides (E-01, A-01).
//!
//! Bevy range les sommets de milliers de maillages dans quelques grands tampons, qui grossissent par copie : à chaque
//! agrandissement, l'ancien et le nouveau coexistent. À 512 Mio par tampon, une ville entière demande d'un coup un
//! demi-gigaoctet de trop, et le jeu se ferme. Plus petits, ils se remplissent mieux ; il en faut quelques dizaines, ce
//! qui ne se voit pas dans le temps de rendu. C'est le choix d'une base qui découpe ses fichiers en segments.

use bevy::prelude::*;
use bevy::render::mesh::allocator::MeshAllocatorSettings;
use bevy::render::settings::{MemoryHints, WgpuSettings};
use bevy::render::slab_allocator::SlabAllocatorSettings;
use bevy::render::{RenderApp, RenderPlugin};

/// Taille d'un tampon de maillages, au plus (octets) : celle d'un bloc de mémoire de wgpu ([`moteur`]). Un maillage
/// de plus de la moitié a son propre tampon.
const TAMPON: u64 = 64 << 20;

/// Le rendu de Bevy, qui demande à la carte des blocs de 8 à 64 Mio (128 à 256 par défaut).
pub fn moteur() -> RenderPlugin {
    let reglages = WgpuSettings { memory_hints: MemoryHints::MemoryUsage, ..default() };
    RenderPlugin { render_creation: reglages.into(), ..default() }
}

pub struct MemoireGraphiquePlugin;

impl Plugin for MemoireGraphiquePlugin {
    fn build(&self, app: &mut App) {
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        let tampons = SlabAllocatorSettings { max_slab_size: TAMPON, large_threshold: TAMPON / 2, ..default() };
        r.insert_resource(MeshAllocatorSettings { slab_allocator_settings: tampons, ..default() });
    }
}
