#!/usr/bin/env bash
# Compile bks sur cette machine et prépare build/release.tar.gz, que Terraform envoie dans le conteneur
# (release_file dans infra/proxmox/terraform.tfvars). Ni GitHub, ni Docker, ni Rust installé ici.
#
# Rust tourne dans l'image officielle du Dockerfile, déballée dans ~/.cache/bks-build (~1,6 Go au premier
# lancement) et isolée par bubblewrap : le binaire a ainsi la même libc que l'image finale.
# Prérequis : bwrap, python3, node (npx).
set -euo pipefail
cd "$(dirname "$0")/.."

CACHE="${BKS_BUILD_CACHE:-$HOME/.cache/bks-build}"
RUST_IMAGE="$(sed -n 's/^FROM rust:\([^ ]*\) AS server$/\1/p' Dockerfile)"
PNPM="$(sed -n 's/^RUN npm install -g \(pnpm@.*\)$/\1/p' Dockerfile)"
[[ -n "$RUST_IMAGE" && -n "$PNPM" ]] || { echo "Dockerfile : versions de Rust ou de pnpm introuvables" >&2; exit 1; }
ROOTFS="$CACHE/rust-$RUST_IMAGE"

if [[ ! -d "$ROOTFS" ]]; then
  echo "== Image rust:$RUST_IMAGE (une seule fois)"
  rm -rf "$ROOTFS.partial" && mkdir -p "$ROOTFS.partial"
  python3 -I scripts/pull-image.py library/rust "$RUST_IMAGE" "$ROOTFS.partial"
  mv "$ROOTFS.partial" "$ROOTFS"
fi
mkdir -p "$CACHE/cargo" "$CACHE/target" build

# Dépôt en lecture seule. Seuls les caches de compilation sont accessibles en écriture.
rust() {
  bwrap --ro-bind "$ROOTFS" / --dev /dev --proc /proc --tmpfs /tmp --tmpfs /mnt \
    --dir /mnt/src --dir /mnt/cargo --dir /mnt/target \
    --ro-bind Cargo.toml /mnt/src/Cargo.toml --ro-bind Cargo.lock /mnt/src/Cargo.lock --ro-bind src /mnt/src/src \
    --bind "$CACHE/cargo" /mnt/cargo --bind "$CACHE/target" /mnt/target \
    --ro-bind /etc/resolv.conf /etc/resolv.conf --chdir /mnt/src --unshare-user --unshare-pid --die-with-parent \
    --clearenv --setenv HOME /tmp --setenv PATH /usr/local/cargo/bin:/usr/bin:/bin --setenv RUSTUP_HOME /usr/local/rustup \
    --setenv CARGO_HOME /mnt/cargo --setenv CARGO_TARGET_DIR /mnt/target "$@"
}

# Tout en même temps : chaque étape a son propre dossier de sortie. Journaux gardés dans build/.
echo "== Tests, compilation du serveur et frontend (journaux : build/*.log)"
frontend() { cd web && npx --yes "$PNPM" install --frozen-lockfile && npx --yes "$PNPM" build; }
declare -A jobs
rust cargo test --locked >build/tests.log 2>&1 & jobs[tests]=$!
rust cargo build --release --locked >build/serveur.log 2>&1 & jobs[serveur]=$!
(frontend) >build/frontend.log 2>&1 & jobs[frontend]=$!
failed=0
for job in "${!jobs[@]}"; do
  if wait "${jobs[$job]}"; then
    echo "   $job : ok"
  else
    failed=1
    echo "   $job : ÉCHEC" >&2
    tail -n 40 "build/$job.log" >&2
  fi
done
[[ "$failed" == 0 ]] || exit 1

# Même arborescence que les étapes « server » et « web » du Dockerfile, qu'elle remplace (voir bksctl).
# Dates et propriétaires fixes : sans changement de code, l'archive est identique et rien n'est redéployé.
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
install -D -m 0755 "$CACHE/target/release/bks" "$stage/server/src/target/release/bks"
mkdir -p "$stage/web/web"
cp -r web/dist "$stage/web/web/dist"
cp Dockerfile "$stage/Dockerfile"
chmod -R u=rwX,go=rX "$stage"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -C "$stage" -cf - . | gzip -n >build/release.tar.gz.partial
mv build/release.tar.gz.partial build/release.tar.gz
echo "== build/release.tar.gz : $(du -h build/release.tar.gz | cut -f1), $(sha256sum build/release.tar.gz | cut -c1-12)"
