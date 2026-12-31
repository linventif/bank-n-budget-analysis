# bks

Suivi personnel de mes comptes bancaires via [Enable Banking](https://enablebanking.com)
(DSP2, mode restreint gratuit pour ses propres comptes), avec analyses budgétaires
et classement des dépenses par un modèle d'IA **local** ou, au choix, par ton abonnement Claude.

## Architecture

```
Internet ── Cloudflare tunnel (bks.example.com) ──▶ 127.0.0.1:9889   /terms /privacy /callback /mcp
Navigateur local ───────────────────────────────▶ 127.0.0.1:9890   frontend Solid + /api + /mcp (jamais exposé)
                                                      │
                          data/bank.db (SQLite, chmod 600)   vLLM 127.0.0.1:8000 (IA locale)
```

- **Backend** Rust (axum, rusqlite) — `src/`
- **Frontend** SolidJS + Tailwind v4 + daisyUI v5 + Iconify (Lucide embarqué) — `web/`
- Deux écoutes séparées : le tunnel ne voit que les pages publiques, le retour d'autorisation et, si
  `public_dashboard` est actif, le tableau de bord (passkey) et le connecteur Claude (jeton).
  L'interface privée vérifie `Host` (anti DNS-rebinding) et `Origin` sur les requêtes non-GET.

## Accès distant (passkeys)

Avec `server.public_dashboard = true` (par défaut), le tableau de bord est aussi servi sur
l'adresse publique, **derrière une connexion par passkey uniquement** (WebAuthn, `webauthn-rs`).

- **En local** (`localhost:9890`) : aucune authentification. Page **Appareils** : générer un lien
  d'ajout (QR code, usage unique, 10 min), renommer / supprimer les passkeys, fermer les sessions.
- **À distance** : toute l'API exige une session ; seuls `/api/auth/*` (connexion, ajout),
  `/terms`, `/privacy`, `/callback` et les fichiers de l'interface sont accessibles sans.
  `/mcp` demande un jeton de connecteur (voir [Connecteur Claude](#connecteur-claude-mcp)).
- Session : jeton aléatoire 256 bits en cookie `__Host-bks` (HttpOnly, Secure, SameSite=Strict),
  seul son SHA-256 est stocké ; 30 jours glissants. Hôte et Origin vérifiés, CSP stricte, HSTS.
- Le jeton d'ajout voyage dans le fragment d'URL (`/enroll#t=…`) : ni journalisé par le tunnel ni
  envoyé au serveur avec la page. La gestion des appareils n'existe que sur l'interface locale.
- Pour couper l'accès distant au tableau de bord et au connecteur : `server.public_dashboard = false`.

## Application Android

Un APK affiche ce même site et y ajoute le verrouillage par empreinte ou code, des raccourcis et la mise à jour
automatique. Il demande l'adresse du serveur au premier lancement.

1. Télécharger [bks.apk](https://github.com/linventif/bank-n-budget-analysis/releases/latest/download/bks.apk) sur le
   téléphone et l'installer.
2. Indiquer l'adresse du serveur (`bks.example.com`), puis se connecter avec la passkey du téléphone. Sans passkey :
   scanner le QR code de la page **Appareils**, puis « Ouvrir dans l'appli ».

La CI construit, signe et publie l'APK à chaque changement du dossier `android/` sur `main`. Détails, développement et
clé de signature : [docs/android.md](docs/android.md).

## Mise en route

```bash
cp config.example.toml config.toml        # puis remplir
(cd web && pnpm install && pnpm build)    # frontend → web/dist
cargo run --release                       # http://localhost:9890
```

IA locale (facultative, mais c'est elle qui classe les marchands inconnus) : vLLM sur CPU,
dans Docker, avec Qwen3-4B quantifié AWQ (~9 Go de RAM une fois chargé) :

```bash
./scripts/vllm.sh start     # 1er lancement : téléchargement du modèle, puis 2 à 4 min de chargement
./scripts/vllm.sh stop      # libère la mémoire quand on n'en a pas besoin
```

Le port 8000 n'est publié que sur 127.0.0.1. Tout autre serveur compatible OpenAI convient
(`[ai] provider = "vllm"`, `url = …/v1`), ainsi qu'Ollama (`provider = "ollama"`).

Sans IA locale, ton abonnement Claude peut prendre le relais. bks lance alors le programme officiel
[Claude Code](https://claude.com/claude-code), connecté à ton compte, et ne voit jamais tes identifiants :

```bash
curl -fsSL https://claude.ai/install.sh | bash    # si Claude Code n'est pas déjà installé
~/.local/bin/claude auth login
```

```toml
[ai.claude]          # dans config.toml, puis relancer bks
enabled = true
```

Le serveur local reste prioritaire dès qu'il répond ; `[ai] enabled = false` pour ne plus l'essayer.
**Désactivé par défaut, car des données quittent alors la machine** : pour chaque marchand à classer,
Anthropic reçoit le libellé, la contrepartie, le type d'opération, le montant moyen et le nombre d'opérations,
avec tes catégories et des exemples de classements passés. Ces appels comptent dans les limites d'usage de l'abonnement.

Côté Enable Banking (application **Production**) :

Remplacer `bks.example.com` par le nom d'hôte défini dans `server.public_url`.

| Champ | Valeur |
|---|---|
| Allowed redirect URLs | `https://bks.example.com/callback` |
| Privacy URL | `https://bks.example.com/privacy` |
| Terms URL | `https://bks.example.com/terms` |

Ranger la clé privée hors du dépôt : `~/.config/bank-analysis/<app_id>.pem` (chmod 600),
puis « Activate by linking accounts » pour lier ses comptes. Une banque doit être autorisée
via le même pays que lors du linking (`countries = ["FR", "FI"]`).

## Développement

Prérequis : Rust stable récent (édition 2024), Node ≥ 20 et pnpm ; Docker seulement pour l'IA locale.

**Utiliser une instance de dev séparée.** Sans `BKS_CONFIG`, le binaire lit `config.toml`, donc la
vraie base : migrations, recatégorisation et import de `budget-seed.json` s'y appliquent dès le
démarrage. Une config de dev à part, avec sa propre base et ses propres ports :

```bash
mkdir -p dev
cat > dev/config.toml <<'EOF'
[server]
public_url  = "http://localhost:19889"   # « localhost » et pas une IP : exigé par WebAuthn
public_addr = "127.0.0.1:19889"
local_addr  = "127.0.0.1:19890"
database    = "dev/bank.db"              # budget-seed.json est cherché dans ce dossier
web_dir     = "web/dist"

[ai]
enabled = false                          # ou laisser vLLM / Ollama tourner
EOF
```

Pour travailler sur de vraies données, partir d'une **copie** de la base (pas d'un `cp` :
le serveur en cours a un journal WAL) :

```bash
python3 -c "import sqlite3; sqlite3.connect('file:data/bank.db?mode=ro', uri=True).backup(sqlite3.connect('dev/bank.db'))"
```

Puis deux terminaux :

```bash
# 1. backend (recompiler et relancer après chaque modification Rust)
BKS_CONFIG=dev/config.toml cargo run

# 2. frontend avec rechargement à chaud → http://localhost:5173
cd web && pnpm install && BKS_API=http://127.0.0.1:19890 pnpm dev
```

Vite relaie `/api` vers `BKS_API` (par défaut `127.0.0.1:9890`, l'instance principale).
L'interface locale ne demande pas de connexion ; les passkeys ne servent qu'à l'accès distant.

Vérifications avant de commiter :

```bash
cargo test && cargo clippy
(cd web && pnpm build)       # tsc --noEmit puis build de production
(cd android && ./gradlew :app:lintDebug :app:testDebugUnitTest :app:assembleDebug)   # JDK 21 et SDK Android
```

En production, le serveur sert `web/dist` : après une modification du frontend, refaire
`pnpm build` puis recharger la page ; après une modification Rust, `cargo build --release`
et relancer le binaire.

## Déploiement

Déploiement sur Proxmox avec Terraform (`infra/proxmox/`), à partir du code de cette machine, sans GitHub :

```bash
./scripts/deploy.sh    # tests, compilation, plan Terraform à valider, mise en ligne
```

La CI publie aussi une image tout-en-un (`Dockerfile`) sur `ghcr.io/linventif/bank-n-budget-analysis` à chaque
push sur `main`. Les deux méthodes : [docs/deployment/proxmox.md](docs/deployment/proxmox.md).

## Catégorisation

Par ordre de priorité (une étape ne touche jamais ce qu'une étape plus prioritaire a décidé) :

1. **Manuel** — choix fait dans l'interface ; jamais modifié automatiquement.
2. **Règles** — « le libellé contient … » → catégorie (le motif le plus long gagne).
3. **Mémoire** — même marchand (libellé normalisé) qu'une opération classée à la main. Si le libellé ne nomme qu'un
   intermédiaire (« PAYPAL *PAIEMENT »), seules les opérations du même montant suivent.
4. **Virements internes / épargne** — à son propre nom, paires débit/crédit entre ses comptes,
   poches et coffres Revolut.
5. **IA** — vLLM (ou Ollama), sinon l'abonnement Claude s'il est activé : un appel par lot de marchands
   (pas par opération), sortie contrainte par un schéma JSON dont l'énumération ne contient que les
   catégories cohérentes avec le sens de l'opération. Les classements à confiance < 0,6 sont marqués « À vérifier ».

Les descriptions des catégories sont envoyées au modèle : les enrichir (enseignes, exemples)
améliore le classement.

Une catégorie peut être rangée dans une autre du même type (un seul niveau, page Catégories), par exemple
« Carburant & péages » dans « Véhicule ». Le total d'une catégorie comprend toujours ses sous-catégories. Dans le
budget, un poste lié à une sous-catégorie passe avant celui de sa catégorie principale : rien n'est compté deux fois.

« Tout reclasser » refait tout ce que l'IA a décidé, y compris les classements faits par Claude depuis une
conversation. Les choix manuels et les règles ne bougent pas.

## Connecteur Claude (MCP)

bks est aussi un serveur [MCP](https://modelcontextprotocol.io) : depuis une conversation, Claude peut
consulter les comptes (soldes, opérations, tendances, récurrents, budget) et faire le tri (classer des
marchands, créer ou supprimer des règles, créer ou modifier des catégories, exclure des opérations, lancer
une synchronisation). Il n'a pas accès aux passkeys, aux connecteurs, aux connexions bancaires, à la
modification du budget ni à la suppression de catégories. Ce qu'il consulte est envoyé à Anthropic.

- **claude.ai (web, téléphone, ordinateur)** : interface locale › **Appareils** › Connecteurs Claude › créer un
  connecteur. Le jeton ne s'affiche qu'une fois. Puis, sur
  [claude.ai › Connecteurs](https://claude.ai/customize/connectors), « Add custom connector » : adresse
  `https://bks.example.com/mcp`, méthode « API key », et le jeton (envoyé en `Authorization: Bearer …`).
- **Claude Code, sur la machine où l'interface locale est ouverte** (sans jeton) :
  `claude mcp add --transport http bks http://localhost:9890/mcp`

Décocher « Autoriser les modifications » crée un connecteur en lecture seule. Seul le SHA-256 du jeton est
stocké ; « Révoquer » coupe l'accès immédiatement. Quiconque a le jeton a les mêmes droits que Claude : le
traiter comme un mot de passe.

## Budget

Onglet **Budget**, structuré comme un tableur : postes (lignes, groupés par section) × périodes
(colonnes, ex. « Toulouse » × 5 mois puis « Lille » × 4 mois), plus une colonne annuel / ponctuel.
Types de poste : dépense, aide / revenu (réduit le reste à charge), salaire, info (hors totaux).

- **Calendrier** : période appliquée à chaque mois (ex. alternance cours / entreprise), prioritaire sur le début des périodes.
- **Plan** : édition directe des montants ; totaux « dépenses − aides = reste à charge » et
  « salaire − reste à charge = disponible », par période et sur toute la durée.
- **Suivi** (budget dynamique) : pour un mois, prévu / réel / détecté (moyenne des 3 mois
  précédents) par poste. Un poste se rattache aux opérations par motif de libellé (prioritaire)
  ou par catégorie, dans le bon sens (dépense = débit). Hors budget et récurrents non budgétés
  peuvent être ajoutés en un clic ; « viser » aligne l'objectif sur le détecté.
- **Récurrents** : abonnements (montant fixe), dépenses et revenus réguliers ; cadence
  hebdomadaire, mensuelle, trimestrielle ou annuelle ; en retard / arrêtés.
- Création : vierge, depuis les dépenses détectées, ou copie. Le budget actif alimente le tableau de bord.
- Un `data/budget-seed.json` (hors dépôt) est importé une fois au démarrage, puis renommé.

## Bourse

- **Compte-titres** (non exposé par l'API bancaire) : versements nets déduits des virements
  « To / From investment account » (motifs réglables), valeur saisie à la main → plus-value.
- **Valeurs suivies** : clôtures quotidiennes en cache local, rafraîchies toutes les 6 h.
  Indices via l'API FRED (`[market] fred_key`, ex. SP500), actions via Alpha Vantage
  (`[market] alphavantage_key`, ex. OVH.PAR) ; deux clés gratuites.

## Analyses

Tableau de bord mensuel (dépenses vs moyenne à date, solde, taux d'épargne, rythme cumulé,
budgets, catégories, marchands, 12 mois, paiements récurrents), tendances par catégorie
(carte de chaleur), recherche et filtres sur les opérations.

## Flux bancaire

1. Comptes & IA → choisir la banque → `POST /auth` → page de la banque.
2. La banque renvoie vers `https://bks.example.com/callback?code=…&state=…`
   (`state` à usage unique, valable 1 h) → `POST /sessions` → comptes enregistrés.
3. Synchro immédiate (historique le plus long possible), puis à la demande :
   soldes + transactions depuis la dernière opération connue − 10 jours, puis catégorisation.

Le consentement expire (180 j max) : il suffit de relancer l'autorisation, les comptes
sont rattachés par `identification_hash`.
