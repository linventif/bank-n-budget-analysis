"""Télécharge et déballe une image de Docker Hub sans Docker : pull-image.py <dépôt> <tag> <dossier vide>.

Chaque couche est vérifiée par son empreinte avant d'être extraite.
"""

import hashlib
import json
import os
import subprocess
import sys
import urllib.request

ACCEPT = ", ".join(
    [
        "application/vnd.oci.image.index.v1+json",
        "application/vnd.docker.distribution.manifest.list.v2+json",
        "application/vnd.oci.image.manifest.v1+json",
        "application/vnd.docker.distribution.manifest.v2+json",
    ]
)

repo, tag, out = sys.argv[1:4]
auth = f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repo}:pull"
token = json.load(urllib.request.urlopen(auth))["token"]


def get(path, accept="*/*"):
    headers = {"Authorization": f"Bearer {token}", "Accept": accept}
    return urllib.request.urlopen(urllib.request.Request(f"https://registry-1.docker.io/v2/{repo}/{path}", headers=headers))


manifest = json.load(get(f"manifests/{tag}", ACCEPT))
if "manifests" in manifest:
    platform = {"architecture": "amd64", "os": "linux"}
    digest = next(m["digest"] for m in manifest["manifests"] if platform.items() <= m["platform"].items())
    manifest = json.load(get(f"manifests/{digest}", ACCEPT))

archive = os.path.join(out, ".layer.tar.gz")
for i, layer in enumerate(manifest["layers"], 1):
    print(f"couche {i}/{len(manifest['layers'])} ({layer['size'] >> 20} Mo)", flush=True)
    digest = hashlib.sha256()
    with get(f"blobs/{layer['digest']}") as r, open(archive, "wb") as f:
        while chunk := r.read(1 << 20):
            digest.update(chunk)
            f.write(chunk)
    if f"sha256:{digest.hexdigest()}" != layer["digest"]:
        sys.exit(f"empreinte incorrecte : {layer['digest']}")
    # Pas de fichiers de suppression (« whiteouts ») : une image de compilation n'a rien à y perdre.
    subprocess.run(["tar", "-xzf", archive, "-C", out, "--no-same-owner", "--exclude=.wh.*"], check=True)
os.remove(archive)
