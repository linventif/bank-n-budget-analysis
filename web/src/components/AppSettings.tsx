import { createResource, createSignal, onCleanup, Show } from "solid-js";
import { callNative, type AppStatus } from "../native";
import { errorText, store } from "../store";
import { Ico, Spinner } from "./ui";

const HOUR = 3_600_000;

/** Settings of the Android app itself: lock, updates, server. Shown only inside the app. */
export function AppSettings() {
  let dialog!: HTMLDialogElement;
  const [status, { refetch, mutate }] = createResource(() => callNative<AppStatus>("app.status"));
  // Offline or GitHub unreachable: no update to offer, and nothing to complain about.
  const [update, { refetch: check }] = createResource(() =>
    callNative<{ version: string | null }>("update.check")
      .then((u) => u.version)
      .catch(() => null),
  );
  const [installing, setInstalling] = createSignal(false);

  let checkedAt = Date.now();
  const onVisible = () => {
    if (document.visibilityState !== "visible") return;
    // Back from the Android settings, where the permission may just have been given.
    refetch();
    if (Date.now() - checkedAt > HOUR) {
      checkedAt = Date.now();
      check();
    }
  };
  document.addEventListener("visibilitychange", onVisible);
  onCleanup(() => document.removeEventListener("visibilitychange", onVisible));

  const act = async (run: () => Promise<unknown>) => {
    try {
      await run();
    } catch (e) {
      store.toast(errorText(e), "error");
    }
  };
  const install = async () => {
    setInstalling(true);
    await act(() => callNative("update.install"));
    setInstalling(false);
  };

  return (
    <>
      <button type="button" class="btn btn-ghost btn-sm w-full justify-start" onClick={() => dialog.showModal()}>
        <Ico icon="lucide:smartphone" /> Réglages de l'appli
        <Show when={update.latest}>
          <span class="badge badge-primary badge-xs ml-auto">Mise à jour</span>
        </Show>
      </button>
      <dialog ref={dialog} class="modal modal-bottom sm:modal-middle">
        <div class="modal-box">
          <h3 class="text-lg font-semibold">Réglages de l'appli</h3>
          <Show when={status.latest}>
            {(s) => (
              <div class="divide-base-200 mt-2 flex flex-col divide-y">
                <label class="flex items-center gap-4 py-3">
                  <span class="flex-1">
                    <span class="block text-sm font-medium">Verrouiller l'appli</span>
                    <span class="text-muted block text-xs">
                      {s().lockAvailable
                        ? "Empreinte, visage ou code du téléphone, à l'ouverture et après une minute d'absence."
                        : "Ajoute d'abord un code ou une empreinte dans les réglages du téléphone."}
                    </span>
                  </span>
                  <input
                    type="checkbox"
                    class="toggle toggle-primary"
                    checked={s().lock}
                    disabled={!s().lockAvailable}
                    onChange={(e) => {
                      const enabled = e.currentTarget.checked;
                      void act(async () => mutate(await callNative<AppStatus>("lock.set", { enabled })));
                    }}
                  />
                </label>
                <Show when={update.latest}>
                  <div class="flex items-center gap-4 py-3">
                    <span class="flex-1">
                      <span class="block text-sm font-medium">Version {update.latest} disponible</span>
                      <span class="text-muted block text-xs">L'appli se ferme pendant l'installation.</span>
                    </span>
                    <button type="button" class="btn btn-primary btn-sm" disabled={installing()} onClick={install}>
                      <Show when={installing()}>
                        <Spinner class="loading-xs" />
                      </Show>
                      Installer
                    </button>
                  </div>
                </Show>
                <Show when={s().updatesNeedPermission}>
                  <div class="flex items-center gap-4 py-3">
                    <span class="flex-1">
                      <span class="block text-sm font-medium">Mises à jour automatiques</span>
                      <span class="text-muted block text-xs">Active l'autorisation pour bks dans l'écran qui s'ouvre.</span>
                    </span>
                    <button type="button" class="btn btn-sm" onClick={() => act(() => callNative("update.allow"))}>
                      Autoriser
                    </button>
                  </div>
                </Show>
                <div class="flex items-center gap-4 py-3">
                  <span class="min-w-0 flex-1">
                    <span class="block text-sm font-medium">Serveur</span>
                    <span class="text-muted block truncate text-xs">{location.host}</span>
                  </span>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => {
                      dialog.close();
                      void act(() => callNative("server.change"));
                    }}
                  >
                    Changer
                  </button>
                </div>
                <p class="text-muted py-3 text-xs">bks pour Android, version {s().version}</p>
              </div>
            )}
          </Show>
          <form method="dialog" class="modal-action mt-2">
            <button class="btn">Fermer</button>
          </form>
        </div>
        <form method="dialog" class="modal-backdrop">
          <button>fermer</button>
        </form>
      </dialog>
    </>
  );
}
