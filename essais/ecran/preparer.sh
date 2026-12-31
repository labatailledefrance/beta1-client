#!/usr/bin/env bash
# Prépare l'essai à l'écran dans <dossier> : tiles de Brest et d'Ouessant, assets, scène, puis lance le serveur de données et
# deux serveurs du jeu, la scène (port 7425) et la partie officielle (port 7426).
#   preparer.sh <dossier> <image du serveur>
# <dossier>/modeles : assets convertis par l'image de beta1-assets ; ceux qui manquent (sources sous compte) viennent de
# la partie officielle, comme pour un joueur.
set -euo pipefail
ICI=$(cd "$(dirname "$0")" && pwd)
D=$(realpath "$1")
IMAGE=$2
OFFICIEL=https://srv.labatailledefrance.fr
TILES=https://github.com/labatailledefrance/beta1-datachain/releases/download/essai-brest-71a8ea8afade/essai-brest.tar.zst
TILES_SHA256=e097f05e094d22b943ab655b0028d6433cf46a0de1079bcae27ee3a8793af9b3

mkdir -p "$D"/{tiles,assets,tmp,meteo}
curl -fsSL --retry 3 -o "$D/tiles.tar.zst" "$TILES"
echo "$TILES_SHA256  $D/tiles.tar.zst" | sha256sum -c -
tar --zstd -xf "$D/tiles.tar.zst" -C "$D/tiles"

# Assets de la partie officielle, au rythme d'un joueur, puis ceux de cette version par-dessus.
publication=$(curl -fsS "$OFFICIEL/publications.json" | jq -r .assets)
curl -fsS "$OFFICIEL${publication}MANIFESTE" | awk 'NR > 2 { print $2 }' > "$D/fichiers"
(cd "$D/assets" && while read -r f; do
  [ -e "$D/modeles/$f" ] || printf 'url = "%s%s%s"\noutput = "%s"\n' "$OFFICIEL" "$publication" "$f" "$f"
done < "$D/fichiers" > "$D/a-prendre" && curl -fsS --retry 5 --create-dirs --rate 10/s -K "$D/a-prendre")
[ ! -d "$D/modeles" ] || cp -r "$D/modeles/." "$D/assets/"
{
  printf 'publication e55a1\nversion 0.0.0\n'
  (cd "$D/assets" && find . -type f ! -name MANIFESTE -printf '%P\n' | LC_ALL=C sort | xargs -d '\n' sha256sum)
} > "$D/MANIFESTE"
mv "$D/MANIFESTE" "$D/assets/MANIFESTE"
echo "assets : $(wc -l < "$D/a-prendre") lignes prises à la partie officielle, $(wc -l < "$D/assets/MANIFESTE") fichiers"

# La scène se compose du contenu de l'image elle-même.
conteneur=$(docker create "$IMAGE")
docker cp -q "$conteneur:/mods" "$D/mods"
docker rm "$conteneur" > /dev/null
python3 "$ICI/scene.py" "$D/mods/base" "$D/ecran" > "$D/scene.txt"
tiles=$(awk '$1 == "publication" { print $2 }' "$D/tiles/essai-ci/publication/MANIFESTE")
sed "s|@D@|$D|g; s|@TILES@|$tiles|g" "$ICI/nginx.conf" > "$D/nginx.conf"
nginx -e stderr -c "$D/nginx.conf"

# Midi en juin : on y voit clair. Le temps qu'il fait change d'une vue à l'autre (captures.sh).
DEPART=$(date -u -d '2030-06-21 11:00' +%s)000
echo "$DEPART" > "$D/depart"
"$ICI/meteo.py" calme "$D/meteo/meteo.bin" "$DEPART"

# Un serveur du jeu : <nom> <port> <mods> <scénario>. Le client y lit aussi /etat et /catalogue.
servir() {
  docker run -d --name "$1" --network host -v "$D/ecran:/mods/ecran:ro" -v "$D/tiles/essai-ci/publication:/tiles:ro" \
    -v "$D/meteo:/meteo:ro" \
    "$IMAGE" --listen "127.0.0.1:$2" --threads 1 --tiles /tiles --mod "$3" --scenario "$4" \
    --meteo /meteo/meteo.bin --depart "$DEPART"
  for _ in $(seq 60); do
    if curl -fsS "http://127.0.0.1:$2/etat"; then echo; return 0; fi
    sleep 2
  done
  docker logs "$1" 2>&1 | tail -n 50
  return 1
}
servir scene 7425 base,ecran ecran
servir officiel 7426 base,ecran metropole
# Le combat attend sa vue, qui le relance de son début (captures.sh).
servir combat 7427 base,ecran combat
docker stop -t 5 combat
