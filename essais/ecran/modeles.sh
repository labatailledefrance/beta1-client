#!/usr/bin/env bash
# Assets du jeu pour l'essai, rangés comme une publication dans <dossier>/modeles.
#   modeles.sh <dossier>           ceux de la partie officielle, au rythme d'un joueur
#   modeles.sh <dossier> <image>   ceux de cette image de beta1-assets, téléchargés et convertis sur place (long : tous les
#                                  rendus Blender)
set -euo pipefail
mkdir -p "$1"/{racine,modeles}
D=$(realpath "$1")
IMAGE=${2:-}
if [ -z "$IMAGE" ]; then
  OFFICIEL=https://srv.labatailledefrance.fr
  publication=$(curl -fsS "$OFFICIEL/publications.json" | jq -r .assets)
  curl -fsS "$OFFICIEL${publication}MANIFESTE" | awk 'NR > 2 { print $2 }' | while read -r f; do
    printf 'url = "%s%s%s"\noutput = "%s"\n' "$OFFICIEL" "$publication" "$f" "$f"
  done > "$D/a-prendre"
  (cd "$D/modeles" && curl -fsS --retry 5 --create-dirs --rate 10/s -K "$D/a-prendre")
else
  chmod -R a+rwX "$D/racine" "$D/modeles"
  assets() { docker run --rm -v "$D/racine:/racine" -v "$D/modeles:/sortie" "$IMAGE" "$@"; }
  assets telecharger --racine /racine > "$D/telechargement.log" || { tail -n 20 "$D/telechargement.log"; exit 1; }
  assets convertir --racine /racine --sortie /sortie --blender /opt/blender/blender --scripts /opt/assets/blender
fi
find "$D/modeles" -type f | wc -l
du -sh "$D/modeles"
