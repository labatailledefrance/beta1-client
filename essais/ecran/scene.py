#!/usr/bin/env python3
"""Mod d'essai « ecran » : un exemplaire de chaque unité, de chaque aéronef à voilure tournante et de chaque construction
du mod `base`, posés dans les terrains dégagés du jeu d'essai de Brest, une compagnie à la lisière de la ville et une rue
en ruine, avec les tutoriels de la partie officielle ; un combat dans Brest (« combat ») ; et le scénario officiel sans l'outre-mer (« metropole »), dont le jeu
d'essai n'a pas les tiles.

    scene.py <mods/base du serveur> <dossier du mod à écrire>

Lu du catalogue : un objet ajouté au jeu entre de lui-même dans la scène. La position de chacun va sur la sortie standard.
"""
import re
import sys
import tomllib
from pathlib import Path

# Terrains sans bâtiment, sans arbre et sans eau (m, Lambert-93) : coin sud-ouest et côté.
UNITES = (148522.0, 6840802.0, 176.0)
CONSTRUCTIONS = (147182.0, 6840842.0, 136.0)
AERONEFS = (144202.0, 6840002.0, 136.0)
# Ce qui ne se pose pas n'importe où : un emplacement veut sa piste, un pont son eau, une remise en état sa ruine.
AILLEURS = {"emplacement", "pont", "remise"}
# Maisons des deux côtés d'une rue de Brest (tile, identifiants de la BD TOPO) : vitres soufflées, éventrées, effondrées.
RUE = (146500.0, 6838500.0)
RUINES = {
    0.3: [317327992, 317327997, 317328043, 317328046],
    0.7: [317327993, 317327996, 317327999, 317328044, 317328132],
    1.0: [317327994, 317327998, 317328045, 317328131],
}


# Les compagnies du combat, d'où elles partent et où elles vont, à travers les zombies (m, Lambert-93) : celles du banc du
# serveur.
COMBAT = {
    "compagnie-griffon": ((147450.0, 6840650.0), (146600.0, 6837800.0)),
    "compagnie-infanterie": ((148450.0, 6840600.0), (148500.0, 6839800.0)),
}


def objets(base: Path, genre: str, table: str):
    for f in sorted((base / genre).glob("*.toml")):
        yield f.stem, tomllib.loads(f.read_text())[table]


def en_grille(noms, terrain, pas):
    """Centres d'une grille, de l'ouest à l'est, puis du sud au nord."""
    x0, y0, cote = terrain
    colonnes = int(cote // pas[0])
    for k, nom in enumerate(noms):
        x, y = x0 + pas[0] * (k % colonnes + 0.5), y0 + pas[1] * (k // colonnes + 0.5)
        if y > y0 + cote:
            sys.exit(f"terrain trop petit : {nom} n'y entre pas")
        yield nom, x, y


def en_rayons(tailles, terrain, marge=4.0):
    """Range des carrés du plus grand au plus petit, en rangées."""
    x0, y0, cote = terrain
    x = y = haut = 0.0
    for nom, c in sorted(tailles, key=lambda t: (-t[1], t[0])):
        c += marge
        if x + c > cote:
            x, y, haut = 0.0, y + haut, 0.0
        if y + c > cote:
            sys.exit(f"terrain trop petit : {nom} n'y entre pas")
        yield nom, x0 + x + c / 2, y0 + y + c / 2
        x, haut = x + c, max(haut, c)


def metropole(base: Path) -> str:
    """Le scénario officiel, sans ses entrées d'outre-mer, dont le serveur refuserait des constructions, ni les groupes navals
    et les patrouilles qui n'y ont plus personne."""
    entrees = re.split(r"(?m)^(?=\[)", (base / "scenarios/officiel.toml").read_text())
    entrees = [e for e in entrees if not re.search(r'(?m)^zone = "(?!LAMB93")', e)]
    membres = {n for e in entrees for n in re.findall(r'(?m)^(?:groupe|patrouille) = "(.+)"', e)}

    def deserte(e):
        return e.startswith("[[scenario.constitues]]") and re.search(r'(?m)^nom = "(.+)"', e)[1] not in membres

    return "".join(e for e in entrees if not deserte(e))


def brest() -> list[str]:
    """Brest entière, un zombie par habitant."""
    return [
        "[scenario]",
        "graine = 2030",
        "densite_zombies = 1.0",
        'type_zombie = "ordinaire"',
        'zones_peuplees = ["LAMB93"]',
        'tiles_actives = [{ zone = "LAMB93", x = [144, 148], y = [6836, 6840] }]',
    ]


def combat() -> str:
    lignes = brest()
    for formation, ((x, y), (vx, vy)) in COMBAT.items():
        ordre = f"ordre = {{ rejoindre = {{ x = {vx}, y = {vy} }} }}"
        lieu = ['zone = "LAMB93"', f"x = {x}", f"y = {y}", "cap = 180.0"]
        lignes.extend(["", "[[scenario.formations]]", f'formation = "{formation}"', *lieu, ordre])
    return "\n".join(lignes) + "\n"


def main():
    base, mod = map(Path, sys.argv[1:3])
    lignes = [
        *brest(),
        'sans_zombie = [{ zone = "LAMB93", x = [147, 148], y = [6840, 6840] }, { zone = "LAMB93", x = [144, 144], y = [6839, 6840] }]',
    ]

    def poser(table, x, y, *champs):
        lignes.extend(["", f"[[scenario.{table}]]", 'zone = "LAMB93"', f"x = {x:.1f}", f"y = {y:.1f}", *champs])
        print(f"{table:14} {x:.1f} {y:.1f} {champs[0]}")

    unites = dict(objets(base, "unites", "unite"))
    # Les personnes d'abord : au premier rang.
    noms = sorted(unites, key=lambda n: ("vehicule" in unites[n], n))
    for nom, x, y in en_grille(noms, UNITES, (11.0, 19.0)):
        poser("groupes", x, y, f'membres = ["{nom}"]', "cap = 180.0")
    aeronefs = [n for n, a in objets(base, "aeronefs", "aeronef") if "voilure_fixe" not in a]
    for nom, x, y in en_grille(aeronefs, AERONEFS, (27.0, 27.0)):
        poser("aeronefs", x, y, f'type = "{nom}"', "cap = 180.0")
    tailles = [
        (n, max(c["longueur"], c["largeur"]))
        for n, c in objets(base, "constructions", "construction")
        if not AILLEURS & c.keys()
    ]
    for nom, x, y in en_rayons(tailles, CONSTRUCTIONS):
        poser("constructions", x, y, f'type = "{nom}"', "cap = 90.0")
    for degats, maisons in RUINES.items():
        for m in maisons:
            poser("batiments.endommages", *RUE, f"batiment = {m}", f"degats = {degats}")
    poser("formations", 147450.0, 6840650.0, 'formation = "compagnie-griffon"', "cap = 180.0")
    (mod / "scenarios").mkdir(parents=True, exist_ok=True)
    (mod / "locales/fr").mkdir(parents=True, exist_ok=True)
    (mod / "mod.toml").write_text('id = "ecran"\nversion = "0.1.0"\ndependances = ["base"]\n')
    (mod / "scenarios/ecran.toml").write_text("\n".join(lignes) + "\n")
    (mod / "scenarios/combat.toml").write_text(combat())
    (mod / "scenarios/metropole.toml").write_text(metropole(base))
    # Un client ne montre que les tutoriels du scénario joué : ceux de la partie officielle passent à la scène.
    (mod / "tutoriels").mkdir(exist_ok=True)
    for f in sorted((base / "tutoriels").glob("*.toml")):
        texte = f.read_text().replace('scenario = "officiel"', 'scenario = "ecran"')
        (mod / "tutoriels" / f.name).write_text(texte)
    titres = {"ecran": "Brest", "combat": "combat dans Brest", "metropole": "partie officielle"}
    noms = "".join(f"scenario-{s} = Essai à l'écran, {t}\n" for s, t in titres.items())
    (mod / "locales/fr/ecran.ftl").write_text(noms)


main()
