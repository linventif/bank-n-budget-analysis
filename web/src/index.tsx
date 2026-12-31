/* @refresh reload */
import "./app.css";
import lucide from "@iconify-json/lucide/icons.json";
import { addCollection } from "@iconify-icon/solid";
import { Route, Router, useLocation } from "@solidjs/router";
import { lazy, Match, Show, Switch, type JSX } from "solid-js";
import { render } from "solid-js/web";
import { Layout, Toasts } from "./components/Layout";
import Dashboard from "./pages/Dashboard";
import Enroll from "./pages/Enroll";
import Login from "./pages/Login";
import { store } from "./store";

// Page left open while the server was updated: its old scripts are gone, only a reload finds the new ones. At most once
// a minute, so that a broken server does not cause a loop.
window.addEventListener("vite:preloadError", () => {
  try {
    const last = Number(sessionStorage.getItem("bks-reloaded") ?? 0);
    if (Date.now() - last < 60_000) return;
    sessionStorage.setItem("bks-reloaded", String(Date.now()));
  } catch {
    return;
  }
  location.reload();
});

// Icônes Lucide embarquées : aucune requête réseau pour les afficher.
addCollection(lucide);

const Transactions = lazy(() => import("./pages/Transactions"));
const Trends = lazy(() => import("./pages/Trends"));
const BudgetPage = lazy(() => import("./pages/Budget"));
const CalendarPage = lazy(() => import("./pages/Calendar"));
const Bourse = lazy(() => import("./pages/Bourse"));
const Categories = lazy(() => import("./pages/Categories"));
const Accounts = lazy(() => import("./pages/Accounts"));
const Devices = lazy(() => import("./pages/Devices"));

/** En local : accès direct. À distance : écran d'ajout d'appareil ou de connexion tant qu'aucune session. */
function Root(props: { children?: JSX.Element }) {
  const location = useLocation();
  return (
    <>
      <Show when={store.me()} fallback={<div class="flex min-h-dvh items-center justify-center"><span class="loading loading-spinner loading-md" /></div>}>
        <Switch>
          <Match when={!store.me()!.local && location.pathname === "/enroll"}>
            <Enroll />
          </Match>
          <Match when={!store.signedIn()}>
            <Login />
          </Match>
          <Match when={true}>
            <Layout>{props.children}</Layout>
          </Match>
        </Switch>
      </Show>
      <Toasts />
    </>
  );
}

render(
  () => (
    <Router root={Root}>
      <Route path="/" component={Dashboard} />
      <Route path="/operations" component={Transactions} />
      <Route path="/budget" component={BudgetPage} />
      <Route path="/calendrier" component={CalendarPage} />
      <Route path="/tendances" component={Trends} />
      <Route path="/bourse" component={Bourse} />
      <Route path="/categories" component={Categories} />
      <Route path="/comptes" component={Accounts} />
      <Route path="/appareils" component={Devices} />
      <Route path="*" component={Dashboard} />
    </Router>
  ),
  document.getElementById("root")!,
);
