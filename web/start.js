// Démarre le client si le navigateur propose WebGPU (seule API de rendu, F-04).
// Le wasm est téléchargé ici, avec son avancement affiché ; l'écran de
// chargement du jeu (Bevy) prend ensuite le relais et retire celui-ci.
const message = document.getElementById("message");
const chargement = document.getElementById("chargement");
// Taille du wasm, écrite à la construction de l'image (Dockerfile) : la
// réponse est compressée à la volée, sans Content-Length utilisable.
const TAILLE = Number("@TAILLE_WASM@");

function mo(octets) {
  return (octets / 1e6).toLocaleString("fr-FR", { maximumFractionDigits: 1 });
}

async function telecharger(url) {
  const reponse = await fetch(url);
  if (!reponse.ok || !reponse.body) {
    throw new Error(`HTTP ${reponse.status}`);
  }
  const texte = chargement.querySelector(".texte");
  const barre = chargement.querySelector(".barre > div");
  let recus = 0;
  const suivi = new TransformStream({
    transform(morceau, sortie) {
      recus += morceau.byteLength;
      if (Number.isFinite(TAILLE) && TAILLE > 0) {
        texte.textContent = `Téléchargement du jeu : ${mo(recus)} / ${mo(TAILLE)} Mo`;
        barre.style.width = `${Math.min(100, (100 * recus) / TAILLE)}%`;
      } else {
        texte.textContent = `Téléchargement du jeu : ${mo(recus)} Mo`;
      }
      sortie.enqueue(morceau);
    },
  });
  return new Response(reponse.body.pipeThrough(suivi), { headers: { "Content-Type": "application/wasm" } });
}

if (!("gpu" in navigator)) {
  chargement.remove();
  message.textContent = "Ce navigateur ne propose pas WebGPU, nécessaire au jeu.";
  message.style.display = "grid";
} else {
  try {
    const { default: init } = await import("./beta1_client.js");
    await init({ module_or_path: await telecharger("./beta1_client_bg.wasm") });
  } catch (e) {
    // winit peut rendre la main par une exception : ce n'est pas une erreur.
    if (String(e).includes("Using exceptions for control flow")) {
      throw e;
    }
    chargement.remove();
    message.textContent = `Le jeu n'a pas pu démarrer : ${e}`;
    message.style.display = "grid";
  }
}
