//! Fonds des scènes des tutoriels, en pixels : de l'herbe, une rue, la mer, la côte… Calculés, comme les dessins : aucun
//! fichier à télécharger. Logique pure.

use beta1_common::affichage::tutoriels::FONDS;

/// Taille d'un fond (pixels).
pub const TAILLE: [u32; 2] = [160, 90];

/// Hasard fixe d'un pixel, de 0 à 255.
fn grain(x: i32, y: i32, graine: u32) -> i32 {
    let h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(graine.wrapping_mul(982_451_653));
    let h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 255) as i32
}

/// Le même, adouci : une maille de `pas` pixels, de 0 à 255.
fn doux(x: i32, y: i32, pas: i32, graine: u32) -> i32 {
    let (a, b, u, v) = (x / pas, y / pas, x % pas, y % pas);
    let rang = |b| grain(a, b, graine) * (pas - u) + grain(a + 1, b, graine) * u;
    (rang(b) * (pas - v) + rang(b + 1) * v) / (pas * pas)
}

fn herbe(x: i32, y: i32) -> u32 {
    match grain(x, y, 1) {
        ..5 => 0x7fb356,
        251.. => 0x33602f,
        _ => {
            let clair = doux(x, y, 14, 2) * 3 / 256 + i32::from(doux(x, y, 5, 3) > 190);
            [0x3f7035, 0x477a3a, 0x4f8440][clair.min(2) as usize]
        }
    }
}

/// Une rue et ses trottoirs, entre deux pelouses.
fn ville(x: i32, y: i32) -> u32 {
    match y {
        54 | 71 => 0x9a958a,
        62 if x % 12 < 7 => 0xd9d2c0,
        55..71 => [0x53565b, 0x4a4d52][usize::from(grain(x, y, 4) > 24)],
        50..54 | 72..76 => [0x7a766c, 0x8d887d][usize::from(x % 8 != 0)],
        _ => herbe(x, y),
    }
}

fn mer(x: i32, y: i32) -> u32 {
    let onde = (x + doux(x, y, 16, 5) / 24 + y / 5 * 9) % 26;
    match y % 5 {
        2 if onde < 7 => 0x5c9dc4,
        3 if (2..5).contains(&onde) => 0x8fc4dd,
        _ => [0x2a6189, 0x2f6b94][usize::from(doux(x, y, 20, 6) > 120)],
    }
}

/// La mer à gauche, une grève, puis l'herbe.
fn cote(x: i32, y: i32) -> u32 {
    let eau = 74 + doux(0, y, 12, 7) / 40;
    let sable = eau + 20 + doux(3, y, 9, 8) / 50;
    if x < eau - 2 {
        mer(x, y)
    } else if x < eau {
        0xcfe6ee
    } else if x < sable {
        [0xbfa971, 0xd8c48c][usize::from(grain(x, y, 9) > 12)]
    } else {
        herbe(x, y)
    }
}

/// L'herbe, la nuit.
fn nuit(x: i32, y: i32) -> u32 {
    let [_, r, v, b] = herbe(x, y).to_be_bytes().map(u32::from);
    ((r * 10 / 32 + 4) << 16) | ((v * 12 / 32 + 4) << 8) | (b * 20 / 32 + 18)
}

/// Une carte d'état-major : carroyage, bois, rivière et route.
fn carte(x: i32, y: i32) -> u32 {
    if x % 20 == 0 || y % 18 == 0 {
        0xcfc4a4
    } else if (y - 26 - doux(x, 0, 40, 10) / 9).abs() <= 1 {
        0x8fb3c4
    } else if y == 66 - x / 9 - doux(x, 1, 30, 11) / 20 {
        0xb98a62
    } else {
        [0xe3dabf, 0xc9d0a8][usize::from(doux(x, y, 16, 12) > 150)]
    }
}

/// Le ciel, et une bande d'herbe en bas.
fn ciel(x: i32, y: i32) -> u32 {
    match y {
        76.. => herbe(x, y),
        74..76 => 0x5f8f6a,
        // Un pixel sur deux mêle deux teintes voisines.
        _ => [0x6aa6cf, 0x78b0d5, 0x88bbdb, 0x9ac7e1, 0xb0d4e6][((y + (x + y) % 2) / 15).min(4) as usize],
    }
}

/// L'écran du jeu : son bandeau en haut, sa barre en bas.
fn ecran(x: i32, y: i32) -> u32 {
    match y {
        ..5 | 83.. => 0x0f141a,
        5 | 82 => 0x2e3a47,
        _ => herbe(x, y),
    }
}

/// Le fond de ce nom ; de l'herbe si aucun ne le porte.
fn fond(nom: &str) -> fn(i32, i32) -> u32 {
    match nom {
        "ville" => ville,
        "mer" => mer,
        "cote" => cote,
        "nuit" => nuit,
        "carte" => carte,
        "ciel" => ciel,
        "ecran" => ecran,
        _ => herbe,
    }
}

/// Pixels du fond de rang `k`, en RGBA.
pub fn pixels(k: u8) -> Vec<u8> {
    let f = fond(FONDS.get(usize::from(k)).copied().unwrap_or_default());
    let [l, h] = TAILLE.map(|x| x as i32);
    let points = (0..h).flat_map(|y| (0..l).map(move |x| (x, y)));
    points
        .flat_map(|(x, y)| {
            let [_, r, v, b] = f(x, y).to_be_bytes();
            [r, v, b, 255]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_fond_a_son_image() {
        let images: Vec<Vec<u8>> = (0..FONDS.len() as u8).map(pixels).collect();
        for (k, image) in images.iter().enumerate() {
            assert_eq!(image.len(), (TAILLE[0] * TAILLE[1] * 4) as usize, "{}", FONDS[k]);
            assert!(image.chunks(4).all(|p| p[3] == 255), "{} : opaque", FONDS[k]);
            assert!(!images[..k].contains(image), "{} : le même qu'un autre", FONDS[k]);
        }
    }

    #[test]
    fn la_cote_va_de_la_mer_a_l_herbe() {
        for y in 0..90 {
            assert_eq!(cote(0, y), mer(0, y));
            assert_eq!(cote(159, y), herbe(159, y));
            assert!((0..160).any(|x| cote(x, y) == 0xcfe6ee), "pas d'écume à la ligne {y}");
        }
    }
}
