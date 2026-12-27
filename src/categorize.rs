//! Catégorisation, par ordre de priorité :
//! 1. choix manuel (`user`) : jamais modifié automatiquement ;
//! 2. règles (`rule`) : « le libellé contient … » ;
//! 3. mémoire (`memory`) : même marchand qu'une opération classée à la main (et même montant quand le libellé ne nomme
//!    qu'un intermédiaire comme PayPal) ;
//! 4. virements internes (`transfer`) : à son propre nom, paires débit/crédit entre ses comptes, coffres Revolut ;
//! 5. IA (`ai`) pour le reste : modèle local, abonnement Claude, ou Claude par le connecteur MCP (`web::mcp`).

use crate::{AppState, ai, merchant};
use anyhow::{Result, bail};
use futures::StreamExt;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};

/// Recalcule la clé marchand des opérations qui n'en ont pas encore.
pub fn backfill_merchants(conn: &Connection) -> Result<usize> {
    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT id, label FROM transactions WHERE merchant IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut stmt = conn.prepare("UPDATE transactions SET merchant = ?1 WHERE id = ?2")?;
    for (id, label) in &rows {
        stmt.execute(params![merchant::key(label), id])?;
    }
    Ok(rows.len())
}

#[derive(Default, Serialize, Debug)]
pub struct Stats {
    pub rule: usize,
    pub memory: usize,
    pub transfer: usize,
    pub remaining: usize,
}

const OPEN: &str = "(category_source IS NULL OR category_source = 'ai')";

/// Écart entre deux échéances d'un même achat (156,73 € puis 156,74 €), en centimes.
const INSTALMENT_ROUNDING: i64 = 2;
/// Exemples donnés à l'IA.
const EXAMPLES_MAX: usize = 40;

static SAVINGS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(to|from|vers|depuis)\s+.*(savings|investment|invest|vault|coffre|épargne|epargne|pocket|livret|portfolio|robo|crypto|bourse|stocks)").unwrap()
});
/// Poches et changes de devises Revolut : « To EUR », « Exchanged to EUR ».
static POCKET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(exchanged\s+)?(to|from)\s+(EUR|USD|GBP|CHF|PLN|SEK|NOK|DKK|CZK|HUF|RON|BGN|JPY|CAD|AUD|NZD|SGD|HKD|TRY|MAD)\b")
        .unwrap()
});

/// Étapes 2 à 4 (rapides, déterministes). Les résultats précédents de ces étapes sont recalculés
/// pour tenir compte des règles ou corrections ajoutées / supprimées.
pub fn apply_deterministic(conn: &mut Connection) -> Result<Stats> {
    let tx = conn.transaction()?;
    let mut st = Stats::default();
    tx.execute(
        "UPDATE transactions SET category_id = NULL, category_source = NULL, category_confidence = NULL
         WHERE category_source IN ('rule', 'memory', 'transfer')",
        [],
    )?;

    // --- Règles (motif le plus long d'abord : le plus spécifique gagne) ---
    let rules: Vec<(String, i64)> = tx
        .prepare("SELECT upper(pattern), category_id FROM rules ORDER BY length(pattern) DESC, id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if !rules.is_empty() {
        let open: Vec<(i64, String)> = tx
            .prepare(&format!(
                "SELECT id, upper(label || ' ' || COALESCE(counterparty, '') || ' ' || COALESCE(merchant, ''))
                 FROM transactions WHERE {OPEN}"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut upd = tx.prepare(
            "UPDATE transactions SET category_id = ?1, category_source = 'rule', category_confidence = 1 WHERE id = ?2",
        )?;
        for (id, text) in &open {
            if let Some((_, cat)) = rules.iter().find(|(p, _)| !p.is_empty() && text.contains(p.as_str())) {
                upd.execute(params![cat, id])?;
                st.rule += 1;
            }
        }
    }

    // --- Mémoire : catégorie majoritaire choisie à la main pour (marchand, sens) ---
    let memory: Vec<(String, bool, i64)> = tx
        .prepare(
            "SELECT merchant, debit, category_id FROM (
                SELECT merchant, amount_cents < 0 AS debit, category_id,
                       ROW_NUMBER() OVER (PARTITION BY merchant, amount_cents < 0 ORDER BY COUNT(*) DESC, MAX(day) DESC) AS rk
                FROM transactions
                WHERE category_source = 'user' AND category_id IS NOT NULL AND merchant IS NOT NULL
                GROUP BY merchant, amount_cents < 0, category_id
             ) WHERE rk = 1",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    {
        let mut upd = tx.prepare(&format!(
            "UPDATE transactions SET category_id = ?1, category_source = 'memory', category_confidence = 1
             WHERE merchant = ?2 AND (amount_cents < 0) = ?3 AND {OPEN}"
        ))?;
        for (m, debit, cat) in memory.iter().filter(|(m, ..)| !merchant::is_generic(m)) {
            st.memory += upd.execute(params![cat, m, debit])?;
        }

        // « PAYPAL *PAIEMENT » réunit des achats sans rapport : seules les échéances du même montant (arrondi compris)
        // suivent le choix manuel, le plus récent d'abord.
        let choices: Vec<(String, i64, i64)> = tx
            .prepare(
                "SELECT merchant, amount_cents, category_id FROM transactions
                 WHERE category_source = 'user' AND category_id IS NOT NULL AND merchant IS NOT NULL AND amount_cents <> 0
                 ORDER BY day DESC, id DESC",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut upd = tx.prepare(&format!(
            "UPDATE transactions SET category_id = ?1, category_source = 'memory', category_confidence = 1
             WHERE merchant = ?2 AND amount_cents BETWEEN ?3 - {INSTALMENT_ROUNDING} AND ?3 + {INSTALMENT_ROUNDING}
               AND (amount_cents < 0) = (?3 < 0) AND amount_cents <> 0 AND {OPEN}"
        ))?;
        for (m, amount, cat) in choices.iter().filter(|(m, ..)| merchant::is_generic(m)) {
            st.memory += upd.execute(params![cat, m, amount])?;
        }
    }

    // --- Virements internes et épargne ---
    let role = |r: &str| -> rusqlite::Result<Option<i64>> {
        tx.query_row("SELECT id FROM categories WHERE role = ?1", [r], |row| row.get(0)).optional()
    };
    let internal = role("internal")?;
    let savings = role("savings")?;

    if internal.is_some() || savings.is_some() {
        let holders: Vec<String> = tx
            .prepare("SELECT DISTINCT name FROM accounts WHERE name IS NOT NULL")?
            .query_map([], |r| r.get::<_, String>(0))?
            .filter_map(|n| n.ok().and_then(|n| merchant::holder_name(&n)))
            .flat_map(|n| merchant::holder_keys(&n))
            .collect();

        struct Open {
            id: i64,
            account: String,
            day: Option<String>,
            amount: i64,
            label: String,
            counterparty: Option<String>,
        }
        let open: Vec<Open> = tx
            .prepare(&format!(
                "SELECT id, account_hash, day, amount_cents, label, counterparty FROM transactions
                 WHERE {OPEN} AND amount_cents <> 0"
            ))?
            .query_map([], |r| {
                Ok(Open {
                    id: r.get(0)?,
                    account: r.get(1)?,
                    day: r.get(2)?,
                    amount: r.get(3)?,
                    label: r.get(4)?,
                    counterparty: r.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        let mut assigned: HashMap<i64, i64> = HashMap::new();
        for o in &open {
            let text = format!("{} {}", o.label, o.counterparty.as_deref().unwrap_or(""));
            if let Some(s) = savings.filter(|_| SAVINGS.is_match(o.label.trim())) {
                assigned.insert(o.id, s);
            } else if let Some(i) = internal {
                let squashed = merchant::squash(&text);
                if POCKET.is_match(o.label.trim()) || holders.iter().any(|h| squashed.contains(h.as_str())) {
                    assigned.insert(o.id, i);
                }
            }
        }

        // Paires : même montant, sens opposé, comptes différents, à 4 jours près.
        if let Some(i) = internal {
            let mut used: std::collections::HashSet<i64> = assigned.keys().copied().collect();
            for a in open.iter().filter(|o| o.amount < 0) {
                if used.contains(&a.id) {
                    continue;
                }
                let Some(da) = a.day.as_deref().and_then(parse_day) else { continue };
                let partner = open.iter().find(|b| {
                    b.amount == -a.amount
                        && b.account != a.account
                        && !used.contains(&b.id)
                        && b.day.as_deref().and_then(parse_day).is_some_and(|db| (db - da).num_days().abs() <= 4)
                });
                if let Some(b) = partner {
                    used.insert(a.id);
                    used.insert(b.id);
                    assigned.insert(a.id, i);
                    assigned.insert(b.id, i);
                }
            }
        }

        let mut upd = tx.prepare(
            "UPDATE transactions SET category_id = ?1, category_source = 'transfer', category_confidence = 1 WHERE id = ?2",
        )?;
        for (id, cat) in &assigned {
            upd.execute(params![cat, id])?;
        }
        st.transfer = assigned.len();
    }

    st.remaining = tx.query_row(
        "SELECT COUNT(*) FROM transactions WHERE category_id IS NULL AND amount_cents <> 0",
        [],
        |r| r.get::<_, i64>(0),
    )? as usize;
    tx.commit()?;
    Ok(st)
}

fn parse_day(s: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

// ---------------------------------------------------------------------------
// IA
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Serialize)]
pub struct AiProgress {
    pub running: bool,
    /// Marchands traités (classés ou non).
    pub done: usize,
    pub total: usize,
    pub classified: usize,
    /// Opérations concernées par les marchands classés.
    pub transactions: usize,
    pub batches_total: usize,
    pub batches_done: usize,
    pub failures: usize,
    pub model: Option<String>,
    pub message: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// Derniers classements, le plus récent d'abord.
    pub recent: Vec<AiDecision>,
}

#[derive(Clone, Serialize)]
pub struct AiDecision {
    pub merchant: String,
    pub debit: bool,
    pub category_id: i64,
    pub confidence: f64,
    pub count: usize,
}

const RECENT_MAX: usize = 8;

/// Lance la classification IA en tâche de fond (sauf si déjà en cours).
pub fn spawn_ai(state: Arc<AppState>, reclassify: bool) {
    if state.ai.is_none() || state.classifying.swap(true, Ordering::SeqCst) {
        return;
    }
    state.ai_cancel.store(false, Ordering::SeqCst);
    tokio::spawn(async move {
        *state.ai_progress.lock().unwrap() = AiProgress {
            running: true,
            started_at: Some(crate::db::now()),
            ..Default::default()
        };
        let result = run_ai(&state, reclassify).await;
        let mut p = state.ai_progress.lock().unwrap();
        p.running = false;
        p.finished_at = Some(crate::db::now());
        p.message = Some(match result {
            Ok(msg) => msg,
            Err(e) => format!("Échec de la classification IA : {e:#}"),
        });
        tracing::info!("{}", p.message.as_deref().unwrap_or(""));
        drop(p);
        state.classifying.store(false, Ordering::SeqCst);
    });
}

/// Un marchand et toutes ses opérations de même sens encore sans catégorie.
pub struct Group {
    pub merchant: String,
    pub debit: bool,
    pub count: usize,
    pub label: String,
    pub counterparty: Option<String>,
    pub avg_cents: f64,
    pub code: Option<String>,
    pub last_day: Option<String>,
}

/// Marchands à classer, les plus fréquents d'abord.
pub fn pending(conn: &Connection) -> Result<Vec<Group>> {
    Ok(conn
        .prepare(
            "SELECT merchant, amount_cents < 0, COUNT(*), MAX(label), MAX(counterparty), AVG(amount_cents),
                    MAX(json_extract(raw, '$.bank_transaction_code.code')), MAX(day)
             FROM transactions
             WHERE category_id IS NULL AND amount_cents <> 0 AND merchant IS NOT NULL
             GROUP BY merchant, amount_cents < 0
             ORDER BY COUNT(*) DESC, merchant",
        )?
        .query_map([], |r| {
            Ok(Group {
                merchant: r.get(0)?,
                debit: r.get(1)?,
                count: r.get::<_, i64>(2)? as usize,
                label: r.get(3)?,
                counterparty: r.get(4)?,
                avg_cents: r.get(5)?,
                code: r.get(6)?,
                last_day: r.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Classe un marchand comme le ferait l'IA : les choix manuels, règles et virements détectés ne bougent pas,
/// un classement précédent de l'IA est remplacé. Renvoie le nombre d'opérations modifiées.
pub fn assign_merchant(conn: &Connection, merchant: &str, debit: bool, category: i64, confidence: f64) -> Result<usize> {
    Ok(conn.execute(
        &format!(
            "UPDATE transactions SET category_id = ?1, category_source = 'ai', category_confidence = ?2
             WHERE merchant = ?3 AND (amount_cents < 0) = ?4 AND amount_cents <> 0 AND {OPEN}"
        ),
        params![category, confidence, merchant, debit],
    )?)
}

/// Pareil pour une seule opération. `false` si elle est déjà classée par une étape prioritaire (ou inconnue).
pub fn assign_transaction(conn: &Connection, id: i64, category: i64, confidence: f64) -> Result<bool> {
    Ok(conn.execute(
        &format!("UPDATE transactions SET category_id = ?1, category_source = 'ai', category_confidence = ?2 WHERE id = ?3 AND {OPEN}"),
        params![category, confidence, id],
    )? > 0)
}

struct Cat {
    id: i64,
    name: String,
    kind: String,
    description: String,
}

async fn run_ai(state: &AppState, reclassify: bool) -> Result<String> {
    let Some(client) = state.ai.as_ref() else { bail!("IA désactivée") };
    let model = &client.backend().await?;

    let (cats, examples, groups) = {
        let conn = state.db.lock().unwrap();
        if reclassify {
            conn.execute(
                "UPDATE transactions SET category_id = NULL, category_source = NULL, category_confidence = NULL
                 WHERE category_source = 'ai'",
                [],
            )?;
        }
        let cats: Vec<Cat> = conn
            .prepare(
                "SELECT c.id, c.name, c.kind, CASE WHEN p.id IS NULL THEN '' ELSE 'sous-catégorie de « ' || p.name || ' », ' END || c.description
                 FROM categories c LEFT JOIN categories p ON p.id = c.parent_id ORDER BY c.position, c.id",
            )?
            .query_map([], |r| Ok(Cat { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, description: r.get(3)? }))?
            .collect::<Result<_, _>>()?;
        let examples: Vec<(String, String)> = conn
            .prepare(
                "SELECT t.merchant, c.name FROM transactions t JOIN categories c ON c.id = t.category_id
                 WHERE t.category_source IN ('user', 'rule') AND t.merchant IS NOT NULL
                 GROUP BY t.merchant ORDER BY MAX(t.day) DESC",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            // « PAYPAL *PAIEMENT → Véhicule » ferait classer là tous les achats PayPal.
            .filter(|e: &rusqlite::Result<(String, String)>| !e.as_ref().is_ok_and(|(m, _)| merchant::is_generic(m)))
            .take(EXAMPLES_MAX)
            .collect::<Result<_, _>>()?;
        let groups = pending(&conn)?;
        (cats, examples, groups)
    };
    if groups.is_empty() {
        return Ok("Rien à classer : toutes les opérations ont une catégorie".into());
    }

    let batches: Vec<(bool, Vec<&Group>)> = [true, false]
        .into_iter()
        .flat_map(|debit| {
            let g: Vec<&Group> = groups.iter().filter(|g| g.debit == debit).collect();
            g.chunks(model.batch_size()).map(|c| (debit, c.to_vec())).collect::<Vec<_>>()
        })
        .collect();
    {
        let mut p = state.ai_progress.lock().unwrap();
        p.total = groups.len();
        p.batches_total = batches.len();
        p.model = Some(model.model());
        p.message = Some(format!("{} marchands à classer avec {}", groups.len(), model.model()));
    }

    // Préparation des requêtes (prompt par lot), puis envoi avec `concurrency` lots en vol.
    let prepared: Vec<Prepared> = batches
        .into_iter()
        .map(|(debit, batch)| {
            let allowed: Vec<&Cat> = cats
                .iter()
                .filter(|c| c.kind == "transfer" || c.kind == if debit { "expense" } else { "income" })
                .collect();
            let items = batch
                .iter()
                .enumerate()
                .map(|(i, g)| ai::Item {
                    i,
                    libelle: g.label.clone(),
                    contrepartie: g.counterparty.clone().filter(|c| !g.label.to_uppercase().contains(&c.to_uppercase())),
                    montant: (g.avg_cents / 100.0 * 100.0).round() / 100.0,
                    kind: g.code.clone(),
                    nb: g.count,
                })
                .collect();
            Prepared { debit, batch, allowed, items }
        })
        .collect();

    let mut queue = prepared.iter().enumerate();
    let mut in_flight = futures::stream::FuturesUnordered::new();
    for (i, p) in queue.by_ref().take(model.concurrency()) {
        in_flight.push(classify_batch(state, model, &examples, p, i));
    }
    let mut cancelled = false;
    let mut last_error = None;
    loop {
        // Vérifie la demande d'arrêt toutes les 500 ms sans attendre la fin d'un lot
        // (`FuturesUnordered::next` peut être abandonné sans perte).
        let next = tokio::select! {
            r = in_flight.next() => r,
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {
                if state.ai_cancel.load(Ordering::SeqCst) {
                    cancelled = true;
                    break;
                }
                continue;
            }
        };
        let Some((idx, reported, result)) = next else { break };
        if let Some((i, q)) = queue.next() {
            in_flight.push(classify_batch(state, model, &examples, q, i));
        }
        let p = &prepared[idx];
        let mut prog = state.ai_progress.lock().unwrap();
        // Les marchands sans réponse comptent comme traités (restent « non classés »).
        prog.done += p.batch.len().saturating_sub(reported);
        prog.batches_done += 1;
        if let Err(e) = result {
            prog.failures += 1;
            tracing::warn!("lot IA en échec : {e:#}");
            last_error = Some(format!("{e:#}"));
        }
    }
    // Abandon des requêtes encore en vol : la connexion est fermée, le serveur les annule.
    drop(in_flight);
    let (classified, failures) = {
        let prog = state.ai_progress.lock().unwrap();
        (prog.classified, prog.failures)
    };
    if cancelled {
        return Ok(format!("Classification arrêtée : {classified} marchand(s) classé(s) sur {}", groups.len()));
    }

    let mut msg = format!("IA : {classified} marchand(s) classé(s) sur {}", groups.len());
    if let Some(e) = last_error {
        msg += &format!(" ({failures} lot(s) en échec : {e})");
    }
    Ok(msg)
}

struct Prepared<'a> {
    debit: bool,
    batch: Vec<&'a Group>,
    allowed: Vec<&'a Cat>,
    items: Vec<ai::Item>,
}

async fn classify_batch(
    state: &AppState,
    model: &ai::Backend<'_>,
    examples: &[(String, String)],
    p: &Prepared<'_>,
    idx: usize,
) -> (usize, usize, Result<()>) {
    let choices: Vec<ai::Choice> =
        p.allowed.iter().map(|c| ai::Choice { name: &c.name, description: &c.description }).collect();
    let direction = if p.debit { "débits : argent qui sort" } else { "crédits : argent qui entre" };
    let started = std::time::Instant::now();
    let reported = std::sync::atomic::AtomicUsize::new(0);
    let apply = |a: &ai::Answer| {
        if let Err(e) = apply_answer(state, p, a) {
            tracing::warn!("réponse IA non appliquée : {e:#}");
        }
        reported.fetch_add(1, Ordering::SeqCst);
    };
    let r = model.classify(&choices, examples, &p.items, direction, &apply).await;
    tracing::info!("lot IA de {} marchands en {:.1}s", p.batch.len(), started.elapsed().as_secs_f32());
    (idx, reported.load(Ordering::SeqCst), r)
}

/// Enregistre une réponse du modèle et met à jour l'avancement visible dans l'interface.
fn apply_answer(state: &AppState, p: &Prepared<'_>, a: &ai::Answer) -> Result<()> {
    let group = p.batch.get(a.i);
    let cat = p.allowed.iter().find(|c| c.name.eq_ignore_ascii_case(a.categorie.trim()));
    // Certains modèles répondent sur 100 malgré la consigne.
    let conf = a.confiance.map(|c| if c > 1.0 { c / 100.0 } else { c }).unwrap_or(0.5).clamp(0.0, 1.0);
    let updated = match (group, cat) {
        (Some(g), Some(c)) => state.db.lock().unwrap().execute(
            "UPDATE transactions SET category_id = ?1, category_source = 'ai', category_confidence = ?2
             WHERE merchant = ?3 AND (amount_cents < 0) = ?4 AND category_id IS NULL",
            params![c.id, conf, g.merchant, g.debit],
        )?,
        _ => 0,
    };
    let mut prog = state.ai_progress.lock().unwrap();
    prog.done += 1;
    if let (Some(g), Some(c), true) = (group, cat, updated > 0) {
        prog.classified += 1;
        prog.transactions += updated;
        prog.recent.insert(
            0,
            AiDecision { merchant: g.merchant.clone(), debit: g.debit, category_id: c.id, confidence: conf, count: updated },
        );
        prog.recent.truncate(RECENT_MAX);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(conn: &Connection, id: i64, label: &str, amount: i64, user_category: Option<i64>) {
        conn.execute(
            "INSERT INTO transactions (id, account_hash, fingerprint, status, booking_date, amount_cents, currency, label, raw, first_seen, category_id, category_source)
             VALUES (?1, 'test', ?1, 'BOOK', '2026-12-01', ?2, 'EUR', ?3, '{}', '2026-12-01', ?4, IIF(?4 IS NULL, NULL, 'user'))",
            params![id, amount, label, user_category],
        )
        .unwrap();
    }

    /// Un choix manuel sur un libellé PayPal générique ne vaut que pour les échéances du même achat.
    #[test]
    fn memory_of_generic_merchants() {
        let mut conn = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        conn.execute("INSERT INTO accounts (hash, aspsp_name, currency, raw) VALUES ('test', 'Test', 'EUR', '{}')", []).unwrap();
        let cat: i64 = conn.query_row("SELECT id FROM categories WHERE kind = 'expense' ORDER BY id LIMIT 1", [], |r| r.get(0)).unwrap();
        add(&conn, 1, "Paypal *paiement 4x", -15673, Some(cat));
        add(&conn, 2, "Paypal *paiement 4x", -15674, None);
        add(&conn, 3, "Paypal *paiement 4x", -2812, None);
        add(&conn, 4, "Paypal *paiement 4x", 15673, None);
        add(&conn, 5, "Paypal *ovh", -2039, Some(cat));
        add(&conn, 6, "Paypal *ovh", -622, None);
        backfill_merchants(&conn).unwrap();
        assert_eq!(apply_deterministic(&mut conn).unwrap().memory, 2);
        let mut remembered = conn.prepare("SELECT id FROM transactions WHERE category_source = 'memory' ORDER BY id").unwrap();
        let ids: Vec<i64> = remembered.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(ids, [2, 6]);
    }
}
