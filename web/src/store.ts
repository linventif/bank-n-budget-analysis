// État global : version des données, catégories, statut (synchro / IA), notifications, thème.

import { createMemo, createResource, createRoot, createSignal, onCleanup } from "solid-js";
import { api, setUnauthorizedHandler, type Category, type Me, type Status } from "./api";
import { paintBars } from "./native";

export type Toast = { id: number; kind: "info" | "success" | "error"; text: string; action?: { label: string; run: () => void } };

export const store = createRoot(() => {
  // Incrémentée après chaque modification ou fin de tâche : toutes les ressources se rechargent.
  const [version, setVersion] = createSignal(0);
  const bump = () => setVersion((v) => v + 1);

  // --- Session : en local, toujours « connecté » ; à distance, passkey requise ---
  const offline: Me = { authenticated: false, local: false, has_passkeys: false, public_url: "" };
  const [me, { refetch: refetchMe, mutate: setMe }] = createResource(() => api.me().catch(() => offline));
  setUnauthorizedHandler(() => setMe((m) => (m ? { ...m, authenticated: false } : offline)));
  const signedIn = () => me()?.authenticated === true;
  const afterLogin = async () => {
    await refetchMe();
    bump();
    poll();
  };
  const logout = async () => {
    try {
      await api.logout();
    } finally {
      setMe((m) => (m ? { ...m, authenticated: false } : offline));
    }
  };

  const [categories, { mutate: mutateCategories }] = createResource(() => (signedIn() ? { v: version() } : false), () => api.categories(), {
    initialValue: [] as Category[],
  });
  const categoryById = createMemo(() => new Map(categories().map((c) => [c.id, c])));

  // --- Statut, interrogé plus souvent pendant une synchro ou une classification ---
  const [status, setStatus] = createSignal<Status | null>(null);
  let timer: number | undefined;
  let wasBusy = false;
  let lastLiveBump = 0;
  const poll = async () => {
    window.clearTimeout(timer);
    // Pas de requête de données tant que la session n'est pas ouverte.
    if (!signedIn()) {
      timer = window.setTimeout(poll, 3000);
      return;
    }
    try {
      const s = await api.status();
      const busy = s.syncing || s.ai.progress.running;
      if (wasBusy && !busy) bump();
      // Pendant la classification IA, rafraîchir les données au plus toutes les 15 s.
      const prev = status();
      if (s.ai.progress.running && prev && s.ai.progress.classified !== prev.ai.progress.classified && Date.now() - lastLiveBump > 15000) {
        lastLiveBump = Date.now();
        bump();
      }
      wasBusy = busy;
      setStatus(s);
      timer = window.setTimeout(poll, busy ? 2000 : 30000);
    } catch {
      timer = window.setTimeout(poll, 10000);
    }
  };
  poll();
  onCleanup(() => window.clearTimeout(timer));

  // The Android app and installed pages stay open for days: coming back after a while shows fresh data.
  let hiddenAt = Date.now();
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") hiddenAt = Date.now();
    else if (Date.now() - hiddenAt > 60_000 && signedIn()) {
      bump();
      poll();
    }
  });

  // --- Notifications ---
  const [toasts, setToasts] = createSignal<Toast[]>([]);
  let nextId = 1;
  const dismiss = (id: number) => setToasts((t) => t.filter((x) => x.id !== id));
  const toast = (text: string, kind: Toast["kind"] = "info", action?: Toast["action"]) => {
    const id = nextId++;
    setToasts((t) => [...t.slice(-3), { id, kind, text, action }]);
    window.setTimeout(() => dismiss(id), action ? 8000 : 4500);
  };

  // --- Thème ---
  type Theme = "system" | "light" | "dark";
  const read = (): Theme => {
    try {
      const v = localStorage.getItem("bks-theme");
      return v === "light" || v === "dark" ? v : "system";
    } catch {
      return "system";
    }
  };
  const [theme, setThemeSignal] = createSignal<Theme>(read());
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const apply = () => {
    const t = theme();
    const dark = t === "dark" || (t === "system" && media.matches);
    const root = document.documentElement;
    root.setAttribute("data-theme", dark ? "bks-dark" : "bks");
    // Barre système du téléphone : même couleur que l'en-tête.
    const bar = getComputedStyle(root).getPropertyValue("--color-base-100").trim();
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", bar);
    paintBars();
  };
  paintBars();
  media.addEventListener("change", apply);
  const setTheme = (t: Theme) => {
    setThemeSignal(t);
    try {
      if (t === "system") localStorage.removeItem("bks-theme");
      else localStorage.setItem("bks-theme", t);
    } catch {
      /* stockage indisponible : le choix vaut pour la session */
    }
    apply();
  };

  // Masquer les virements entre mes comptes dans les listes (préférence locale, activée par défaut).
  const readHide = () => {
    try {
      return localStorage.getItem("bks-hide-transfers") !== "0";
    } catch {
      return true;
    }
  };
  const [hideTransfers, setHideTransfersSignal] = createSignal(readHide());
  const setHideTransfers = (v: boolean) => {
    setHideTransfersSignal(v);
    try {
      localStorage.setItem("bks-hide-transfers", v ? "1" : "0");
    } catch {
      /* préférence non mémorisée */
    }
  };

  // Vue des dépenses : détail par catégorie, prévu / non prévu, vital / plaisir (préférence locale).
  type CategoryView = "detail" | "budget" | "simple";
  const readView = (): CategoryView => {
    try {
      const v = localStorage.getItem("bks-category-view");
      return v === "budget" || v === "simple" ? v : "detail";
    } catch {
      return "detail";
    }
  };
  const [categoryView, setCategoryViewSignal] = createSignal<CategoryView>(readView());
  const setCategoryView = (v: CategoryView) => {
    setCategoryViewSignal(v);
    try {
      localStorage.setItem("bks-category-view", v);
    } catch {
      /* préférence non mémorisée */
    }
  };

  // Panneau « classification terminée » masqué par l'utilisateur (identifié par sa date de fin).
  const [dismissedRun, setDismissedRun] = createSignal<string | null>(null);

  return {
    categoryView,
    setCategoryView,
    me,
    signedIn,
    afterLogin,
    logout,
    hideTransfers,
    setHideTransfers,
    dismissedRun,
    setDismissedRun,
    version,
    bump,
    categories,
    mutateCategories,
    categoryById,
    /** Catégorie principale d'une catégorie (elle-même si c'en est une). */
    rootCategory: (id: number) => categoryById().get(id)?.parent_id ?? id,
    status,
    refreshStatus: poll,
    toasts,
    toast,
    dismiss,
    theme,
    setTheme,
  };
});

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));
