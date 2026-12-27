#!/usr/bin/env bash
# Assets faits par le projet (modèles, arbres, effets, icônes, sons), convertis par l'image de beta1-assets.
#   modeles.sh <dossier> <image>   → <dossier>/modeles, rangé comme une publication
# Les modèles tirés de sources sous compte (Sketchfab) ou refusées aux machines de la CI n'y sont pas.
set -euo pipefail
D=$(realpath "$1")
export D IMAGE=$2
SCRIPTS="effets flotte terrestres civils constructions objets monuments helicos avions trains armement munitions
  arbres rafale a400m pha-mistral ferry roulier eda-r eda-s ctm"
mkdir -p "$D"/{racine,modeles/modeles}
chmod -R a+rwX "$D/racine" "$D/modeles"
assets() { docker run --rm -v "$D/racine:/racine" -v "$D/modeles:/sortie" "$IMAGE" "$@"; }
assets telecharger --racine /racine --sans-modeles > "$D/telechargement.log" || { tail -n 20 "$D/telechargement.log"; exit 1; }
assets convertir --racine /racine --sortie /sortie --sans-blender
rendre() {
  local debut=$SECONDS
  docker run --rm --entrypoint /opt/blender/blender -v "$D/racine:/racine:ro" -v "$D/modeles:/sortie" "$IMAGE" \
    -b --factory-startup --python-exit-code 1 -P "/opt/assets/blender/$1.py" -- /racine /sortie/modeles > "$D/$1.log" 2>&1 \
    || { echo "$1 : ÉCHEC"; tail -n 15 "$D/$1.log"; return 1; }
  echo "$1 : $((SECONDS - debut)) s"
}
export -f rendre
# Le plus long d'abord ; un modèle qui échoue n'empêche pas de voir les autres.
xargs -n 1 -P "$(nproc)" bash -c 'rendre "$0"' <<< "$SCRIPTS" || echo "des modèles manquent"
find "$D/modeles" -type f | wc -l
du -sh "$D/modeles"
