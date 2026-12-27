#!/usr/bin/env python3
"""Prévisions d'un temps choisi, le même partout en métropole, au format de `meteo.bin` (beta1-common, module `meteo`).

    meteo.py <temps> <fichier à écrire> <début de la partie, ms UTC>

Le serveur relit le fichier toutes les 30 s et l'ingère dans la minute ; il ignore un run plus ancien que le sien : chacun
est plus récent d'une minute que celui du fichier qu'il remplace.
"""
import os
import struct
import subprocess
import sys

HEURE = 3_600_000
PAS, ECHEANCES = 6 * HEURE, 12
# Sud, ouest, pas (millièmes de degré), lignes, colonnes.
GRILLE = struct.pack("<iiIHH", 41_000, -7_000, 1_000, 12, 18)
POINTS = 12 * 18
SANS_PLAFOND = 255
# Vent (1/2 m/s, vers l'est et vers le nord), rafales, °C, humidité (%), nuages (%), pluie et neige (1/10 mm/h), nuages bas,
# moyens et hauts (%), plafond (20 m), vent à ces trois hauteurs (m/s), vagues (1/10 m).
TEMPS = {
    "calme": [(2, 1), 4, 14, 70, 20, 0, 0, (20, 0, 0), SANS_PLAFOND, (2, 1, 6, 2, 12, 3), 0],
    "couvert": [(6, 3), 14, 13, 80, 100, 0, 0, (85, 90, 60), 60, (6, 3, 10, 4, 18, 6), 10],
    "pluie": [(12, 6), 24, 11, 93, 100, 60, 0, (95, 80, 40), 25, (8, 4, 12, 6, 20, 8), 20],
    "neige": [(6, -4), 14, -3, 92, 100, 0, 15, (100, 60, 30), 20, (5, -3, 8, -4, 14, -6), 10],
    "brouillard": [(1, 0), 2, 8, 100, 90, 0, 0, (90, 0, 0), 3, (1, 0, 3, 1, 8, 2), 2],
    "tempete": [(44, 20), 70, 10, 88, 100, 40, 0, (90, 90, 60), 30, (30, 12, 40, 15, 50, 18), 60],
}


def corps(temps: str, run: int) -> bytes:
    vent, rafales, degres, humidite, nuages, pluie, neige, etages, plafond, vents, vagues = TEMPS[temps]
    # À terre, les vagues sont à zéro : elles sont dans la mer.
    ici = struct.pack("<bbBbBBBB3BB6bB", *vent, rafales, degres, humidite, nuages, pluie, neige, *etages, plafond, *vents, 0)
    entete = struct.pack("<qIHB", run, PAS, ECHEANCES, 1) + GRILLE
    mer = b"\x01" + GRILLE + struct.pack("<IH", PAS, ECHEANCES) + bytes([vagues]) * (ECHEANCES * POINTS)
    return entete + ici * (ECHEANCES * POINTS) + mer


def filtre(commande: list[str], donnees: bytes) -> bytes:
    return subprocess.run(commande, input=donnees, stdout=subprocess.PIPE, check=True).stdout


def main():
    temps, sortie, depart = sys.argv[1], sys.argv[2], int(sys.argv[3])
    run = depart - 6 * HEURE
    # Le run du fichier d'avant, gardé en clair à côté.
    try:
        with open(sortie + ".run") as f:
            run = int(f.read()) + 60_000
    except FileNotFoundError:
        pass
    brut = corps(temps, run)
    z = filtre(["zstd", "-q", "-c"], brut)
    fichier = b"B1ME\x02" + struct.pack("<QQ", len(brut), len(z)) + z
    fichier += bytes.fromhex(filtre(["b3sum", "--no-names"], fichier).decode().strip())
    with open(sortie + ".partiel", "wb") as f:
        f.write(fichier)
    os.replace(sortie + ".partiel", sortie)
    with open(sortie + ".run", "w") as f:
        f.write(str(run))
    print(f"météo : {temps}, {len(fichier)} octets")


main()
