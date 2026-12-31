// Bridge with the Android app (android/app/src/main/java/io/github/linventif/bks/Bridge.kt). The app shows this same
// site and adds `window.BksNative` for what a web page cannot do.

type Port = { postMessage: (message: string) => void; onmessage: ((event: MessageEvent<string>) => void) | null };
type Pending = { resolve: (value: never) => void; reject: (error: Error) => void };

declare global {
  interface Window {
    BksNative?: Port;
    /** Called by the Android back button: true if the page closed something itself. */
    bksBack?: () => boolean;
  }
}

export interface AppStatus {
  version: string;
  /** The phone has a fingerprint, a face or a code. */
  lockAvailable: boolean;
  lock: boolean;
  updatesNeedPermission: boolean;
}

const port = window.BksNative;
export const isNativeApp = !!port;
export const isAndroid = /Android/.test(navigator.userAgent);

const PACKAGE = "io.github.linventif.bks";
export const APK_URL = "https://github.com/linventif/bank-n-budget-analysis/releases/latest/download/bks.apk";

/** Opens an enrolment link in the app from a browser. It names the package, so that no other app gets the link. */
export const openInApp = (link: string) => `intent://open?link=${encodeURIComponent(link)}#Intent;scheme=bks;package=${PACKAGE};end`;

const pending = new Map<number, Pending>();
let lastId = 0;

export function callNative<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (!port) return Promise.reject(new Error("Disponible seulement dans l'appli Android"));
  const id = ++lastId;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, { resolve, reject });
    port.postMessage(JSON.stringify({ id, method, params }));
  });
}

/** Colours behind the system bars: the header above, the page below. */
export function paintBars() {
  if (!port) return;
  // The canvas turns any CSS colour into the #rrggbb that Android reads.
  const ctx = document.createElement("canvas").getContext("2d")!;
  const css = getComputedStyle(document.documentElement);
  const hex = (name: string) => {
    ctx.fillStyle = css.getPropertyValue(name).trim();
    return ctx.fillStyle;
  };
  void callNative("bars.set", { top: hex("--color-base-100"), bottom: hex("--color-base-200") }).catch(() => {});
}

if (port) {
  port.onmessage = (event) => {
    const { id, result, error } = JSON.parse(event.data) as { id: number; result?: never; error?: string };
    const call = pending.get(id);
    pending.delete(id);
    if (error !== undefined) call?.reject(new Error(error));
    else call?.resolve(result as never);
  };
  window.bksBack = () => {
    const dialog = [...document.querySelectorAll("dialog")].filter((d) => d.open).pop();
    if (dialog) {
      dialog.close();
      return true;
    }
    const menu = document.querySelector<HTMLInputElement>("#nav-drawer");
    if (menu?.checked) {
      menu.click();
      return true;
    }
    return false;
  };
}
