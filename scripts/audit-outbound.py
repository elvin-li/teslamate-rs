#!/usr/bin/env python3
"""Audit all outbound URL literals across crates/ and web/ against a strict allowlist.

Also verifies web/index.html contains zero inline <script> blocks so strict
CSP (`script-src 'self'`) stays intact. Exits 0 on pass, 1 on any violation.
"""

from __future__ import annotations

import pathlib
import re
import sys
from collections import defaultdict
from html.parser import HTMLParser
from urllib.parse import urlsplit

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
SCAN_DIRS = ("crates", "web/src", "web/public")
SCAN_FILES = ("web/index.html",)
SCAN_EXTS = {".rs", ".ts", ".tsx", ".js", ".mjs", ".html", ".svg", ".webmanifest"}

# Strict allowlist: exact host -> optional tuple of allowed path prefixes.
EXACT_HOST_ALLOWLIST: dict[str, tuple[str, ...] | None] = {
    # Tesla official endpoints (Global & China)
    "auth.tesla.com": None,
    "auth.tesla.cn": None,
    "owner-api.teslamotors.com": None,
    "owner-api.vn.cloud.tesla.cn": None,
    "streaming.vn.teslamotors.com": None,
    "streaming.vn.cloud.tesla.cn": None,
    # Optional data enrichment (nominatim geocoder, SRTM tiles, weather grid, dashboard sync)
    "nominatim.openstreetmap.org": None,
    "s3.amazonaws.com": ("/elevation-tiles-prod/skadi",),
    "api.open-meteo.com": None,
    "archive-api.open-meteo.com": None,
    "api.github.com": ("/repos/teslamate-org/teslamate/contents/grafana/dashboards",),
    # User-configured cloud backup destinations (never contacted unless configured)
    "oauth2.googleapis.com": None,
    "www.googleapis.com": None,
    "storage.googleapis.com": None,
    # Browser map tiles & CSP directives
    "tile.openstreetmap.org": None,
    "*.tile.openstreetmap.org": None,
    "www.openstreetmap.org": None,
    "webrd01.is.autonavi.com": None,
    "webrd02.is.autonavi.com": None,
    "webrd03.is.autonavi.com": None,
    "webrd04.is.autonavi.com": None,
    # Reference documentation links & XML namespaces (never fetched at runtime)
    "docs.teslamate.org": None,
    "www.notateslaapp.com": None,
    "www.w3.org": None,
    "www.topografix.com": None,
    "github.com": ("/elvin-li/teslamate-rs/gpx/1",),
}

# Parameterized format-string hosts created inside source templates.
TEMPLATE_HOST_PATTERNS: tuple[re.Pattern[str], ...] = (
    re.compile(r"^s3\.\{\}\.amazonaws\.com$"),
    re.compile(r"^webrd0\{s\}\.is\.autonavi\.com$"),
)

# Hosts permitted ONLY inside tests, placeholder= UI attributes, or localhost fallbacks.
TEST_OR_LOCAL_HOSTS = {
    "localhost",
    "127.0.0.1",
    "169.254.169.254",
    "192.168.1.10",
    "{addr}",
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    "teslamate.example.com",
    "<account>.r2.cloudflarestorage.com",
    "nas.example.com",
}

URL_RE = re.compile(r"""(?:https?|wss?)://[^\s"'`<>)\]]+""")


def iter_source_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for rel in SCAN_DIRS:
        base = REPO_ROOT / rel
        if not base.exists():
            continue
        for p in sorted(base.rglob("*")):
            if p.is_file() and p.suffix in SCAN_EXTS:
                files.append(p)
    for rel in SCAN_FILES:
        p = REPO_ROOT / rel
        if p.is_file():
            files.append(p)
    return files


def extract_host_and_path(raw_url: str) -> tuple[str, str]:
    # Strip trailing punctuation common in prose/comments.
    cleaned = raw_url.rstrip(".,;:!?\\")
    scheme, rest = cleaned.split("://", 1)
    _ = scheme
    if "/" in rest:
        authority, path_rest = rest.split("/", 1)
        path = "/" + path_rest
    else:
        authority = rest
        path = ""
    if "?" in authority:
        authority, _ = authority.split("?", 1)
    # Strip port unless authority is a pure placeholder like {addr}
    if authority.startswith("{") and authority.endswith("}"):
        host = authority.lower()
    elif ":" in authority and not authority.startswith("["):
        host = authority.split(":", 1)[0].lower()
    else:
        host = authority.lower()
    # Handle URL parse fallback sanity
    if not host and cleaned:
        parsed = urlsplit(cleaned)
        host = (parsed.hostname or "").lower()
        path = parsed.path or ""
    return host, path


def find_rust_test_start(lines: list[str]) -> int:
    """Return 1-based line number of the first #[cfg(test)] block, or len+1."""
    for idx, line in enumerate(lines, start=1):
        if "#[cfg(test)]" in line:
            return idx
    return len(lines) + 1


def is_placeholder_or_localhost_fallback(line: str, host: str) -> bool:
    if "placeholder=" in line:
        return True
    if host in {"localhost", "127.0.0.1"}:
        return True
    return False


class ScriptTagChecker(HTMLParser):
    def __init__(self) -> None:
        super().__init__()
        self.in_script = False
        self.has_src = False
        self.script_body = ""
        self.violations: list[str] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        if tag.lower() == "script":
            attr_map = {k.lower(): v for k, v in attrs}
            self.in_script = True
            self.has_src = bool(attr_map.get("src"))
            self.script_body = ""
            if not self.has_src:
                self.violations.append(f"line {self.getpos()[0]}: inline <script> without src attribute")

    def handle_data(self, data: str) -> None:
        if self.in_script:
            self.script_body += data

    def handle_endtag(self, tag: str) -> None:
        if tag.lower() == "script" and self.in_script:
            if self.has_src and self.script_body.strip():
                self.violations.append(
                    f"line {self.getpos()[0]}: <script src=...> must have empty body"
                )
            self.in_script = False
            self.has_src = False
            self.script_body = ""


def main() -> int:
    violations: list[str] = []
    grouped: dict[str, set[str]] = defaultdict(set)

    for path in iter_source_files():
        rel = path.relative_to(REPO_ROOT).as_posix()
        text = path.read_text(encoding="utf-8", errors="ignore")
        lines = text.splitlines()
        test_start = find_rust_test_start(lines) if path.suffix == ".rs" else len(lines) + 1

        for lineno, line in enumerate(lines, start=1):
            # Ignore generic scheme validation error strings like "must use https://"
            for match in URL_RE.finditer(line):
                raw = match.group(0)
                host, url_path = extract_host_and_path(raw)
                if not host:
                    continue

                if host in TEST_OR_LOCAL_HOSTS:
                    in_test = lineno >= test_start
                    if in_test or is_placeholder_or_localhost_fallback(line, host):
                        grouped["test/placeholder/local"].add(host)
                        continue
                    violations.append(
                        f"{rel}:{lineno}: test/local host '{host}' used in runtime code: {raw}"
                    )
                    continue

                if host in EXACT_HOST_ALLOWLIST:
                    prefixes = EXACT_HOST_ALLOWLIST[host]
                    if prefixes is not None and not any(
                        url_path == p or url_path.startswith(p) for p in prefixes
                    ):
                        violations.append(
                            f"{rel}:{lineno}: host '{host}' path '{url_path}' not in allowlist {prefixes}: {raw}"
                        )
                    else:
                        grouped["allowed"].add(host)
                    continue

                if any(pat.match(host) for pat in TEMPLATE_HOST_PATTERNS):
                    grouped["template"].add(host)
                    continue

                violations.append(f"{rel}:{lineno}: unauthorized outbound host '{host}': {raw}")

    index_html = REPO_ROOT / "web/index.html"
    if index_html.is_file():
        parser = ScriptTagChecker()
        parser.feed(index_html.read_text(encoding="utf-8"))
        for msg in parser.violations:
            violations.append(f"web/index.html: {msg}")

    print("Outbound URL Audit Summary:")
    for group in ("allowed", "template", "test/placeholder/local"):
        hosts = sorted(grouped.get(group, ()))
        print(f"  [{group}] ({len(hosts)}): {', '.join(hosts)}")

    if violations:
        print("\nFAIL — Outbound URL / CSP violations detected:", file=sys.stderr)
        for v in violations:
            print(f"  - {v}", file=sys.stderr)
        return 1

    print("\nOK — All outbound URLs match allowlist and web/index.html has zero inline scripts.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
