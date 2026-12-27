#!/usr/bin/env bash
# Une capture par vue de vues.txt, à tour de rôle entre <lots> machines.
#   captures.sh <client> <dossier des captures> <lot> <lots>
set -uo pipefail
ICI=$(cd "$(dirname "$0")" && pwd)
CLIENT=$(realpath "$1")
mkdir -p "$2"
SORTIE=$(realpath "$2")
LOT=$3
LOTS=$4
export DISPLAY=:77 WGPU_ADAPTER_NAME=llvmpipe LBDF_INTRO=0 LBDF_FENETRE=1920x1080
export LBDF_SERVEUR=http://127.0.0.1:8080 LBDF_WS=ws://127.0.0.1:7425
unset WAYLAND_DISPLAY
echo 'pcm.!default { type null }' > "$SORTIE/asound.conf"
export ALSA_CONFIG_PATH=$SORTIE/asound.conf
Xvfb :77 -screen 0 1920x1080x24 &
ecran=$!
trap 'kill $ecran' EXIT
sleep 2

n=0
rate=0
while IFS='|' read -r nom attente touche variables; do
  case $nom in '' | '#'*) continue ;; esac
  nom=$(xargs <<< "$nom")
  n=$((n + 1))
  [ $((n % LOTS)) = "$LOT" ] || continue
  attente=$(xargs <<< "$attente")
  touche=$(xargs <<< "$touche")
  debut=$SECONDS
  # Avec une touche : une première image, la touche, puis la capture gardée.
  image="$SORTIE/$nom.png,$attente"
  [ "$touche" = - ] || image="$image,2,10"
  retirees=() vars=() arguments=()
  for mot in $variables; do
    case $mot in
      -LBDF_*) retirees+=(-u "${mot#-}") ;;
      LBDF_*=*) vars+=("$mot") ;;
      *) arguments+=("$mot") ;;
    esac
  done
  env "${retirees[@]}" XDG_CONFIG_HOME="$SORTIE/reglages" LBDF_HEURE=11 LBDF_CAPTURE="$image" "${vars[@]}" \
    timeout 900 "$CLIENT" "${arguments[@]}" > "$SORTIE/$nom.log" 2>&1 < /dev/null &
  client=$!
  if [ "$touche" != - ]; then
    while kill -0 $client 2> /dev/null && [ ! -e "$SORTIE/$nom-01.png" ]; do sleep 1; done
    fenetre=$(xdotool search --onlyvisible --name . | head -n 1)
    xdotool windowfocus "$fenetre" keydown "$touche"
    sleep 1
    xdotool keyup "$touche"
  fi
  wait $client
  code=$?
  [ ! -e "$SORTIE/$nom-02.png" ] || { mv "$SORTIE/$nom-02.png" "$SORTIE/$nom.png"; rm -f "$SORTIE/$nom-01.png"; }
  if [ -e "$SORTIE/$nom.png" ] && [ $code = 0 ]; then etat=faite; else etat="ÉCHEC (code $code)"; rate=1; fi
  echo "$nom : $etat, $((SECONDS - debut)) s, $(grep -c ' WARN ' "$SORTIE/$nom.log") avertissements, $(grep -c 'ERROR\|panicked' "$SORTIE/$nom.log") erreurs"
done < "$ICI/vues.txt"
rm -rf "$SORTIE/reglages" "$SORTIE/asound.conf"
exit $rate
