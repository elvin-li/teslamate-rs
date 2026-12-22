#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 JSON SBOM from Cargo.lock and web/package-lock.json.

Uses Python 3.11+ standard library only (zero external dependencies).
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import json
import pathlib
import tomllib
import uuid
from urllib.parse import quote

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent


def npm_integrity_to_hash(integrity: str) -> dict[str, str] | None:
    if not integrity or "-" not in integrity:
        return None
    algo, b64val = integrity.split("-", 1)
    alg_map = {
        "sha512": "SHA-512",
        "sha384": "SHA-384",
        "sha256": "SHA-256",
        "sha1": "SHA-1",
    }
    cdx_alg = alg_map.get(algo.lower())
    if not cdx_alg:
        return None
    try:
        digest_hex = base64.b64decode(b64val).hex()
    except Exception:
        return None
    return {"alg": cdx_alg, "content": digest_hex}


def load_cargo_components(lock_path: pathlib.Path) -> list[dict]:
    data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    out: list[dict] = []
    for pkg in data.get("package", []):
        name = pkg.get("name", "")
        version = pkg.get("version", "")
        if not name or not version:
            continue
        purl = f"pkg:cargo/{quote(name, safe='@-._')}@{quote(version, safe='+-._')}"
        comp: dict = {
            "type": "library",
            "name": name,
            "version": version,
            "purl": purl,
        }
        checksum = pkg.get("checksum")
        if checksum:
            comp["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        source = pkg.get("source")
        if source:
            comp["properties"] = [{"name": "cargo:source", "value": source}]
        out.append(comp)
    return out


def load_npm_components(lock_path: pathlib.Path) -> list[dict]:
    data = json.loads(lock_path.read_text(encoding="utf-8"))
    packages = data.get("packages", {})
    out: list[dict] = []
    for key, meta in packages.items():
        if not key or not key.startswith("node_modules/"):
            continue
        # Extract package name after the last node_modules/ segment for nested deps.
        name = key.split("node_modules/")[-1]
        version = meta.get("version", "")
        if not name or not version:
            continue
        if name.startswith("@"):
            scope, pkg_name = name.split("/", 1)
            purl = f"pkg:npm/{quote(scope, safe='@')}//{quote(pkg_name, safe='-._')}@{quote(version, safe='+-._')}"
            purl = purl.replace("//", "/")
        else:
            purl = f"pkg:npm/{quote(name, safe='-._')}@{quote(version, safe='+-._')}"
        comp: dict = {
            "type": "library",
            "name": name,
            "version": version,
            "purl": purl,
        }
        h = npm_integrity_to_hash(meta.get("integrity", ""))
        if h:
            comp["hashes"] = [h]
        if meta.get("dev"):
            comp["scope"] = "optional"
        out.append(comp)
    return out


def read_workspace_license() -> dict[str, str]:
    cargo_toml = REPO_ROOT / "Cargo.toml"
    if not cargo_toml.is_file():
        return {"id": "AGPL-3.0-or-later"}
    data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
    lic = data.get("workspace", {}).get("package", {}).get("license", "AGPL-3.0-or-later")
    if lic.startswith("LicenseRef-"):
        return {"name": lic}
    return {"id": lic}


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate CycloneDX 1.5 JSON SBOM")
    parser.add_argument("--version", default="0.9.1", help="Application version string")
    parser.add_argument("--output", required=True, help="Output JSON file path")
    args = parser.parse_args()

    components: list[dict] = []
    cargo_lock = REPO_ROOT / "Cargo.lock"
    npm_lock = REPO_ROOT / "web/package-lock.json"

    if cargo_lock.is_file():
        components.extend(load_cargo_components(cargo_lock))
    if npm_lock.is_file():
        components.extend(load_npm_components(npm_lock))

    # Deduplicate by purl while sorting deterministically.
    dedup: dict[str, dict] = {}
    for comp in components:
        dedup[comp["purl"]] = comp
    sorted_components = [dedup[k] for k in sorted(dedup)]

    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid4()}",
        "version": 1,
        "metadata": {
            "timestamp": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "tools": [
                {
                    "vendor": "teslamate-rs",
                    "name": "scripts/generate-sbom.py",
                    "version": "1.0.0",
                }
            ],
            "component": {
                "type": "application",
                "name": "teslamate-rs",
                "version": args.version,
                "licenses": [{"license": read_workspace_license()}],
            },
        },
        "components": sorted_components,
    }

    out_path = pathlib.Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(sbom, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote CycloneDX 1.5 SBOM with {len(sorted_components)} components to {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
