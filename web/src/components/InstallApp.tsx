import { createSignal, Show } from "solid-js";
import { APK_URL, isAndroid } from "../native";
import { Ico } from "./ui";

/** Événement propre aux navigateurs Chromium, absent des types du DOM. */
interface InstallPromptEvent extends Event {
  prompt(): Promise<{ outcome: "accepted" | "dismissed" }>;
}

// L'événement n'est émis qu'une fois, peu après le chargement : on l'écoute dès l'import, avant tout rendu.
const [prompt, setPrompt] = createSignal<InstallPromptEvent | null>(null);
const [installed, setInstalled] = createSignal(
  window.matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true,
);
window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  setPrompt(e as InstallPromptEvent);
});
window.addEventListener("appinstalled", () => {
  setPrompt(null);
  setInstalled(true);
});

// iPadOS se présente comme un Mac : seul l'écran tactile le distingue.
const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

/** Android : l'APK. Ailleurs, ajout à l'écran d'accueil : fenêtre du navigateur si elle existe, sinon la marche à suivre. */
export function InstallApp() {
  let dialog!: HTMLDialogElement;
  const install = async () => {
    const p = prompt();
    if (!p || isAndroid) return dialog.showModal();
    // Utilisable une seule fois : en cas de refus, le bouton affiche ensuite la marche à suivre.
    setPrompt(null);
    await p.prompt();
  };

  return (
    <Show when={!installed() && (prompt() || ios || isAndroid)}>
      <button type="button" class="btn btn-ghost btn-sm w-full justify-start" onClick={install}>
        <Ico icon="lucide:smartphone" /> Installer l'application
      </button>
      <dialog ref={dialog} class="modal modal-bottom sm:modal-middle">
        <div class="modal-box">
          <h3 class="text-lg font-semibold">{isAndroid ? "Installer l'appli Android" : "Ajouter bks à l'écran d'accueil"}</h3>
          <Show
            when={ios}
            fallback={
              <>
                <a class="btn btn-primary btn-block mt-4" href={APK_URL}>
                  <Ico icon="lucide:download" /> Télécharger l'appli
                </a>
                <ol class="mt-4 list-decimal space-y-2 pl-5 text-sm">
                  <li>
                    Ouvre <b>bks.apk</b> depuis la notification de téléchargement, et autorise l'installation si le téléphone le demande.
                  </li>
                  <li>
                    Dans l'appli, indique l'adresse <b>{location.host}</b>, puis connecte-toi avec ta passkey.
                  </li>
                </ol>
              </>
            }
          >
            <ol class="mt-3 list-decimal space-y-2 pl-5 text-sm">
              <li>
                Touche le bouton Partager <Ico icon="lucide:share" /> du navigateur.
              </li>
              <li>
                Choisis «&nbsp;Sur l'écran d'accueil&nbsp;» <Ico icon="lucide:square-plus" />, puis «&nbsp;Ajouter&nbsp;».
              </li>
            </ol>
            <p class="text-muted mt-3 text-xs">Au premier lancement, reconnecte-toi avec ta passkey&nbsp;: l'application a sa propre session.</p>
          </Show>
          <form method="dialog" class="modal-action">
            <button class="btn">Fermer</button>
          </form>
        </div>
        <form method="dialog" class="modal-backdrop">
          <button>fermer</button>
        </form>
      </dialog>
    </Show>
  );
}
