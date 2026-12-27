// Thème appliqué avant le premier rendu (pas de flash). Fichier séparé : la CSP interdit les scripts inline.
(function () {
  var pref = "system";
  try { pref = localStorage.getItem("bks-theme") || "system"; } catch (e) {}
  var dark = pref === "dark" || (pref === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.setAttribute("data-theme", dark ? "bks-dark" : "bks");
  // Barre système du téléphone : même couleur que l'en-tête (--color-base-100, le CSS n'est pas encore chargé).
  var bar = document.querySelector('meta[name="theme-color"]');
  if (bar) bar.setAttribute("content", dark ? "#1a1a19" : "#fcfcfb");
})();
