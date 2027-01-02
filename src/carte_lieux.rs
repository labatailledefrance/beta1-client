//! Lieux d'intérêt sur la carte et le globe : `lieux.bin` de la publication, où le scénario pose ses bases
//! avancées, ses poches de survivants et d'autres lieux, un symbole par lieu (disque face à la caméra), le nom de ceux
//! dont le mod le demande (FOB, CTM, poches), un bouton par catégorie dans le menu Filtres, gardé dans les
//! préférences du joueur, et un pour toutes les usines ; de loin, les plus importants seuls ([`crate::importance`]). Un lieu à garder (LOCATIONS) est cerné d'un anneau, entier s'il est tenu, entamé
//! tant que sa garnison n'est pas au complet ; une centrale en a un second, la part de son redémarrage (G-04) ;
//! sous le curseur, une bulle dit son nom, ce qu'il est, ce qui lui manque et ce qu'il produit (A-09).
//! Couleurs pour daltoniens : une paire (couleur, forme) par catégorie ; contraste élevé : symboles cernés de
//! noir. Logique pure dans [`crate::lieux`].

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, Escale as TypeEscale, TypeLieu};
use beta1_common::communes::Commune;
use beta1_common::geo::{Pos, TileId};
use beta1_common::lieux::{Lieu, Lieux};
use beta1_common::protocol::{DepotVue, EndroitVu, Garde as GardeStocks, Port, ProductionVue};

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::batiments::{LieuDit, Vocation};
use crate::calques::SectionLieux;
use crate::chargement::{ChargementRes, Etape, Signaler};
use crate::communes::CommunesRes;
use crate::donnees::{self, DonneesRes};
use crate::energie::{Courant, Etape as EtapeCentrale, Reseaux};
use crate::fret::Quai;
use crate::garnisons::{Garde, Types};
use crate::importance::{Habitants, ecarts};
use crate::interface::SourisSurInterface;
use crate::lieux::{Boutons, Categories, ECHELLE_NOMS, Forme};
use crate::options::elements::Element;
use crate::production::Site;
use crate::reseau::Requetes;
use crate::state::{Cle, ClientState, StateRes};
use crate::terrain::{LieuxDits, SituerLieux, Terrain};
use crate::textes::Textes;

/// Un port où un navire fait escale, une gare où un train s'arrête.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Escale<'a> {
    pub pos: Pos,
    pub nom: &'a str,
    /// Sa portée, son débit, ses quais.
    pub genre: TypeEscale,
    /// Il a sa garnison.
    pub tenu: bool,
}

/// Nom du fichier de préférence.
const CLE: &str = "lieux.boutons";
/// Rayon d'un symbole (pixels).
const PIXELS: f32 = 5.0;
/// Rayon de l'anneau d'un lieu à garder, pour un symbole de 1.
const ANNEAU: f32 = 1.7;
/// Rayon de celui du redémarrage d'une centrale.
const ANNEAU_CENTRALE: f32 = 2.3;
/// Un lieu est sous le curseur à cette distance (pixels).
const SURVOL: f32 = 10.0;
/// Un port est autour d'une tile à moins de cela de son centre (m) : de quoi couvrir la tile et ses voisines.
const AUTOUR: f32 = 2000.0;
/// De combien un nom monte au plus, pour ne pas en couvrir un autre ou une icône (px d'interface) : plus haut, on ne
/// saurait plus de quel lieu il est.
const ECART_NOM: f32 = 80.0;

#[derive(Clone, Copy)]
struct Req;

/// Lieux et boutons.
#[derive(Resource, Default)]
pub(crate) struct CarteLieux {
    lieux: Option<Lieux>,
    demande: bool,
    /// Le scénario y a posé les siens.
    du_scenario: bool,
    /// Les catégories du serveur, une fois connu son contenu.
    categories: Option<Categories>,
    /// À quelle distance chacun est d'un plus important ; vide : pas encore calculé.
    ecarts: Vec<f32>,
    /// Le type de chacun, d'après le catalogue.
    types: Types,
    /// Le terrain ne sait pas encore lesquels sont à occuper.
    a_situer: bool,
    /// Ceux où l'on s'instruit (G-06).
    camps: Vec<usize>,
    /// Ceux qui produisent : usines, raffineries (A-09).
    sites: Vec<usize>,
    /// Ceux où un navire ou un train s'arrête (D-03) : ports et gares.
    ports: Vec<usize>,
    /// Les centrales et les usines d'eau (G-04), une fois les communes lues.
    reseaux: Option<Reseaux>,
    boutons: Boutons,
    /// Boutons et étiquettes à refaire : les lieux ont changé.
    a_refaire: bool,
    /// Une ligne du menu par catégorie présente.
    lignes: Vec<Entity>,
    etiquettes: Vec<Etiquette>,
}

/// Le nom d'un lieu, écrit sur la carte.
struct Etiquette {
    /// Son texte.
    entite: Entity,
    /// Rang du lieu.
    lieu: usize,
    /// Rang de la poche dans le scénario, si c'en est une.
    poche: Option<usize>,
}

#[cfg(test)]
impl CarteLieux {
    /// Prend `lieux` pour ceux de la publication, comme s'ils venaient d'arriver.
    pub(crate) fn poser(&mut self, lieux: Lieux) {
        (self.lieux, self.demande, self.du_scenario) = (Some(lieux), true, false);
        self.types = Types::default();
    }

    /// Ceux de la publication et du scénario, une fois lus.
    pub(crate) fn connus(&self) -> Option<&Lieux> {
        self.lieux.as_ref()
    }
}

impl CarteLieux {
    /// Nom d'un dépôt dans les listes ([`crate::lieux::nom_depot`]).
    pub(crate) fn nom_depot(&self, d: &DepotVue) -> String {
        crate::lieux::nom_depot(d, self.lieux.as_ref())
    }

    /// Rang du lieu qu'est un bâtiment : celui dont la place est dans son emprise (`contient`), ou sa mairie, pour un hôtel
    /// de ville (`mairie`) ; `centre` : le sien.
    pub(crate) fn du_batiment(&self, centre: Pos, mairie: bool, contient: impl Fn(Pos) -> bool) -> Option<usize> {
        let l = self.lieux.as_ref()?;
        let hotel_de_ville = mairie.then(|| crate::lieux::mairie_en(l, centre)).flatten();
        hotel_de_ville.or_else(|| crate::lieux::dans(l, centre.tile, contient))
    }

    /// Code de la catégorie du lieu `k`.
    pub(crate) fn categorie(&self, k: usize) -> Option<u8> {
        self.lieux.as_ref()?.lieux().get(k).map(|l| l.categorie)
    }

    /// Ce qu'on dit du lieu `k` : son nom, ce qu'il est, où en sont sa garnison, son courant et sa production.
    pub(crate) fn decrire(&self, s: &ClientState, textes: Option<&Textes>, k: usize) -> Option<Dit> {
        let lieu = self.lieux.as_ref()?.lieux().get(k)?;
        let categorie = self.categories.as_ref().and_then(|x| x.get(lieu.categorie)).zip(textes);
        let categorie = categorie.map(|(x, t)| t.nom_categorie(&x.id)).unwrap_or_default();
        let garde = self.garde(s, k).zip(s.catalogue.as_ref()).zip(textes);
        let dessous = garde.map(|((g, catalogue), t)| {
            let courant = self.dire_courant(s, k, &g, catalogue, t);
            courant.into_iter().chain(self.dire_production(s, k, &g, catalogue, t)).collect()
        });
        Some(Dit {
            nom: lieu.nom.clone(),
            genre: garde.map_or(categorie, |((g, _), t)| t.texte(&format!("lieu-{}", g.genre.id))),
            garnison: garde.map(|((g, catalogue), t)| g.phrase(catalogue, t)),
            dessous: dessous.unwrap_or_default(),
        })
    }

    /// Ce dépôt porte les stocks d'un lieu de la carte.
    pub(crate) fn a_un_lieu(&self, d: &DepotVue) -> bool {
        self.lieux.as_ref().is_some_and(|l| crate::lieux::lieu_du_depot(l, d).is_some())
    }

    /// Nom de ce qui garde des stocks : un lieu ou un dépôt par sa place, un véhicule ou un navire par ce qu'il est.
    pub(crate) fn nom_des_stocks(&self, s: &ClientState, textes: &Textes, e: &EndroitVu) -> String {
        let mobile = match e.garde {
            GardeStocks::Vehicule(n) | GardeStocks::Cale(n) => s.nom_de(textes, n),
            _ => None,
        };
        mobile.unwrap_or_else(|| crate::lieux::nom_des_stocks(e.garde, e.pos, self.lieux.as_ref()))
    }

    /// Où en est la garde du lieu `k` ; `None` : il s'utilise sans garnison.
    fn garde<'a>(&self, s: &'a ClientState, k: usize) -> Option<Garde<'a>> {
        self.types.garde(s.catalogue.as_ref()?, self.lieux.as_ref()?, &s.garnisons, k)
    }

    /// Où en est la centrale qu'est le lieu `k`, s'il en est une.
    fn centrale(&self, s: &ClientState, k: usize) -> Option<EtapeCentrale> {
        Some(s.energie.centrale(self.reseaux.as_ref()?.centrale(k)?))
    }

    /// D'où le lieu `k`, tenu, a son courant.
    fn courant(&self, s: &ClientState, k: usize) -> Option<Courant> {
        Some(s.energie.courant(self.lieux.as_ref()?.rang(k)?))
    }

    /// Ce que dit la bulle du lieu `k`, gardé par `g`, de son courant ou de son redémarrage.
    fn dire_courant(&self, s: &ClientState, k: usize, g: &Garde, c: &Catalogue, t: &Textes) -> Option<String> {
        if let Some(e) = self.centrale(s, k) {
            return Some(e.phrase(g.genre.redemarrage.as_ref(), g.tenu(), c, t));
        }
        let groupes = g.genre.groupes.filter(|_| g.tenu())?;
        Some(self.courant(s, k)?.phrase(groupes.ressource, c, t))
    }

    /// La commune a l'eau du robinet : son usine est tenue et a du courant, ou elle n'en a pas besoin (G-04) ;
    /// `None` : pas encore connu.
    pub(crate) fn eau(&self, s: &ClientState, commune: &Commune) -> Option<bool> {
        let Some(usine) = commune.usine else { return Some(true) };
        let k = self.reseaux.as_ref()?.usine(usine)?;
        Some(self.garde(s, k)?.tenu() && self.courant(s, k)? != Courant::Sans)
    }

    /// Ce que dit la bulle du lieu `k`, gardé par `g`, de sa production et de ses arrivages (G-03) : une raffinerie
    /// d'outre-mer reçoit son pétrole et le raffine.
    fn dire_production(&self, s: &ClientState, k: usize, g: &Garde, c: &Catalogue, t: &Textes) -> Option<String> {
        let arrivage = s.tick.filter(|_| g.il_faut == 0).and_then(|n| crate::production::prochain_arrivage(g.genre, n));
        let produit = (g.tenu() && !g.genre.recettes.is_empty()).then_some(());
        let produit = produit.and_then(|()| self.lieux.as_ref()?.rang(k)).map(|cle| {
            s.productions.get(&cle).map_or_else(
                || "ne produit rien : à choisir dans le menu Production".to_owned(),
                |v| crate::production::phrase(v, c, t),
            )
        });
        let dit: Vec<String> = produit.into_iter().chain(arrivage).collect();
        (!dit.is_empty()).then(|| dit.join(" · "))
    }

    /// Usines et raffineries tenues (A-09).
    pub(crate) fn sites(&self, s: &ClientState, t: &Textes) -> Vec<Site> {
        self.sites.iter().filter_map(|k| self.site_en(s, t, *k)).collect()
    }

    /// Le site qu'est le lieu `k`, tenu.
    fn site_en(&self, s: &ClientState, t: &Textes, k: usize) -> Option<Site> {
        let (l, garde) = (self.lieux.as_ref()?, self.garde(s, k).filter(Garde::tenu)?);
        let cle = l.rang(k)?;
        Some(Site::new(cle, l.lieux().get(k)?, garde.genre, s.productions.get(&cle), s.catalogue.as_ref()?, t))
    }

    /// Le site `cle`, s'il est tenu.
    pub(crate) fn site(&self, s: &ClientState, t: &Textes, (categorie, rang): Cle) -> Option<Site> {
        self.site_en(s, t, self.lieux.as_ref()?.indice(categorie, rang)?)
    }

    /// La clé du lieu `k`, si c'est une usine ou une raffinerie tenue.
    pub(crate) fn site_du_lieu(&self, s: &ClientState, k: usize) -> Option<Cle> {
        self.sites.binary_search(&k).ok()?;
        self.garde(s, k).filter(Garde::tenu)?;
        self.lieux.as_ref()?.rang(k)
    }

    /// Les dépôts reçus du site `cle`.
    pub(crate) fn depots_du_site<'a>(&self, s: &'a ClientState, (categorie, rang): Cle) -> Vec<&'a DepotVue> {
        let Some((l, k)) = self.lieux.as_ref().and_then(|l| Some((l, l.indice(categorie, rang)?))) else {
            return Vec::new();
        };
        s.depots.iter().filter(|d| crate::lieux::lieu_du_depot(l, d) == Some(k)).collect()
    }

    /// Ports et gares tenus, où un navire ou un train peut charger et décharger (D-03).
    pub(crate) fn quais(&self, s: &ClientState) -> Vec<Quai> {
        let (Some(l), Some(c)) = (&self.lieux, &s.catalogue) else { return Vec::new() };
        let corps = c.sante().map(|x| x.corps.0);
        let quai = |&k: &usize| {
            let garde = self.garde(s, k).filter(Garde::tenu)?;
            let (lieu, (categorie, rang)) = (l.lieux().get(k)?, l.rang(k)?);
            let port = Port { categorie, rang };
            Some(Quai::new((port, &lieu.nom, lieu.pos), garde.genre, garde.il_faut == 0, &s.depots, corps))
        };
        self.ports.iter().filter_map(quai).collect()
    }

    /// Ports où un navire fait escale, tenus ou non.
    pub(crate) fn escales(&self, s: &ClientState) -> Vec<Escale<'_>> {
        self.ports.iter().filter_map(|&k| self.escale(s, k)).filter(|e| !e.genre.rail).collect()
    }

    /// On sait où sont les ports.
    pub(crate) fn places(&self) -> bool {
        !self.ports.is_empty()
    }

    /// Les ports les plus proches de la tile `t`, tenus ou non : leur position dans son repère.
    pub(crate) fn ports_autour(&self, s: &ClientState, t: TileId) -> Vec<[f32; 2]> {
        let centre = Pos { tile: t, local: [0.0; 2] };
        let places = self.escales(s).into_iter().map(|e| centre.vector_to(e.pos));
        places.filter(|[x, y]| x.hypot(*y) < AUTOUR).collect()
    }

    /// Donne son type à chaque lieu, d'après le catalogue ; ce qui s'en déduit est à refaire.
    fn typer(&mut self, catalogue: &Catalogue) {
        let types = self.lieux.as_ref().map(|l| Types::new(catalogue, l)).unwrap_or_default();
        let ceux = |garder: fn(&TypeLieu) -> bool| types.ceux(catalogue, garder);
        let (camps, sites) = (ceux(|t| t.instruction), ceux(|t| !t.recettes.is_empty()));
        let ports = ceux(|t| t.escale.is_some());
        (self.camps, self.sites, self.ports, self.types) = (camps, sites, ports, types);
        (self.ecarts, self.reseaux, self.a_situer) = (Vec::new(), None, true);
    }

    /// Ce pour quoi on tient le lieu `k`, `l` ; `None` : il ne s'occupe pas. Une base d'hélicoptères est un aérodrome.
    fn vocation(&self, c: &Catalogue, k: usize, l: &Lieu) -> Option<Vocation> {
        match Vocation::de_categorie(l.categorie)? {
            Vocation::Militaire if self.types.genre(c, k).is_some_and(|t| t.entretien) => Some(Vocation::Aerien),
            v => Some(v),
        }
    }

    /// Lieux dont un bâtiment prend le modèle, par tile ; les mairies, les tiles les disent elles-mêmes.
    fn a_batir(&self, c: &Catalogue) -> LieuxDits {
        let mut par_tile: BTreeMap<TileId, Vec<LieuDit>> = BTreeMap::new();
        for (k, l) in self.lieux.iter().flat_map(Lieux::lieux).enumerate() {
            if let Some(vocation) = self.vocation(c, k, l).filter(|v| *v != Vocation::Mairie) {
                par_tile.entry(l.pos.tile).or_default().push(LieuDit { vocation, pos: l.pos.local });
            }
        }
        Arc::new(par_tile)
    }

    /// Lieux à occuper à moins de `portee` m de `centre`.
    pub(crate) fn a_tenir(&self, s: &ClientState, centre: Pos, portee: f32) -> Vec<ATenir> {
        let (Some(c), Some(l)) = (&s.catalogue, &self.lieux) else { return Vec::new() };
        let ici = l.lieux().iter().enumerate().filter(|(_, l)| l.pos.distance(centre) <= portee);
        let un = |(k, l): (usize, &Lieu)| {
            let mairie = self.vocation(c, k, l)? == Vocation::Mairie;
            // Avant le premier tick reçu, on ne sait pas qui garde quoi.
            let garde = self.garde(s, k).filter(|g| g.il_faut == 0 || s.tick.is_some());
            let tenu = garde.map(|g| g.tenu()).or_else(|| l.d_office().then_some(true));
            Some(ATenir { rang: k, pos: l.pos, mairie, tenu })
        };
        ici.filter_map(un).collect()
    }

    /// Couleur de la catégorie `code`.
    fn couleur(&self, code: u8) -> Color {
        let daltonisme = crate::accessibilite::daltonisme();
        let [r, g, b] = self.categories.as_ref().map_or([200; 3], |c| c.couleur(code, daltonisme));
        Color::srgb_u8(r, g, b)
    }

    /// Lieux qu'on voit à `echelle` mètres par pixel : ceux des catégories que montre le joueur, les plus importants seuls
    /// quand on s'éloigne ; les usines, selon leur filtre : tenues, elles se voient de partout.
    fn montres<'a>(&'a self, s: &'a ClientState, echelle: f32) -> impl Fn(usize, &Lieu) -> bool + 'a {
        let usines = self.boutons.usines();
        let montrees = self.categories.as_ref().map(|c| c.montrees(&self.boutons, echelle)).unwrap_or_default();
        move |k, l| {
            let usine = self.sites.binary_search(&k).is_ok();
            if usine && !usines {
                return false;
            }
            let tenue = usine && self.garde(s, k).is_some_and(|g| g.tenu());
            let ecart = montrees.get(usize::from(l.categorie)).copied().flatten();
            tenue || ecart.is_some_and(|voulu| self.ecarts.get(k).is_none_or(|e| *e >= voulu))
        }
    }

    /// L'escale qu'est le lieu `k`, s'il en est une.
    fn escale(&self, s: &ClientState, k: usize) -> Option<Escale<'_>> {
        let garde = self.garde(s, k)?;
        let (lieu, genre) = (self.lieux.as_ref()?.lieux().get(k)?, garde.genre.escale?);
        Some(Escale { pos: lieu.pos, nom: &lieu.nom, genre, tenu: garde.tenu() })
    }

    /// La gare la plus proche de `p`, s'il est à sa portée : c'est là que le serveur envoie un train (D-03).
    pub(crate) fn gare_en(&self, s: &ClientState, p: Pos) -> Option<Escale<'_>> {
        let ici = |&k: &usize| {
            let e = self.escale(s, k).filter(|e| e.genre.rail)?;
            let d = e.pos.distance(p);
            (d <= e.genre.portee).then_some((d, e))
        };
        self.ports.iter().filter_map(ici).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    /// L'escale où est un navire ou un train.
    pub(crate) fn escale_de(&self, s: &ClientState, p: Port) -> Option<Escale<'_>> {
        self.escale(s, self.lieux.as_ref()?.indice(p.categorie, p.rang)?)
    }

    /// Où est un port ou une gare.
    pub(crate) fn position(&self, p: Port) -> Option<Pos> {
        let l = self.lieux.as_ref()?;
        Some(l.lieux().get(l.indice(p.categorie, p.rang)?)?.pos)
    }

    /// Nom d'un port ou d'une gare.
    pub(crate) fn nom_port(&self, p: Port) -> String {
        let lieu = self.lieux.as_ref().and_then(|l| l.lieux().get(l.indice(p.categorie, p.rang)?));
        lieu.map_or_else(|| "ce lieu".to_owned(), |x| x.nom.clone())
    }

    /// Ce que fait chaque site, et où (A-09).
    pub(crate) fn productions<'a>(&'a self, s: &'a ClientState) -> impl Iterator<Item = (Pos, &'a ProductionVue)> + 'a {
        let ou = move |v: &ProductionVue| {
            let l = self.lieux.as_ref()?;
            Some(l.lieux().get(l.indice(v.categorie, v.rang)?)?.pos)
        };
        s.productions.values().filter_map(move |v| Some((ou(v)?, v)))
    }

    /// Nom du lieu posé en `pos`, d'un type que retient `garder` : une alerte ne dit que sa place.
    pub(crate) fn nom_en(&self, s: &ClientState, pos: Pos, garder: impl Fn(&TypeLieu) -> bool) -> Option<&str> {
        let types = s.catalogue.as_ref()?.lieux().iter().filter(|t| garder(t));
        crate::lieux::nom_en(self.lieux.as_ref()?, types.map(|t| t.categorie), pos)
    }

    /// Camps d'entraînement de la carte (G-06), et leur garde.
    pub(crate) fn camps<'a>(&'a self, s: &'a ClientState) -> Vec<(&'a Lieu, Garde<'a>)> {
        let Some(l) = &self.lieux else { return Vec::new() };
        self.camps.iter().filter_map(|&k| Some((l.lieux().get(k)?, self.garde(s, k)?))).collect()
    }

    /// On entretient les aéronefs en `p` ; vrai aussi tant qu'on ne connaît pas les lieux.
    pub(crate) fn entretient(&self, s: &ClientState, p: Pos) -> bool {
        let (Some(c), Some(l)) = (&s.catalogue, &self.lieux) else { return true };
        self.types.entretient(c, l, &s.garnisons, p)
    }

    /// Pourquoi un dépôt est fermé ; `None` : il est ouvert, ou en ruine, ce que sa ligne dit déjà.
    pub(crate) fn ferme(&self, s: &ClientState, textes: &Textes, d: &DepotVue) -> Option<String> {
        if !d.ferme || d.ruine.is_some() {
            return None;
        }
        if d.mairie {
            return Some("Fermée : à reprendre, une unité sur place et plus un zombie autour".to_owned());
        }
        let k = self.lieux.as_ref().and_then(|l| crate::lieux::lieu_du_depot(l, d));
        let garde = k.and_then(|k| self.garde(s, k)).zip(s.catalogue.as_ref());
        Some(garde.map_or_else(|| "Fermé".to_owned(), |(g, c)| format!("Fermé : {}", g.phrase(c, textes))))
    }
}

/// Ce qu'on dit d'un lieu ([`CarteLieux::decrire`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Dit {
    /// Son nom ; vide : il n'en a pas.
    pub nom: String,
    /// Ce qu'il est.
    pub genre: String,
    /// Où en est sa garnison.
    pub garnison: Option<String>,
    /// Son courant et ce qu'il produit, une ligne chacun.
    pub dessous: Vec<String>,
}

/// Un lieu à occuper ([`CarteLieux::a_tenir`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ATenir {
    /// Son rang parmi les lieux.
    pub rang: usize,
    pub pos: Pos,
    /// C'est une mairie : elle se reprend avec sa commune, sans garnison.
    pub mairie: bool,
    /// Il est tenu ; `None` : ce n'est pas à sa garnison de le dire.
    pub tenu: Option<bool>,
}

/// Lieu sous le curseur (son rang), et où il est à l'écran (pixels).
#[derive(Resource, Default)]
pub(crate) struct Survole(Option<(usize, Vec2)>);

impl Survole {
    /// Le lieu : son rang, et où il est à l'écran.
    pub(crate) fn lieu(&self) -> Option<(usize, Vec2)> {
        self.0
    }

    /// Le curseur est sur un lieu : sa bulle est à l'écran.
    pub(crate) fn montre(&self) -> bool {
        self.0.is_some()
    }
}

/// Bulle du lieu sous le curseur.
#[derive(Component)]
struct Bulle;

#[derive(Component)]
struct BoutonCategorie(u8);

/// Bouton du filtre des usines et des raffineries, tous types ensemble (A-09).
#[derive(Component)]
pub(crate) struct BoutonUsines;

/// Texte à la couleur d'une catégorie (nom d'un lieu, bouton) : suit les couleurs pour daltoniens.
#[derive(Component)]
struct EtiquetteLieu(u8);

/// Lieux d'intérêt.
pub struct CarteLieuxPlugin;

impl Plugin for CarteLieuxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CarteLieux>()
            .init_resource::<Survole>()
            .insert_non_send(Requetes::<Req>::new())
            .add_systems(Startup, (lire_boutons, poser_bulle))
            .add_systems(
                Update,
                (
                    charger.before(crate::chargement::noter_chargement),
                    poser_ceux_du_scenario,
                    situer,
                    peser,
                    relier,
                    panneau,
                    dire_poches,
                    recolorer,
                    (cliquer, filtrer_usines).run_if(crate::chargement::jeu_ouvert),
                    dessiner,
                    dire_survole,
                )
                    .chain()
                    .in_set(crate::etapes::EtapeImage::Scene)
                    .after(crate::positions::calculer),
            );
    }
}

fn lire_boutons(mut c: ResMut<CarteLieux>) {
    if let Some(s) = crate::dossiers::lire_pref(CLE) {
        c.boutons = Boutons::lire(&s);
    }
}

/// Demande `lieux.bin`, puis le lit (empreinte du MANIFESTE).
fn charger(
    requetes: NonSend<Requetes<Req>>,
    donnees: Res<DonneesRes>,
    mut c: ResMut<CarteLieux>,
    chargement: Res<ChargementRes>,
    mut signaler: MessageWriter<Signaler>,
) {
    // Écran de chargement : rien à attendre si la publication n'a pas de lieux.
    if !chargement.0.ferme && donnees.0.departements.is_some() {
        let total = u32::from(donnees.0.empreinte_lieux.is_some());
        signaler.write(Signaler::Etape(Etape::Lieux, u32::from(c.lieux.is_some()), total));
    }
    if !c.demande
        && let (Some(p), Some(_)) = (&donnees.0.publications, &donnees.0.empreinte_lieux)
    {
        requetes.get_essentiel(Req, &p.url_tiles("lieux.bin"));
        c.demande = true;
    }
    for (_, r) in requetes.drain() {
        let e = donnees.0.empreinte_lieux.as_deref().unwrap_or_default();
        match donnees::lire("lieux.bin", r.map(|rep| rep.octets), e, Lieux::decode) {
            Ok(l) => {
                info!("lieux : {}", l.lieux().len());
                (c.lieux, c.a_refaire) = (Some(l), true);
            }
            Err(e) => {
                signaler.write(Signaler::Erreur(e));
            }
        }
    }
}

/// Les bases avancées et les poches du scénario prennent la place de celles de la publication, ses autres lieux s'y
/// ajoutent (C-02) ; le catalogue dit le type de chaque lieu, et avec l'affichage ce que sont les catégories. Un serveur
/// qui ne dit pas son scénario n'y change rien : ceux de la publication se tiennent et se commandent quand même.
fn poser_ceux_du_scenario(mut c: ResMut<CarteLieux>, state: Res<StateRes>) {
    if c.du_scenario {
        return;
    }
    let (Some(catalogue), Some(affichage)) = (&state.0.catalogue, &state.0.affichage) else { return };
    if c.categories.is_none() {
        (c.categories, c.a_refaire) = (Some(Categories::new(catalogue, affichage)), true);
    }
    let Some(l) = &c.lieux else { return };
    let Some(s) = state.0.scenario() else {
        if !c.types.sont_ceux_de(l) {
            c.typer(catalogue);
        }
        return;
    };
    match l.clone().avec_scenario(s.lieux()) {
        Ok(l) => (c.lieux, c.a_refaire) = (Some(l), true),
        Err(_) => warn!("lieux du scénario refusés : ceux de la publication restent"),
    }
    c.typer(catalogue);
    c.du_scenario = true;
}

/// Dit au terrain où sont les lieux à occuper : leur bâtiment y prend son modèle.
fn situer(mut c: ResMut<CarteLieux>, state: Res<StateRes>, mut situes: MessageWriter<SituerLieux>) {
    if let Some(catalogue) = state.0.catalogue.as_ref().filter(|_| c.a_situer) {
        situes.write(SituerLieux(c.a_batir(catalogue)));
        c.a_situer = false;
    }
}

/// Dit de combien chaque lieu est loin d'un plus important : une fois, quand on connaît les types et les habitants.
fn peser(mut c: ResMut<CarteLieux>, state: Res<StateRes>, donnees: Res<DonneesRes>) {
    let (Some(l), Some(catalogue), Some(index)) = (&c.lieux, &state.0.catalogue, &donnees.0.index) else { return };
    if c.ecarts.len() == l.lieux().len() {
        return;
    }
    let habitants = Habitants::new(index);
    let garnison = |k: usize| c.types.genre(catalogue, k).map_or(0, |t| t.garnison);
    c.ecarts = ecarts(l, |k| (garnison(k), habitants.autour(l.lieux()[k].pos)));
}

/// Retrouve les centrales et les usines d'eau, une fois les lieux et les communes connus (G-04).
fn relier(mut c: ResMut<CarteLieux>, communes: Option<Res<CommunesRes>>) {
    if c.reseaux.is_some() {
        return;
    }
    let lieux = c.lieux.as_ref().filter(|l| c.types.sont_ceux_de(l));
    let reseaux = communes.as_ref().and_then(|x| Some(Reseaux::new(x.lues()?, lieux?)));
    if reseaux.is_some() {
        c.reseaux = reseaux;
    }
}

/// Couleurs pour daltoniens prises ou quittées : noms et boutons repeints.
fn recolorer(
    acces: Res<crate::accessibilite::Accessibilite>,
    lieux: Res<CarteLieux>,
    mut textes: Query<(&EtiquetteLieu, &mut TextColor)>,
    mut avant: Local<Option<bool>>,
) {
    let daltonisme = acces.daltonisme != crate::accessibilite::Daltonisme::Aucun;
    if *avant == Some(daltonisme) {
        return;
    }
    *avant = Some(daltonisme);
    for (e, mut c) in &mut textes {
        let voulu = lieux.couleur(e.0);
        if c.0 != voulu {
            c.0 = voulu;
        }
    }
}

/// Symbole d'un lieu : sa forme au centre d'un cercle `r`, face à la caméra (`q`), en `p`.
fn symbole(gizmos: &mut Gizmos, p: Vec3, q: Quat, r: f32, forme: Forme, c: Color) {
    gizmos.circle(Isometry3d::new(p, q), r, c).resolution(10);
    figure(gizmos, p, q, r * 0.45, forme, c);
}

/// Une forme de rayon `r`, face à la caméra (`q`), en `p`.
pub(crate) fn figure(gizmos: &mut Gizmos, p: Vec3, q: Quat, r: f32, forme: Forme, c: Color) {
    match crate::lieux::sommets(forme) {
        None => {
            gizmos.circle(Isometry3d::new(p, q), r, c).resolution(8);
        }
        Some(s) => {
            let point = |x: [f32; 2]| p + q * Vec3::new(x[0] * r, x[1] * r, 0.0);
            if matches!(forme, Forme::Plus | Forme::Sautoir) {
                gizmos.line(point(s[0]), point(s[1]), c);
                gizmos.line(point(s[3]), point(s[4]), c);
            } else {
                gizmos.linestrip(s.into_iter().map(point), c);
            }
        }
    }
}

/// Anneau de garnison autour d'un symbole : la part `part` d'un tour, depuis le haut, dans le sens horaire.
fn anneau(gizmos: &mut Gizmos, p: Vec3, q: Quat, r: f32, part: f32, c: Color) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let n = (24.0 * part).ceil();
    let point = |k: f32| {
        let a = FRAC_PI_2 - TAU * part * k / n;
        p + q * Vec3::new(a.cos() * r, a.sin() * r, 0.0)
    };
    if part > 0.0 {
        gizmos.linestrip((0..=n as u32).map(|k| point(k as f32)), c);
    }
}

/// Bulle du lieu sous le curseur, cachée.
fn poser_bulle(mut commands: Commands) {
    commands.spawn((
        Bulle,
        Element::Bulles,
        Text::default(),
        TextColor(crate::charte::PAPIER),
        Node { position_type: PositionType::Absolute, padding: UiRect::axes(px(8), px(4)), ..default() },
        BackgroundColor(crate::charte::PANNEAU),
        Visibility::Hidden,
        crate::charte::EtiquetteCarte,
    ));
}

/// Dit le lieu sous le curseur : son nom, ce qu'il est, où en sont sa garnison, son courant et sa production.
fn dire_survole(
    c: Res<CarteLieux>,
    state: Res<StateRes>,
    survole: Res<Survole>,
    mut bulles: Query<(&mut Text, &mut Node, &mut Visibility), With<Bulle>>,
) {
    let Ok((mut texte, mut noeud, mut vis)) = bulles.single_mut() else { return };
    let dit = survole.0.and_then(|(k, ecran)| Some((c.decrire(&state.0, state.0.textes.as_ref(), k)?, ecran)));
    let Some((dit, ecran)) = dit else {
        vis.set_if_neq(Visibility::Hidden);
        return;
    };
    let voulu = crate::lieux::bulle(&dit.nom, &dit.genre, dit.garnison, &dit.dessous);
    if texte.0 != voulu {
        texte.0 = voulu;
    }
    let echelle = crate::accessibilite::echelle_de(Element::Bulles);
    crate::charte::placer(&mut noeud, ecran / echelle + Vec2::new(14.0, 10.0));
    vis.set_if_neq(Visibility::Inherited);
}

/// Boutons des catégories présentes, dans le menu Filtres, sous ceux des couches (`calques`) ;
/// étiquettes des lieux nommés.
fn panneau(
    mut commands: Commands,
    mut c: ResMut<CarteLieux>,
    state: Res<StateRes>,
    section: Query<Entity, With<SectionLieux>>,
) {
    let (Some(l), Some(categories), Some(textes)) = (&c.lieux, &c.categories, &state.0.textes) else { return };
    let Ok(section) = section.single() else { return };
    if !c.a_refaire {
        return;
    }
    for e in c.lignes.iter().chain(c.etiquettes.iter().map(|e| &e.entite)) {
        commands.entity(*e).despawn();
    }
    let mut presentes: Vec<u8> = l.lieux().iter().map(|l| l.categorie).collect();
    presentes.sort_unstable();
    presentes.dedup();
    let mut lignes = Vec::with_capacity(presentes.len());
    commands.entity(section).with_children(|p| {
        for (cat, x) in presentes.into_iter().filter_map(|cat| Some((cat, categories.get(cat)?))) {
            let mut ligne = p.spawn((crate::charte::ligne(crate::calques::COLONNE), BoutonCategorie(cat)));
            ligne.with_children(|b| {
                b.spawn(crate::charte::case());
                b.spawn(crate::icones::noeud("lieux", &x.icone, 16.0));
                b.spawn((Text::new(textes.nom_categorie(&x.id)), TextColor(c.couleur(cat)), EtiquetteLieu(cat)));
            });
            lignes.push(ligne.id());
        }
        if !c.sites.is_empty() {
            let mut ligne = p.spawn((crate::charte::ligne(crate::calques::COLONNE), BoutonUsines));
            ligne.with_children(|b| {
                b.spawn(crate::charte::case());
                b.spawn(crate::icones::noeud("lieux", "usine-armement", 16.0));
                b.spawn((Text::new("Usines"), TextColor(crate::charte::PAPIER)));
            });
            lignes.push(ligne.id());
        }
    });
    let mut etiquettes = Vec::new();
    let nomme = |l: &Lieu| !l.nom.is_empty() && categories.get(l.categorie).is_some_and(|x| x.nommee);
    for (k, lieu) in l.lieux().iter().enumerate().filter(|(_, l)| nomme(l)) {
        let entite = commands
            .spawn((
                Text::new(lieu.nom.clone()),
                TextColor(c.couleur(lieu.categorie)),
                Node { position_type: PositionType::Absolute, ..default() },
                Visibility::Hidden,
                // Fond uni en contraste élevé (transparent sinon).
                BackgroundColor(Color::NONE),
                crate::charte::EtiquetteCarte,
                EtiquetteLieu(lieu.categorie),
                Element::Noms,
            ))
            .id();
        let poche = state.0.scenario().and_then(|s| crate::poches::rang(s, lieu));
        etiquettes.push(Etiquette { entite, lieu: k, poche });
    }
    (c.lignes, c.etiquettes, c.a_refaire) = (lignes, etiquettes, false);
}

/// Où en est chaque poche de survivants, sous son nom.
fn dire_poches(c: Res<CarteLieux>, state: Res<StateRes>, mut textes: Query<&mut Text, With<EtiquetteLieu>>) {
    let (Some(l), Some(tick)) = (&c.lieux, state.0.tick) else { return };
    for e in &c.etiquettes {
        let Some(p) = e.poche.and_then(|k| state.0.poches.get(k)) else { continue };
        let Ok(mut texte) = textes.get_mut(e.entite) else { continue };
        let voulu = crate::poches::etiquette(&l.lieux()[e.lieu].nom, p, tick);
        if texte.0 != voulu {
            texte.0 = voulu;
        }
    }
}

/// Clic sur un bouton : la catégorie est affichée ou masquée, et gardée.
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    mut c: ResMut<CarteLieux>,
    boutons: Query<(&BoutonCategorie, &RelativeCursorPosition, Entity, &Children)>,
    mut fonds: Query<&mut BackgroundColor>,
) {
    let clic = souris.just_pressed(MouseButton::Left);
    let mut change = None;
    for (b, curseur, ligne, enfants) in &boutons {
        let Some(categorie) = c.categories.as_ref().and_then(|x| x.get(b.0)) else { continue };
        if clic && curseur.cursor_over() {
            change = Some(b.0);
        }
        crate::calques::peindre_interrupteur(c.boutons.visible(categorie), ligne, enfants, &mut fonds);
    }
    let Some(code) = change else { return };
    let CarteLieux { categories, boutons, .. } = &mut *c;
    if let Some(categorie) = categories.as_ref().and_then(|x| x.get(code)) {
        boutons.basculer(categorie);
        crate::dossiers::ecrire_pref(CLE, &boutons.ecrire());
    }
}

/// Clic sur le filtre des usines : gardé, comme celui d'une catégorie.
fn filtrer_usines(
    souris: Res<ButtonInput<MouseButton>>,
    mut c: ResMut<CarteLieux>,
    boutons: Query<(&RelativeCursorPosition, Entity, &Children), With<BoutonUsines>>,
    mut fonds: Query<&mut BackgroundColor>,
) {
    for (curseur, ligne, enfants) in &boutons {
        if souris.just_pressed(MouseButton::Left) && curseur.cursor_over() {
            c.boutons.basculer_usines();
            crate::dossiers::ecrire_pref(CLE, &c.boutons.ecrire());
        }
        crate::calques::peindre_interrupteur(c.boutons.usines(), ligne, enfants, &mut fonds);
    }
}

/// Coin du nom d'un lieu qui est en `s` à l'écran, de `taille` (px d'interface) : à sa droite, ou au-dessus des icônes
/// d'unités et des noms qui y sont déjà, sans trop s'en éloigner. Sa place est prise à son tour.
fn placer_nom(pris: &mut Vec<Rect>, s: Vec2, taille: Vec2) -> Vec2 {
    let coin = s + Vec2::new(8.0, -9.0);
    let libre = crate::actions::degager(pris, coin, taille);
    let coin = if coin.y - libre.y <= ECART_NOM { libre } else { coin };
    pris.push(Rect::from_corners(coin, coin + taille));
    coin
}

/// Symboles, anneaux de garnison et étiquettes : à plat dans le territoire de la caméra, ou sur le globe (face
/// visible) ; note le lieu sous le curseur.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    c: Res<CarteLieux>,
    state: Res<StateRes>,
    // L'éditeur n'a pas d'icônes d'unités.
    icones: Option<Res<crate::positions::IconesCarte>>,
    (interface, mut survole): (Res<SourisSurInterface>, ResMut<Survole>),
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut textes: Query<(&mut Node, &mut Visibility, &ComputedNode), With<Text>>,
    mut gizmos: Gizmos,
) {
    survole.0 = None;
    let (Some(l), Some(v), Ok((cam, gt))) = (&c.lieux, &vue.0, cameras.single()) else { return };
    let h = fenetres.single().map_or(720.0, |f| f.height());
    let oeil = gt.translation();
    let pixel = 2.0 * (crate::vue::FOV / 2.0).tan() / h.max(1.0);
    let planche = crate::positions::Planche::new(v, &globe, oeil);
    // À plat, seulement les lieux proches de l'écran : de près, les catégories
    // denses comptent des milliers de lieux sur le territoire.
    let largeur = fenetres.single().map_or(1280.0, |f| f.width().max(f.height()));
    let portee = largeur * v.echelle * 2.0;
    let montre = c.montres(&state.0, v.echelle);
    let ou = |k: usize| -> Option<Vec3> {
        let lieu = &l.lieux()[k];
        if !montre(k, lieu) {
            return None;
        }
        let p = planche.pos(lieu.pos, portee)?;
        Some(if globe.actif() { p } else { p.with_z(terrain.altitude(lieu.pos).unwrap_or(0.0)) })
    };
    let curseur = fenetres.single().ok().and_then(Window::cursor_position).filter(|_| !interface.0);
    let mut dessous: Option<(f32, usize, Vec2)> = None;
    let (daltonisme, contraste) = (crate::accessibilite::daltonisme(), crate::accessibilite::contraste());
    let forme = |code: u8| c.categories.as_ref().map_or(Forme::Rond, |x| x.forme(code, daltonisme));
    for (k, lieu) in l.lieux().iter().enumerate() {
        let Some(p) = ou(k) else { continue };
        let couleur = c.couleur(lieu.categorie);
        let d = (oeil - p).length();
        let r = PIXELS * pixel * d;
        let q = Quat::from_rotation_arc(Vec3::Z, (oeil - p).normalize_or(Vec3::Z));
        // Contraste élevé : cerné de noir, lisible sur tous les fonds.
        if contraste {
            gizmos.circle(Isometry3d::new(p, q), r * 1.2, Color::BLACK).resolution(10);
            gizmos.circle(Isometry3d::new(p, q), r * 0.8, Color::BLACK).resolution(10);
        }
        symbole(&mut gizmos, p, q, r, forme(lieu.categorie), couleur);
        if let Some(g) = c.garde(&state.0, k) {
            if contraste {
                anneau(&mut gizmos, p, q, r * ANNEAU * 1.1, g.part(), Color::BLACK);
            }
            anneau(&mut gizmos, p, q, r * ANNEAU, g.part(), couleur);
        }
        if let Some(e) = c.centrale(&state.0, k) {
            anneau(&mut gizmos, p, q, r * ANNEAU_CENTRALE, e.part(), couleur);
        }
        let ecran = curseur.and_then(|x| Some((x, cam.world_to_viewport(gt, p).ok()?)));
        if let Some((d, e)) = ecran.map(|(x, e)| (e.distance(x), e)).filter(|x| x.0 <= SURVOL)
            && dessous.is_none_or(|x| d < x.0)
        {
            dessous = Some((d, k, e));
        }
    }
    survole.0 = dessous.map(|(_, k, e)| (k, e));
    let mut pris: Vec<Rect> = icones.iter().flat_map(|i| &i.amas).map(crate::positions::Amas::cadre).collect();
    let f = crate::options::elements::facteur(Element::Noms);
    for &Etiquette { entite, lieu: k, .. } in &c.etiquettes {
        let Ok((mut n, mut vis, pose)) = textes.get_mut(entite) else { continue };
        // Pas de nom sur le globe entier : ils s'y recouvrent tous.
        let ecran = ou(k).filter(|_| v.echelle <= ECHELLE_NOMS).and_then(|p| cam.world_to_viewport(gt, p).ok());
        match ecran {
            Some(s) => {
                // Ses px, puis ceux de l'interface, où sont les icônes.
                let taille = pose.size() * pose.inverse_scale_factor() * f;
                let coin = placer_nom(&mut pris, s / crate::accessibilite::echelle_ui(), taille);
                crate::charte::placer(&mut n, coin / f);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
            None => {
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::garnisons::tests::{genre, lieu};
    use beta1_common::catalogue::{Contenu, Escale as TypeEscale};

    #[test]
    fn un_nom_se_pose_au_dessus_des_icones() {
        let (lieu, taille) = (Vec2::new(200.0, 200.0), Vec2::new(90.0, 18.0));
        let (seul, icone) = (lieu + Vec2::new(8.0, -9.0), Rect::new(205.0, 190.0, 259.0, 211.0));
        assert_eq!(placer_nom(&mut Vec::new(), lieu, taille), seul);
        // Une icône est là, puis le nom d'un lieu voisin.
        let mut pris = vec![icone];
        let premier = placer_nom(&mut pris, lieu, taille);
        let second = placer_nom(&mut pris, lieu, taille);
        assert_eq!((premier.x, second.x), (seul.x, seul.x));
        assert!(premier.y + taille.y < icone.min.y && second.y + taille.y < premier.y, "{premier} {second}");
        // Trop d'icônes : il reste près de son lieu.
        let mut pile: Vec<Rect> = (0..6).map(|k| Rect::new(205.0, 190.0 - 21.0 * k as f32, 259.0, 211.0)).collect();
        assert_eq!(placer_nom(&mut pile, lieu, taille), seul);
    }

    /// Le contenu `x` où les gares prennent des trains à 300 m, et une carte qui a une gare en `gare` et un port en
    /// `port`.
    pub(crate) fn avec_gare(x: Contenu, gare: Pos, port: Pos) -> (Catalogue, CarteLieux) {
        let escale =
            |rail| Some(TypeEscale { portee: 300.0, debit: 50.0, levage: 0.0, passages: 60.0, rail, bassin: None });
        let gares = TypeLieu { escale: escale(true), ..genre("gare", "gares", &[], 2) };
        let ports = TypeLieu { escale: escale(false), ..genre("port", "ports", &[], 2) };
        let c = Catalogue::new(Contenu { lieux: vec![gares, ports], ..x }).unwrap();
        let lieux = Lieux::new(vec![lieu("gares", gare, "Gare de Brest"), lieu("ports", port, "Brest")]).unwrap();
        let mut carte = CarteLieux { lieux: Some(lieux), ..Default::default() };
        carte.typer(&c);
        (c, carte)
    }

    #[test]
    fn les_trains_ont_les_gares_les_navires_les_ports() {
        use crate::commandement::tests::{BREST, contenu};
        let port = BREST.offset([200.0, 0.0]);
        let (c, carte) = avec_gare(contenu(), BREST, port);
        let s = ClientState { catalogue: Some(c), ..ClientState::default() };
        assert_eq!(carte.escales(&s).iter().map(|e| (e.nom, e.tenu)).collect::<Vec<_>>(), [("Brest", false)]);
        // Au port même, à portée de la gare : c'est encore elle qu'on désigne aux trains.
        assert_eq!(carte.gare_en(&s, port).map(|e| (e.nom, e.genre.rail)), Some(("Gare de Brest", true)));
        assert!(carte.gare_en(&s, BREST.offset([400.0, 0.0])).is_none());
    }

    /// Le serveur n'a pas dit son scénario : ce qu'est un lieu ne dépend que du catalogue.
    #[test]
    fn les_lieux_ont_leur_type_sans_scenario() {
        use crate::commandement::tests::{BREST, contenu};
        use bevy::ecs::system::RunSystemOnce;
        let (c, carte) = avec_gare(contenu(), BREST, BREST.offset([200.0, 0.0]));
        let mut w = World::new();
        w.insert_resource(CarteLieux { lieux: carte.lieux, ..Default::default() });
        let affichage = Some(crate::batiments::tests::affichage());
        w.insert_resource(StateRes(ClientState { catalogue: Some(c), affichage, ..ClientState::default() }));
        let escales = |w: &World| w.resource::<CarteLieux>().escales(&w.resource::<StateRes>().0).len();
        assert_eq!(escales(&w), 0);
        w.run_system_once(poser_ceux_du_scenario).unwrap();
        assert_eq!(escales(&w), 1);
        assert!(!w.resource::<CarteLieux>().du_scenario, "le scénario peut encore venir");
    }

    /// Le terrain apprend une fois où sont les lieux à occuper, puis les mâts disent lesquels sont tenus.
    #[test]
    fn les_lieux_a_occuper_se_situent_et_se_tiennent() {
        use crate::commandement::tests::{BREST, contenu};
        use bevy::ecs::system::RunSystemOnce;
        let port = BREST.offset([200.0, 0.0]);
        let alat = genre("base-alat", "militaire", &["rhc"], 2);
        let types = vec![
            genre("base", "militaire", &[], 2),
            TypeLieu { entretien: true, ..alat },
            genre("port", "ports", &[], 2),
        ];
        let c = Catalogue::new(Contenu { lieux: types, ..contenu() }).unwrap();
        let places = [
            ("ports", port, "Brest"),
            ("militaire", BREST, "3e RHC"),
            ("militaire", BREST, "Caserne"),
            ("mairies", BREST, "Brest"),
            ("survivants", BREST, "Poche"),
        ];
        let lieux = Lieux::new(places.map(|(categorie, pos, nom)| lieu(categorie, pos, nom)).to_vec()).unwrap();
        let mut carte = CarteLieux { lieux: Some(lieux), ..Default::default() };
        carte.typer(&c);
        let mut ici: Vec<Vocation> = carte.a_batir(&c).values().flatten().map(|l| l.vocation).collect();
        ici.sort_unstable();
        assert_eq!(ici, [Vocation::Port, Vocation::Militaire, Vocation::Aerien], "ni la mairie, ni la poche");

        let mut s = ClientState { catalogue: Some(c), ..ClientState::default() };
        let tenus = |s: &ClientState, portee| {
            let mut v: Vec<_> = carte.a_tenir(s, BREST, portee).iter().map(|x| (x.mairie, x.tenu)).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(tenus(&s, 300.0), [(false, None), (false, None), (false, None), (true, None)]);
        s.tick = Some(1);
        let k = carte.lieux.as_ref().unwrap().lieux().iter().position(|l| l.pos == port).unwrap();
        s.garnisons.insert(carte.lieux.as_ref().unwrap().rang(k).unwrap(), 2);
        let perdu = (false, Some(false));
        assert_eq!(tenus(&s, 300.0), [perdu, perdu, (false, Some(true)), (true, None)]);
        assert_eq!(tenus(&s, 100.0), [perdu, perdu, (true, None)], "le port est trop loin");

        let mut w = World::new();
        w.init_resource::<Messages<SituerLieux>>();
        w.insert_resource(carte);
        w.insert_resource(StateRes(s));
        for _ in 0..2 {
            w.run_system_once(situer).unwrap();
        }
        assert_eq!(w.resource::<Messages<SituerLieux>>().len(), 1, "dit une fois");
    }
}
