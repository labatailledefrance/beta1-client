//! Annonces au joueur : un texte en haut de l'écran. Les modules l'envoient ([`Annonce`]) ;
//! l'interface seule l'affiche, dans son toast. Les aides qui annoncent prennent un
//! [`Annoncer`] : le toast dans l'interface, un envoi d'annonce ailleurs.

use bevy::prelude::*;

/// Texte à montrer au joueur, en haut de l'écran : les autres modules l'envoient, l'interface
/// seule l'affiche.
#[derive(Message)]
pub struct Annonce(pub String);

/// Ce qui montre un texte au joueur : le toast dans l'interface, un envoi d'[`Annonce`]
/// ailleurs. Les aides de l'interface prennent l'un ou l'autre.
pub trait Annoncer {
    /// Montre `texte`.
    fn montrer(&mut self, texte: String);
}

impl Annoncer for MessageWriter<'_, Annonce> {
    fn montrer(&mut self, texte: String) {
        self.write(Annonce(texte));
    }
}
