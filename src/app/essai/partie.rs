//! Un début de partie tel que le vrai serveur l'envoie : le catalogue du jeu, ses textes, la partie officielle, vue de la
//! base, de la flotte ou d'ailleurs. La CI de beta1-server l'enregistre (`examples/partie`) et le publie en release.

use std::path::Path;

use beta1_common::protocol::FINGERPRINT;

/// Le scénario que joue la partie `scene`.
pub(crate) fn scenario(scene: &str) -> &str {
    match scene {
        "flotte" | "base" => "officiel",
        s => s,
    }
}

/// Les messages de la partie `scene`, dans l'ordre. Sans elle l'essai se saute ; il échoue là où elle est promise. Celle
/// d'un autre protocole se saute aussi : la version du serveur qui le parle n'a pas encore publié la sienne.
pub(crate) fn messages(scene: &str) -> Option<Vec<Vec<u8>>> {
    let dossier = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/generated/essai-partie");
    let Ok(octets) = std::fs::read(dossier.join(format!("{scene}.partie"))) else {
        assert!(!super::donnees_promises(), "partie « {scene} » absente de {}", dossier.display());
        eprintln!("pas de partie enregistrée : essai sauté");
        return None;
    };
    let (fingerprint, mut reste) = octets.split_first_chunk().unwrap();
    if *fingerprint != FINGERPRINT {
        eprintln!("partie enregistrée d'un autre protocole : essai sauté");
        return None;
    }
    let mut messages = Vec::new();
    while let Some((longueur, suite)) = reste.split_first_chunk() {
        let (m, suite) = suite.split_at(u32::from_le_bytes(*longueur) as usize);
        messages.push(m.to_vec());
        reste = suite;
    }
    Some(messages)
}
