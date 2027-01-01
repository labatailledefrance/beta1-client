//! Films des tutoriels (`tutoriels/<film>.ivf` de la publication d'assets) : AV1 8 bits 4:2:0, en conteneur IVF. Un
//! [`Lecteur`] les décode en boucle dans son thread, quelques images d'avance, jamais plus : arrêté, il attend.
//!
//! Analogie : un producteur et sa file bornée. Le décodeur remplit la file, l'écran la vide à la cadence du film, et la
//! file pleine suffit à faire patienter le décodeur.

use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use bevy::log::warn;
use bevy::platform::cell::SyncCell;
use re_rav1d::dav1d::{Decoder, Error, Picture, PixelLayout, PlanarImageComponent as Plan, Settings};

/// Taille d'un film au plus (octets), et ses côtés (px).
const OCTETS_MAX: usize = 10 << 20;
const COTES_MAX: [u32; 2] = [1280, 720];
/// Images au plus, et cadences admises (images par seconde).
const IMAGES_MAX: usize = 1800;
const CADENCES: [f32; 2] = [1.0, 60.0];
/// Images décodées d'avance.
const AVANCE: usize = 4;
/// Threads du décodeur, et images qu'il mène de front.
const THREADS: u32 = 4;
const DE_FRONT: u32 = 2;
/// En-têtes d'IVF : celui du fichier, puis celui de chaque image.
const ENTETE: usize = 32;
const ENTETE_IMAGE: usize = 12;

/// Un film reçu, dont on sait où est chaque image.
#[derive(Debug, PartialEq)]
pub struct Film {
    octets: Vec<u8>,
    images: Vec<Range<usize>>,
    /// Images par seconde.
    pub cadence: f32,
}

/// Une image décodée, en RGBA.
pub struct Photo {
    /// Son rang, compté sans retour à zéro d'une boucle à l'autre.
    pub rang: usize,
    pub cotes: [u32; 2],
    pub pixels: Vec<u8>,
}

fn u16_de(o: &[u8], k: usize) -> Option<u32> {
    Some(u16::from_le_bytes(o.get(k..k + 2)?.try_into().ok()?).into())
}

fn u32_de(o: &[u8], k: usize) -> Option<u32> {
    Some(u32::from_le_bytes(o.get(k..k + 4)?.try_into().ok()?))
}

fn u64_de(o: &[u8], k: usize) -> Option<u64> {
    Some(u64::from_le_bytes(o.get(k..k + 8)?.try_into().ok()?))
}

/// Des côtés pairs, dans les bornes.
fn cotes_valides([l, h]: [u32; 2]) -> bool {
    (2..=COTES_MAX[0]).contains(&l) && (2..=COTES_MAX[1]).contains(&h) && l % 2 == 0 && h % 2 == 0
}

impl Film {
    /// Lit un fichier IVF reçu du serveur de données.
    pub fn lire(octets: Vec<u8>) -> Result<Film, String> {
        if octets.len() > OCTETS_MAX {
            return Err(format!("{} octets", octets.len()));
        }
        Film::decouper(octets).ok_or_else(|| "pas un film AV1 lisible".to_owned())
    }

    fn decouper(octets: Vec<u8>) -> Option<Film> {
        let o = &octets[..];
        let entete = o.get(..4)? == b"DKIF" && u16_de(o, 6)? == ENTETE as u32 && o.get(8..12)? == b"AV01";
        if !entete || !cotes_valides([u16_de(o, 12)?, u16_de(o, 14)?]) {
            return None;
        }
        let (mut images, mut dates, mut k) = (Vec::new(), Vec::new(), ENTETE);
        while k < o.len() {
            let n = u32_de(o, k)? as usize;
            dates.push(u64_de(o, k + 4)?);
            let image = k + ENTETE_IMAGE..(k + ENTETE_IMAGE).checked_add(n)?;
            k = image.end;
            if n == 0 || k > o.len() || images.len() == IMAGES_MAX {
                return None;
            }
            images.push(image);
        }
        // Une date compte en `pas` / `par` secondes.
        let (par, pas) = (f64::from(u32_de(o, 16)?), f64::from(u32_de(o, 20)?));
        let duree = dates.last()?.checked_sub(*dates.first()?)? as f64 * pas / par;
        let cadence = ((images.len() - 1) as f64 / duree) as f32;
        (CADENCES[0]..=CADENCES[1]).contains(&cadence).then_some(Film { octets, images, cadence })
    }

    /// Combien d'images.
    pub fn images(&self) -> usize {
        self.images.len()
    }

    /// Durée d'une boucle (centièmes de seconde).
    pub fn duree(&self) -> f32 {
        self.images.len() as f32 * 100.0 / self.cadence
    }
}

/// Une image décodée en RGBA : luminance et teintes de BT.709, en plage limitée.
fn convertir(p: &Picture, rang: usize) -> Result<Photo, String> {
    let cotes = [p.width(), p.height()];
    if p.bit_depth() != 8 || p.pixel_layout() != PixelLayout::I420 || !cotes_valides(cotes) {
        return Err(format!("{} × {} px, {} bits", cotes[0], cotes[1], p.bit_depth()));
    }
    let [l, h] = cotes.map(|x| x as usize);
    let [y, u, v] = [Plan::Y, Plan::U, Plan::V].map(|k| (p.plane(k), p.stride(k) as usize));
    let mut pixels = vec![255; l * h * 4];
    for (n, ligne) in pixels.chunks_exact_mut(l * 4).enumerate() {
        let (y, u, v) = (&y.0[n * y.1..][..l], &u.0[n / 2 * u.1..][..l / 2], &v.0[n / 2 * v.1..][..l / 2]);
        for (((deux, y), u), v) in ligne.as_chunks_mut::<8>().0.iter_mut().zip(y.as_chunks::<2>().0).zip(u).zip(v) {
            let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
            let teinte = [459 * v, -55 * u - 136 * v, 541 * u];
            for (pixel, y) in deux.as_chunks_mut::<4>().0.iter_mut().zip(y) {
                let clair = 298 * (i32::from(*y) - 16) + 128;
                for (c, t) in pixel.iter_mut().zip(teinte) {
                    *c = ((clair + t) >> 8).clamp(0, 255) as u8;
                }
            }
        }
    }
    Ok(Photo { rang, cotes, pixels })
}

/// Décode un film, encore et encore, tant que `rendre` en veut.
fn decoder(film: &Film, mut rendre: impl FnMut(Photo) -> bool) -> Result<(), String> {
    let refus = |e: Error| e.to_string();
    let mut reglages = Settings::new();
    reglages.set_n_threads(THREADS);
    reglages.set_max_frame_delay(DE_FRONT);
    reglages.set_frame_size_limit(COTES_MAX[0] * COTES_MAX[1]);
    let mut d = Decoder::with_settings(&reglages).map_err(refus)?;
    for boucle in 0.. {
        let (debut, mut sorties) = (boucle * film.images(), 0);
        // L'image suivante, s'il y en a une ; `false` : on n'en veut plus.
        let mut sortir = |d: &mut Decoder| match d.get_picture() {
            Ok(p) => {
                sorties += 1;
                let rang = p.timestamp().and_then(|t| usize::try_from(t).ok()).unwrap_or(0);
                Ok(Some(rendre(convertir(&p, debut + rang)?)))
            }
            Err(Error::Again) => Ok(None),
            Err(e) => Err(refus(e)),
        };
        for (k, image) in film.images.iter().enumerate() {
            let mut envoi = d.send_data(film.octets[image.clone()].to_vec(), None, i64::try_from(k).ok(), None);
            loop {
                let sortie = sortir(&mut d)?;
                match (sortie, envoi) {
                    (Some(false), _) => return Ok(()),
                    (_, Ok(())) => break,
                    // Rien ne sort et rien n'entre : il ne s'en remettra pas.
                    (None, Err(Error::Again)) if d.send_pending_data().is_err() => {
                        return Err("décodeur bloqué".to_owned());
                    }
                    (None, Err(Error::Again)) => break,
                    (Some(true), Err(Error::Again)) => envoi = d.send_pending_data(),
                    (_, Err(e)) => return Err(refus(e)),
                }
            }
        }
        while let Some(encore) = sortir(&mut d)? {
            if !encore {
                return Ok(());
            }
        }
        if sorties == 0 {
            return Err("aucune image".to_owned());
        }
        d.flush();
    }
    Ok(())
}

/// Un film qui se décode dans son thread ; lâché, le thread s'arrête.
pub struct Lecteur {
    film: Arc<Film>,
    photos: SyncCell<Receiver<Result<Photo, String>>>,
    /// Décodée, pas encore l'heure.
    suivante: Option<Photo>,
    /// Rang de celle qu'on montre.
    montree: Option<usize>,
}

impl Lecteur {
    pub fn lancer(film: Arc<Film>) -> Lecteur {
        let (vers, photos) = sync_channel(AVANCE);
        let rendre = |vers: &SyncSender<_>, x| vers.send(x).is_ok();
        let sien = film.clone();
        let fil = std::thread::Builder::new().name("film".into()).spawn(move || {
            if let Err(e) = decoder(&sien, |p| rendre(&vers, Ok(p))) {
                rendre(&vers, Err(e));
            }
        });
        if let Err(e) = fil {
            warn!("film de tutoriel : {e}");
        }
        Lecteur { film, photos: SyncCell::new(photos), suivante: None, montree: None }
    }

    pub fn film(&self) -> &Film {
        &self.film
    }

    /// On en a déjà montré une image.
    pub fn commence(&self) -> bool {
        self.montree.is_some()
    }

    /// Ce qu'il faut montrer pour en être à l'image `voulue`, rien si c'est déjà fait ; et si le décodeur y est.
    pub fn image(&mut self, voulue: usize) -> Result<(Option<Photo>, bool), String> {
        let mut choisie: Option<Photo> = None;
        while self.montree.is_none_or(|m| m < voulue) {
            let photo = match self.suivante.take() {
                Some(p) => p,
                None => match self.photos.get().try_recv() {
                    Ok(p) => p?,
                    Err(TryRecvError::Disconnected) => return Err("décodeur arrêté".to_owned()),
                    Err(TryRecvError::Empty) => break,
                },
            };
            if photo.rang > voulue && self.montree.is_some() {
                self.suivante = Some(photo);
                break;
            }
            self.montree = Some(photo.rang);
            choisie = Some(photo);
        }
        let a_l_heure = self.suivante.is_some() || self.montree.is_some_and(|m| m >= voulue);
        Ok((choisie, a_l_heure))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Deux secondes à 24 images par seconde : quatre carrés (rouge, vert, bleu, gris), une barre blanche qui les traverse.
    const ESSAI: &[u8] = include_bytes!("../../essais/films/essai.ivf");

    pub(crate) fn film() -> Film {
        Film::lire(ESSAI.to_vec()).unwrap()
    }

    /// L'essai, ces octets mis à cette place.
    fn change(place: usize, octets: &[u8]) -> Result<Film, String> {
        let mut o = ESSAI.to_vec();
        o[place..place + octets.len()].copy_from_slice(octets);
        Film::lire(o)
    }

    #[test]
    fn un_film_se_lit() {
        let f = film();
        assert_eq!(f.images(), 48);
        assert!((f.cadence - 24.0).abs() < 0.01 && (f.duree() - 200.0).abs() < 0.1, "{} {}", f.cadence, f.duree());
    }

    #[test]
    fn un_fichier_douteux_est_refuse() {
        for n in [0, 3, ENTETE, ENTETE + 5, ESSAI.len() - 1] {
            assert!(Film::lire(ESSAI[..n].to_vec()).is_err(), "coupé à {n}");
        }
        assert!(Film::lire(vec![0; OCTETS_MAX + 1]).is_err(), "trop gros");
        assert!(change(0, b"RIFF").is_err() && change(8, b"VP90").is_err(), "un autre format");
        for l in [0u16, 321, 4096] {
            assert!(change(12, &l.to_le_bytes()).is_err(), "{l} px de large");
        }
        for par in [0u32, 1000] {
            assert!(change(16, &par.to_le_bytes()).is_err(), "{par} images par seconde");
        }
        assert!(change(ENTETE, &u32::MAX.to_le_bytes()).is_err(), "une image sans fin");
        assert!(change(ENTETE, &[0; 4]).is_err(), "une image vide");
    }

    #[test]
    fn il_se_decode_en_boucle_et_dans_l_ordre() {
        let (f, mut rangs) = (film(), Vec::new());
        decoder(&f, |p| {
            let couleur = |x: usize, y: usize| p.pixels[(y * 320 + x) * 4..][..4].to_vec();
            for (x, y, voulue) in [(4, 4, [200, 40, 30]), (316, 4, [40, 170, 60]), (4, 176, [40, 70, 200])] {
                let vue = couleur(x, y);
                let proche = vue.iter().zip(voulue).all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 12);
                assert!(proche && vue[3] == 255, "image {}, en {x}, {y} : {vue:?} au lieu de {voulue:?}", p.rang);
            }
            rangs.push(p.rang);
            rangs.len() < 110
        })
        .unwrap();
        assert_eq!(rangs, (0..110).collect::<Vec<_>>());
    }

    #[test]
    fn des_octets_au_hasard_ne_le_font_pas_tomber() {
        for graine in 1..40usize {
            let mut f = film();
            for k in (ENTETE + ENTETE_IMAGE..f.octets.len()).step_by(7 * graine) {
                f.octets[k] ^= (k * graine) as u8;
            }
            let mut n = 0;
            let _ = decoder(&f, |_| {
                n += 1;
                n < 60
            });
        }
    }

    #[test]
    fn le_lecteur_donne_l_image_demandee() {
        let (mut l, debut) = (Lecteur::lancer(Arc::new(film())), Instant::now());
        let mut aller = |voulue| {
            let mut vue = None;
            loop {
                let (photo, a_l_heure) = l.image(voulue).unwrap();
                vue = photo.map(|p| p.rang).or(vue);
                if a_l_heure {
                    return vue;
                }
                assert!(debut.elapsed() < Duration::from_secs(30), "l'image {voulue} ne vient pas");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert_eq!([0, 0, 1, 9, 50].map(&mut aller), [Some(0), None, Some(1), Some(9), Some(50)]);
    }
}
