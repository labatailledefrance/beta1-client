//! Tile d'essai : une vraie tile encodée au format de la chaîne, décodée par le client.
//!
//! De l'ouest à l'est : la mer (cases 0 à 99), une grève basse (100 à 149, à 1 m), puis la
//! terre à 10 m, avec un bois de 60 cases de côté dans le coin sud-est, un bâtiment au centre
//! et une piste en dur ; une seule commune.

use beta1_common::codec::Writer;
use beta1_common::geo::{Pos, TileId};
use beta1_common::tile::codes::{OCC_SEA, PLACE_KINDS};
use beta1_common::tile::relief::{self, Nodes};
use beta1_common::tile::sections::{BITMAP_LEN, CELLS};
use beta1_common::tile::{self, Header, Section, SectionId};

/// Commune de la tile d'essai.
pub const COMMUNE: u32 = 29_019;
/// Bâtiment de la tile d'essai.
pub const BATIMENT: u64 = 300_445_226;

pub fn tile_en(ix: i32) -> TileId {
    TileId { ix, iy: 6838 }
}

pub fn centre(tile: TileId) -> Pos {
    Pos { tile, local: [0.0, 0.0] }
}

/// Trame zstd de blocs bruts (non compressés), écrite à la main.
pub fn zstd(d: &[u8]) -> Vec<u8> {
    let mut o = vec![0x28, 0xB5, 0x2F, 0xFD, 0b1010_0000];
    o.extend((d.len() as u32).to_le_bytes());
    let n = d.chunks(128 * 1024).count();
    for (k, c) in d.chunks(128 * 1024).enumerate() {
        o.extend(&(u32::from(k + 1 == n) | (c.len() as u32) << 3).to_le_bytes()[..3]);
        o.extend(c);
    }
    o
}

fn section(id: SectionId, brut: &[u8]) -> Section {
    Section { id, raw_len: brut.len(), data: zstd(brut) }
}

/// Anneaux d'un polygone, au 1/16 de mètre.
fn anneau(w: &mut Writer, points: &[[i64; 2]]) {
    w.varint(1);
    w.varint(points.len() as u64);
    let mut avant = [0, 0];
    for p in points {
        w.svarint(16 * p[0] - avant[0]);
        w.svarint(16 * p[1] - avant[1]);
        avant = [16 * p[0], 16 * p[1]];
    }
}

fn section_relief() -> Section {
    let mut g = Nodes::new(2);
    let cote = g.side;
    for (k, v) in g.cm.iter_mut().enumerate() {
        *v = match k % cote {
            0..100 => -200,
            100..=150 => 100,
            _ => 1000,
        };
    }
    section(SectionId::Relief, &relief::encode(&g, 10))
}

fn section_occupation() -> Section {
    let case = |k: usize| match (k % 500, k / 500) {
        (0..100, _) => OCC_SEA,
        (440.., 0..60) => 1,
        _ => 0,
    };
    section(SectionId::Occupation, &(0..CELLS).map(case).collect::<Vec<u8>>())
}

fn section_batiments() -> Section {
    let mut w = Writer::default();
    w.varint(1);
    w.varint(BATIMENT);
    // Nature, usages, hauteur et porte données : 9,5 m, porte sur le premier mur.
    w.bytes(&[0, 0, 255, 2 | 64]);
    w.varint(95);
    w.varint(0);
    w.varint(0);
    w.varint(1);
    anneau(&mut w, &[[0, 0], [20, 0], [20, 12], [0, 12]]);
    section(SectionId::Buildings, &w.buf)
}

fn section_lieux() -> Section {
    let mut w = Writer::default();
    w.varint(1);
    w.u8(PLACE_KINDS.iter().position(|k| *k == "Piste").unwrap() as u8);
    w.varint(7);
    w.string("Piste d'essai");
    w.string("Piste en dur");
    w.u8(3);
    w.varint(1);
    anneau(&mut w, &[[-100, 200], [400, 200], [400, 230], [-100, 230]]);
    section(SectionId::Places, &w.buf)
}

fn section_communes() -> Section {
    let mut w = Writer::default();
    w.varint(1);
    for v in [u64::from(COMMUNE), 200_000, 1200] {
        w.varint(v);
    }
    w.bytes(&vec![0; BITMAP_LEN]);
    section(SectionId::Communes, &w.buf)
}

fn encoder(id: TileId, sections: &[Section]) -> Vec<u8> {
    let h = Header { zone: id.zone(), ix: id.zone_ix(), iy: id.iy, flags: 1 | 2 | 4, ..Header::default() };
    tile::encode(&h, sections)
}

/// La tile d'essai, encodée.
pub fn tile_encodee(id: TileId) -> Vec<u8> {
    let s = [section_relief(), section_batiments(), section_occupation(), section_lieux(), section_communes()];
    encoder(id, &s)
}

/// Relief de 1 m d'un plateau à 10 m, qu'un fossé d'un mètre traverse du sud au nord entre deux nœuds de 4 m ; rien
/// d'autre dans la tile.
pub fn tile_a_fosse(id: TileId) -> Vec<u8> {
    let mut g = Nodes::new(1);
    let cote = g.side;
    for (k, v) in g.cm.iter_mut().enumerate() {
        *v = if (601..=602).contains(&(k % cote)) { 900 } else { 1000 };
    }
    let (base, fin) = relief::encode_two(&g, 10);
    encoder(id, &[section(SectionId::Relief, &base), section(SectionId::Relief1m, &fin)])
}

/// Pleine mer : une tile sans relief.
pub fn pleine_mer(id: TileId) -> Vec<u8> {
    encoder(id, &[])
}

/// La tile d'essai aux bâtiments illisibles.
pub fn batiments_illisibles(id: TileId) -> Vec<u8> {
    encoder(id, &[section_relief(), section(SectionId::Buildings, &[9, 9]), section_occupation()])
}
