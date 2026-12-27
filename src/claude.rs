//! Classement avec l'abonnement Claude du propriétaire, via le programme officiel `claude` (Claude Code).
//!
//! bks ne lit, ne stocke ni ne transmet aucun identifiant : la connexion se fait dans `claude auth login`,
//! et c'est `claude` qui parle à Anthropic. Chaque appel est isolé : aucun outil, aucun réglage, extension
//! ou serveur MCP de l'utilisateur, aucune session conservée. Un libellé piégé ne peut donc rien déclencher,
//! seulement fausser son propre classement.

use crate::ai::Health;
use crate::config::Claude as Config;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const TIMEOUT: Duration = Duration::from_secs(300);
/// `claude auth status` lance un processus : l'interface, elle, demande l'état toutes les quelques secondes.
const STATUS_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    Ready,
    LoggedOut,
    Missing,
}

pub struct Cli {
    cfg: Config,
    status: tokio::sync::Mutex<Option<(Instant, Status)>>,
}

impl Cli {
    pub fn new(cfg: Config) -> Self {
        Self { cfg, status: tokio::sync::Mutex::new(None) }
    }

    pub fn label(&self) -> String {
        format!("Claude ({})", self.cfg.model)
    }

    pub fn batch_size(&self) -> usize {
        self.cfg.batch_size.clamp(1, 100)
    }

    pub fn concurrency(&self) -> usize {
        self.cfg.concurrency.clamp(1, 4)
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.cfg.command);
        c.current_dir(std::env::temp_dir())
            // L'abonnement, jamais une clé d'API facturée à l'usage qui traînerait dans l'environnement.
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("ANTHROPIC_AUTH_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    async fn status(&self) -> Status {
        let mut cached = self.status.lock().await;
        if let Some((at, s)) = *cached
            && at.elapsed() < STATUS_TTL
        {
            return s;
        }
        let run = tokio::time::timeout(Duration::from_secs(10), self.command().args(["auth", "status"]).output()).await;
        let status = match run {
            Ok(Ok(out)) => parse_status(&out.stdout),
            _ => Status::Missing,
        };
        *cached = Some((Instant::now(), status));
        status
    }

    pub async fn health(&self) -> Health {
        let status = self.status().await;
        let command = self.cfg.command.display().to_string();
        Health {
            provider: "claude",
            reachable: status != Status::Missing,
            model_installed: status == Status::Ready,
            model: self.label(),
            models: vec![],
            hint: match status {
                Status::Ready => None,
                Status::LoggedOut => Some(format!("Claude n'est pas connecté : lance « {command} auth login » sur la machine de bks")),
                Status::Missing => Some(format!("Claude Code est introuvable ({command}) : installe-le sur la machine de bks")),
            },
            url: command,
        }
    }

    /// Pose une question et renvoie la réponse conforme au schéma.
    pub async fn ask(&self, system: &str, prompt: &str, schema: &Value) -> Result<Value> {
        let mut child = self
            .command()
            .args(["--print", "--output-format", "json", "--json-schema", &schema.to_string()])
            .args(["--system-prompt", system, "--model", &self.cfg.model, "--effort", &self.cfg.effort])
            .args(["--tools", "", "--restricted", "--safe-mode", "--strict-mcp-config", "--disable-slash-commands"])
            .args(["--permission-prompts", "none", "--no-session-persistence"])
            .stdin(Stdio::piped())
            .spawn()
            .with_context(|| format!("lancement de {}", self.cfg.command.display()))?;
        let mut stdin = child.stdin.take().context("entrée de claude indisponible")?;
        let run = async {
            // Un `claude` qui s'arrête avant d'avoir tout lu l'explique sur sa sortie.
            let _ = stdin.write_all(prompt.as_bytes()).await;
            drop(stdin);
            child.wait_with_output().await
        };
        let out = tokio::time::timeout(TIMEOUT, run).await.context("Claude n'a pas répondu à temps")??;
        let answer = parse_answer(&out.stdout, &out.stderr);
        if answer.is_err() {
            // Déconnexion possible : l'état affiché sera revérifié.
            *self.status.lock().await = None;
        }
        answer
    }
}

fn parse_status(stdout: &[u8]) -> Status {
    let v: Value = serde_json::from_slice(stdout).unwrap_or(Value::Null);
    if v["loggedIn"] == true { Status::Ready } else { Status::LoggedOut }
}

fn parse_answer(stdout: &[u8], stderr: &[u8]) -> Result<Value> {
    let short = |b: &[u8]| String::from_utf8_lossy(b).trim().chars().take(300).collect::<String>();
    let Ok(mut v) = serde_json::from_slice::<Value>(stdout) else {
        let detail = [short(stderr), short(stdout)].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| "aucune sortie".into());
        bail!("Claude : {detail}");
    };
    // `is_error` d'abord : une limite d'usage atteinte ou une connexion expirée arrive ici, dans `result`.
    if v["is_error"] != false {
        bail!("Claude : {}", short(v["result"].as_str().unwrap_or("erreur inconnue").as_bytes()));
    }
    match v["structured_output"].take() {
        Value::Null => bail!("Claude n'a pas renvoyé de classement"),
        out => Ok(out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etat_de_connexion() {
        assert_eq!(parse_status(br#"{"loggedIn": true, "authMethod": "claude.ai"}"#), Status::Ready);
        assert_eq!(parse_status(br#"{"loggedIn": false}"#), Status::LoggedOut);
        assert_eq!(parse_status(b"Not logged in"), Status::LoggedOut);
    }

    #[test]
    fn reponse_structuree_ou_erreur_lisible() {
        let ok = br#"{"is_error":false,"result":"...","structured_output":{"resultats":[]}}"#;
        assert_eq!(parse_answer(ok, b"").unwrap(), serde_json::json!({ "resultats": [] }));
        let limit = br#"{"subtype":"success","is_error":true,"result":"You've hit your session limit"}"#;
        assert!(parse_answer(limit, b"").unwrap_err().to_string().contains("session limit"));
        assert!(parse_answer(br#"{"is_error":false,"result":"non"}"#, b"").is_err());
        assert!(parse_answer(b"", b"unknown option").unwrap_err().to_string().contains("unknown option"));
    }

    /// Un faux `claude` : vérifie le lancement réel (arguments, entrée standard, sortie, état).
    #[cfg(unix)]
    #[tokio::test]
    async fn lance_le_programme() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("bks-faux-claude-{}", uuid::Uuid::new_v4()));
        std::fs::write(
            &path,
            "#!/bin/sh\nif [ \"$1\" = auth ]; then echo '{\"loggedIn\": true}'; exit; fi\n\
             printf '{\"is_error\":false,\"structured_output\":{\"lu\":\"%s\",\"cle\":\"%s\"}}' \"$(cat)\" \"$ANTHROPIC_API_KEY\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let cli = Cli::new(Config { command: path.clone(), ..Default::default() });
        let health = cli.health().await;
        let answer = cli.ask("système", "bonjour", &serde_json::json!({})).await;
        std::fs::remove_file(&path).unwrap();
        assert!(health.ready() && health.hint.is_none());
        assert_eq!(answer.unwrap(), serde_json::json!({ "lu": "bonjour", "cle": "" }));

        let missing = Cli::new(Config { command: "/inexistant/claude".into(), ..Default::default() }).health().await;
        assert!(!missing.reachable && missing.hint.unwrap().contains("introuvable"));
    }
}
