#!/usr/bin/env bash
# Une capture par vue de vues.txt, à tour de rôle entre <lots> machines.
#   captures.sh <client> <dossier de preparer.sh> <dossier des captures> <lot> <lots>
# VUES : motif (expression régulière) des seules vues à prendre ; vide : toutes.
set -uo pipefail
ICI=$(cd "$(dirname "$0")" && pwd)
CLIENT=$(realpath "$1")
ESSAI=$(realpath "$2")
mkdir -p "$3"
SORTIE=$(realpath "$3")
LOT=$4
LOTS=$5
export DISPLAY=:77 WGPU_ADAPTER_NAME=llvmpipe LBDF_INTRO=0 LBDF_FENETRE=1920x1080
export LBDF_SERVEUR=http://127.0.0.1:8080 LBDF_WS=ws://127.0.0.1:7425
unset WAYLAND_DISPLAY
echo 'pcm.!default { type null }' > "$SORTIE/asound.conf"
export ALSA_CONFIG_PATH=$SORTIE/asound.conf
Xvfb :77 -screen 0 1920x1080x24 &
ecran=$!
trap 'kill $ecran' EXIT
sleep 2

# Un appui, un clic au centre de l'image, ou en un point : clic:<x>:<y>.
appuyer() {
  local fenetre
  fenetre=$(xdotool search --onlyvisible --name . | head -n 1)
  xdotool windowfocus "$fenetre"
  if [[ $1 = clic* ]]; then
    local x=960 y=540
    [ "$1" = clic ] || IFS=: read -r _ x y <<< "$1"
    xdotool mousemove "$x" "$y"
    sleep 2
    xdotool mousedown 1
    sleep 1
    xdotool mouseup 1
  else
    xdotool keydown "$1"
    sleep 1
    xdotool keyup "$1"
  fi
}

n=0
rate=0
temps=calme
while IFS='|' read -r nom attente touche variables; do
  case $nom in '' | '#'*) continue ;; esac
  nom=$(xargs <<< "$nom")
  [[ -z ${VUES:-} || $nom =~ $VUES ]] || continue
  n=$((n + 1))
  [ $((n % LOTS)) = "$LOT" ] || continue
  attente=$(xargs <<< "$attente")
  touche=$(xargs <<< "$touche")
  read -ra gestes <<< "$touche"
  debut=$SECONDS
  # Avec une touche : une première image, la touche, puis la capture gardée.
  image="$SORTIE/$nom.png,$attente"
  [ "$touche" = - ] || image="$image,$((${#gestes[@]} + 1)),10"
  retirees=() vars=() arguments=() voulu=calme combat= tour= delai=1200
  for mot in $variables; do
    case $mot in
      -LBDF_*) retirees+=(-u "${mot#-}") ;;
      LBDF_*=*) vars+=("$mot") ;;
      METEO=*) voulu=${mot#METEO=} ;;
      COMBAT=*) combat=${mot#COMBAT=} ;;
      TOUR=*) tour=${mot#TOUR=} delai=3000 ;;
      *) arguments+=("$mot") ;;
    esac
  done
  if [ "$voulu" != "$temps" ]; then
    "$ICI/meteo.py" "$voulu" "$ESSAI/meteo/meteo.bin" "$(cat "$ESSAI/depart")" || rate=1
    temps=$voulu
    # Le serveur relit le fichier toutes les 30 s et l'ingère à la minute.
    sleep 95
  fi
  if [ -n "$combat" ]; then
    docker restart -t 5 combat > /dev/null
    until curl -fs http://127.0.0.1:7427/etat > /dev/null || [ $((SECONDS - debut)) -gt 120 ]; do sleep 2; done
    vars+=(LBDF_WS=ws://127.0.0.1:7427)
    image="$SORTIE/$nom.png,$attente,$combat,3"
  fi
  [ -z "$tour" ] || image="$SORTIE/$nom.png,$attente,$((tour + 1)),8"
  env "${retirees[@]}" XDG_CONFIG_HOME="$SORTIE/reglages" LBDF_HEURE=11 LBDF_CAPTURE="$image" "${vars[@]}" \
    timeout "$delai" "$CLIENT" "${arguments[@]}" > "$SORTIE/$nom.log" 2>&1 < /dev/null &
  client=$!
  if [ "$touche" != - ]; then
    while kill -0 $client 2> /dev/null && [ ! -e "$SORTIE/$nom-01.png" ]; do sleep 1; done
    appuyer "${gestes[0]}"
    # Les gestes suivants, chacun après l'image du précédent.
    for k in $(seq 2 "${#gestes[@]}"); do
      while kill -0 $client 2> /dev/null && [ ! -e "$SORTIE/$nom-$(printf %02d "$k").png" ]; do sleep 1; done
      appuyer "${gestes[k - 1]}"
    done
    # Une page de plus après chaque image ; un appui bref, que le clavier ne répète pas.
    for k in $(seq 2 "${tour:-1}"); do
      while kill -0 $client 2> /dev/null && [ ! -e "$SORTIE/$nom-$(printf %02d "$k").png" ]; do sleep 1; done
      xdotool key Down
    done
  fi
  wait $client
  code=$?
  faite="$SORTIE/$nom.png"
  if [ -n "$combat" ]; then
    docker stop -t 5 combat > /dev/null
    faite="$SORTIE/$nom-02.png"
  elif [ -n "$tour" ]; then
    rm -f "$SORTIE/$nom-01.png"
    faite="$SORTIE/$nom-$(printf %02d $((tour + 1))).png"
  elif [ ${#gestes[@]} -gt 1 ]; then
    faite="$SORTIE/$nom-$(printf %02d $((${#gestes[@]} + 1))).png"
  elif [ -e "$SORTIE/$nom-02.png" ]; then
    mv "$SORTIE/$nom-02.png" "$faite"
    rm -f "$SORTIE/$nom-01.png"
  fi
  if [ -e "$faite" ] && [ $code = 0 ]; then etat=faite; else etat="ÉCHEC (code $code)"; rate=1; fi
  echo "$nom : $etat, $((SECONDS - debut)) s, $(grep -c ' WARN ' "$SORTIE/$nom.log") avertissements, $(grep -c 'ERROR\|panicked' "$SORTIE/$nom.log") erreurs"
done < "$ICI/vues.txt"
rm -rf "$SORTIE/reglages" "$SORTIE/asound.conf"
exit $rate
