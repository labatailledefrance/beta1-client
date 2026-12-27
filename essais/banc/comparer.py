#!/usr/bin/env python3
"""Compare deux relevés du banc du client faits sur la même machine : `comparer.py avant.md apres.md`.

Rend en Markdown la durée médiane d'une image dans chaque vue, puis les systèmes dont le temps change. Un relevé ne donne que
ses systèmes les plus coûteux : de celui qui n'y est pas, on ne sait que ce qu'il ne dépasse pas.
"""

import re
import sys

# Écart (ms par image) en dessous duquel un système n'a pas changé : une même version, relevée deux fois, varie d'autant.
ECART = 0.1


def lire(chemin):
    """{vue: (médiane, {système: ms})}, dans l'ordre du relevé."""
    vues = {}
    systemes = None
    with open(chemin, encoding="utf-8") as f:
        for ligne in f:
            if m := re.match(r"### (.*?) \(", ligne):
                vue = m[1]
            elif m := re.search(r"médiane ([\d.]+) ms", ligne):
                systemes = {}
                vues[vue] = (float(m[1]), systemes)
            elif (m := re.match(r"\| `(.+)` \| ([\d.]+) \| [\d.]+ \|$", ligne)) and systemes is not None:
                systemes[m[1]] = float(m[2])
    return vues


def changes(avant, apres):
    """(système, avant, après, écart) de ceux dont le temps change, l'écart le plus grand d'abord."""
    seuils = [min(s.values(), default=0.0) for s in (avant, apres)]
    lignes = []
    for nom in avant.keys() | apres.keys():
        a, b = (s.get(nom) for s in (avant, apres))
        ecart = (seuils[1] if b is None else b) - (seuils[0] if a is None else a)
        if abs(ecart) >= ECART:
            dits = [f"{x:.2f}" if x is not None else f"< {seuil:.2f}" for x, seuil in zip((a, b), seuils)]
            lignes.append((nom, *dits, ecart))
    return sorted(lignes, key=lambda x: (-abs(x[3]), x[0]))


def main():
    avant, apres = map(lire, sys.argv[1:3])
    communes = [v for v in apres if v in avant]
    if not communes:
        sys.exit("aucune vue commune aux deux relevés")
    print("### `main`, puis cette version, sur la même machine\n")
    print("| Image médiane | `main` | ici |\n|---|---:|---:|")
    for v in communes:
        print(f"| {v} | {avant[v][0]:.2f} ms | {apres[v][0]:.2f} ms |")
    print(f"\n| Système dont le temps change ({ECART} ms par image au moins) | vue | `main` | ici |\n|---|---|---:|---:|")
    for v in communes:
        for nom, a, b, _ in changes(avant[v][1], apres[v][1]):
            print(f"| `{nom}` | {v} | {a} | {b} |")
    print()


main()
