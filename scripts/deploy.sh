#!/usr/bin/env bash
# Compile puis déploie directement sur Proxmox, sans GitHub. Terraform montre son plan et attend « yes ».
# Options supplémentaires transmises à `terraform apply`. Prérequis : docs/deployment/proxmox.md.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! timeout 20 ssh -n -o BatchMode=yes -o ConnectTimeout=10 -p 2222 root@127.0.0.1 true; then
  echo "Nœud injoignable : lancer le tunnel SSH (docs/deployment/proxmox.md, Prérequis)." >&2
  exit 1
fi
./scripts/build.sh
# Celui de l'environnement appartient à un autre projet : seul terraform.tfvars fait foi.
unset TF_VAR_cloudflare_tunnel_token
cd infra/proxmox
exec terraform apply "$@"
