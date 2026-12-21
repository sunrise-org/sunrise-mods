"""Authenticate v2/v3 catalogue files and assemble or guard a Pages deployment."""
import argparse
import base64
import datetime
import hashlib
import itertools
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
import time
import urllib.parse
from dataclasses import dataclass
from pathlib import Path

SCHEMAS = (2, 3)
SITE = "https://sunrise-org.github.io/sunrise-mods/v2/"
TRUSTED_COMMENT_V3 = "Sunrise mod registry v3"
LIMITS = {
    "index.json": 16 << 20,  # v3-index-contract §2 max payload size (16 MiB).
    "index.json.minisig": 16 << 10,  # v3-index-contract §2 max signature size (16 KiB).
}
# The one file readers fetch: the signature file's bytes, then the index's exact bytes. Pages
# replaces files one by one behind a cache, so two files can come from two different publishes.
BUNDLE = "index.signed"
# The `Cache-Control: max-age=600` GitHub Pages sends: how long an edge may serve the old file.
PAGES_CACHE_SECONDS = 600
ICON_LIMIT = 256 << 10  # sunrise_mod_package::icon::MAX_ICON.
SCREENSHOT_LIMIT = 5 << 20  # sunrise_mod_package::page::MAX_SCREENSHOT_BYTES.
MAX_PROJECT_CATEGORIES = 8
PROJECT = re.compile(r"[0-9A-Za-z]{8}", re.ASCII)  # Same Modrinth ID rule as registry-bot.
SLUG = re.compile(r"[a-z0-9_-]+", re.ASCII)
MOD_ID = re.compile(r"[a-z0-9_]{1,64}", re.ASCII)
RESERVED_MOD_IDS = frozenset({"con", "prn", "aux", "nul", *(f"{p}{d}" for p in ("com", "lpt") for d in "123456789")})
JAR_ID = re.compile(r"[a-z0-9_-]{2,64}", re.ASCII)
IMAGE = re.compile(r"([0-9a-f]{64})\.(png|jpg)", re.ASCII)
HEX64 = re.compile(r"[0-9a-f]{64}", re.ASCII)
HEX128 = re.compile(r"[0-9a-f]{128}", re.ASCII)
MC_VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*))?", re.ASCII)
SEMVER_NUM = r"(?:0|[1-9][0-9]*)"
SEMVER_CORE = re.compile(rf"{SEMVER_NUM}\.{SEMVER_NUM}\.{SEMVER_NUM}", re.ASCII)
SEMVER_IDENT = re.compile(r"[0-9A-Za-z-]+", re.ASCII)
SEMVER_FULL = re.compile(rf"({SEMVER_NUM})\.({SEMVER_NUM})\.({SEMVER_NUM})(?:-([0-9A-Za-z.-]+))?(?:\+([0-9A-Za-z.-]+))?", re.ASCII)
SEMVER_REQ_COMP = re.compile(rf"(>=|<=|>|<|=|~|\^)?\s*({SEMVER_NUM})(?:\.({SEMVER_NUM}|[*xX])(?:\.({SEMVER_NUM}|[*xX])(?:-([0-9A-Za-z.-]+))?(?:\+([0-9A-Za-z.-]+))?)?)?", re.ASCII)
DATE_RE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", re.ASCII)
RFC3339_RE = re.compile(r"([0-9]{4}-[0-9]{2}-[0-9]{2})[Tt]([0-9]{2}):([0-9]{2}):([0-9]{2})(?:\.[0-9]+)?(?:[Zz]|([+-])([0-9]{2}):([0-9]{2}))", re.ASCII)
SHORT_SHA = re.compile(r"[0-9a-f]{7,40}", re.ASCII)
FULL_SHA = re.compile(r"[0-9a-f]{40}", re.ASCII)
RELEASE_TAG_RE = re.compile(r"refs/tags/release-v([0-9]+)", re.ASCII)
LEGACY_GAME_LINE = "26.3"
U64_MAX = (1 << 64) - 1
# The deploy's own record of what it published, as a commit status: unlike the bulk
# snapshot artifact it does not expire and needs no artifact download.
RECORD_CONTEXT = "registry-v2/deployed"
RECORD = re.compile(r"serial=(0|[1-9][0-9]{0,19}) sha256=([0-9a-f]{64})")
ERRORS = (KeyError, OSError, TypeError, ValueError, tarfile.TarError, subprocess.CalledProcessError)


def _check_schema(schema):
    _require(type(schema) is int and schema in SCHEMAS, f"unsupported registry schema: {schema!r}")


def site_url(schema=2):
    _check_schema(schema)
    if schema == 2:
        return SITE
    base = SITE[:-4] if SITE.endswith("/v2/") else "https://sunrise-org.github.io/sunrise-mods"
    return f"{base}/v{schema}/"


def record_context(schema=2):
    _check_schema(schema)
    return f"registry-v{schema}/deployed"


def snapshot_name(schema, attempt):
    _check_schema(schema)
    return f"v{schema}-snapshot-{attempt}"


def is_valid_calendar_date(text):
    if not isinstance(text, str) or len(text) != 10 or not DATE_RE.fullmatch(text):
        return False
    try:
        datetime.date.fromisoformat(text)
    except ValueError:
        return False
    return True


def _parse_build_id(build_id):
    if not isinstance(build_id, str):
        return None
    if build_id.startswith(("nightly-", "dev-")):
        rest = build_id.split("-", 1)[1]
        if "-" not in rest:
            return None
        head, short = rest.rsplit("-", 1)
        if not SHORT_SHA.fullmatch(short):
            return None
        if is_valid_calendar_date(head):
            return ("legacy-channel", LEGACY_GAME_LINE, short)
        if "-" in head:
            mc, date_part = head.split("-", 1)
            if MC_VERSION.fullmatch(mc) and is_valid_calendar_date(date_part):
                return ("versioned-channel", mc, short)
        return None
    parts = build_id.split("-")
    if (len(parts) == 2 and MC_VERSION.fullmatch(parts[0]) and SEMVER_CORE.fullmatch(parts[1])
            and all(int(p) <= U64_MAX for p in parts[1].split("."))):
        return ("stable", parts[0], None)
    return None


def build_game_line(build_id):
    parsed = _parse_build_id(build_id)
    return None if parsed is None else parsed[1]


def valid_build_id_v3(build_id):
    return _parse_build_id(build_id) is not None


def valid_build_id_v2(build_id):
    parsed = _parse_build_id(build_id)
    if parsed is None:
        return False
    kind, game_line, _ = parsed
    return kind == "legacy-channel" or (kind == "stable" and all(int(p) <= U64_MAX for p in game_line.split(".")))


def reason(error):
    return ascii(str(error)).replace("::", "%3A%3A").replace("##[", "%23%23%5B")


def download(name, file, limit, schema=2):
    _check_schema(schema)
    file.parent.mkdir(parents=True, exist_ok=True)
    got = subprocess.run(
        ["curl", "--disable", "--silent", "--fail", "--location", "--globoff",
         "--proto", "=https", "--proto-redir", "=https", "--write-out", "%{http_code}",
         "--header", "Cache-Control: no-cache", "--max-filesize", str(limit),
         "--output", str(file), "--", f"{site_url(schema)}{name}?publish={time.time_ns()}"],
        capture_output=True,
    )
    if got.returncode == 22 and got.stdout == b"404":
        return False
    _require(not got.returncode and got.stdout == b"200",
             f"live v{schema} download failed (curl {got.returncode}, HTTP {got.stdout!r})")
    _require(file.stat().st_size <= limit, f"live v{schema} download exceeds the registry limit")
    return True


@dataclass(frozen=True)
class Index:
    serial: int
    body: bytes
    images: dict[str, tuple[int, str]]


def _require(condition, message):
    if not condition:
        raise ValueError(message)


def _match(pattern, value):
    return isinstance(value, str) and bool(pattern.fullmatch(value))


def parse_signature_framing(sig_bytes: bytes) -> str:
    _require(isinstance(sig_bytes, (bytes, bytearray)), "index signature must be bytes")
    _require(len(sig_bytes) <= LIMITS["index.json.minisig"], "index.json.minisig exceeds the registry limit")
    _require(sig_bytes.endswith(b"\n"), "malformed index signature framing: missing terminal LF")
    _require(b"\r" not in sig_bytes, "malformed index signature framing: CR not allowed")
    raw_lines = sig_bytes[:-1].split(b"\n")
    _require(len(raw_lines) == 4, "malformed index signature framing: expected 4 LF-terminated lines")
    try:
        lines = [line.decode("utf-8") for line in raw_lines]
    except UnicodeDecodeError as error:
        raise ValueError("malformed index signature framing: invalid UTF-8") from error
    _require(lines[2].startswith("trusted comment: "), "malformed index signature trusted comment")
    return lines[2].removeprefix("trusted comment: ")


def split_signed_bundle(raw: bytes) -> tuple[bytes, bytes]:
    pos = -1
    for _ in range(4):
        pos = raw.find(b"\n", pos + 1)
        _require(pos != -1, "malformed signed index bundle: fewer than 4 signature lines")
    sig_bytes, body_bytes = raw[: pos + 1], raw[pos + 1 :]
    parse_signature_framing(sig_bytes)
    _require(len(body_bytes) <= LIMITS["index.json"], "index.json exceeds the registry limit")
    return sig_bytes, body_bytes


def _is_pos_u64(v):
    return type(v) is int and 0 < v <= U64_MAX


def _is_nonempty_str(v):
    return isinstance(v, str) and bool(v.strip())


def _valid_token(v):
    return isinstance(v, str) and bool(v) and not any(ord(c) < 0x20 or ord(c) == 0x7f or c in " \t\n\r\x0b\x0c" for c in v)


def _valid_mod_id(v):
    return _match(MOD_ID, v) and v not in RESERVED_MOD_IDS


def _valid_rfc3339_utc(text):
    match = RFC3339_RE.fullmatch(text) if isinstance(text, str) else None
    if not match:
        return False
    date_part, hh, mm, ss, sign, off_h, off_m = match.groups()
    if (not is_valid_calendar_date(date_part) or int(hh) > 23 or int(mm) > 59 or int(ss) > 60
            or (sign is not None and (int(off_h) > 23 or int(off_m) > 59))):
        return False
    offset = f"{sign}{off_h}:{off_m}" if sign is not None else "+00:00"
    try:
        datetime.datetime.fromisoformat(f"{date_part}T{hh}:{mm}:{min(int(ss), 59):02d}{offset}")
    except ValueError:
        return False
    return True


def _valid_semver_tail(pre, build):
    if pre is not None and any(
        not p or not SEMVER_IDENT.fullmatch(p) or (p.isascii() and p.isdigit() and len(p) > 1 and p.startswith("0"))
        for p in pre.split(".")
    ):
        return False
    return build is None or all(p and SEMVER_IDENT.fullmatch(p) for p in build.split("."))


def _valid_semver(text):
    match = SEMVER_FULL.fullmatch(text) if isinstance(text, str) else None
    return bool(match) and all(int(match[i]) <= U64_MAX for i in (1, 2, 3)) and _valid_semver_tail(match[4], match[5])


def _valid_semver_req(text):
    if not isinstance(text, str) or not text.strip():
        return False
    stripped = text.strip()
    if stripped == "*":
        return True
    parts = [part.strip() for part in stripped.split(",")]
    if len(parts) > 32 or any(not part for part in parts):
        return False
    wild = ("*", "x", "X")
    for part in parts:
        match = SEMVER_REQ_COMP.fullmatch(part)
        if not match:
            return False
        _, major, minor, patch, pre, build = match.groups()
        if (int(major) > U64_MAX
                or (minor in wild and (patch is not None or pre is not None or build is not None))
                or (minor is not None and minor not in wild and int(minor) > U64_MAX)
                or (patch in wild and (pre is not None or build is not None))
                or (patch is not None and patch not in wild and int(patch) > U64_MAX)
                or not _valid_semver_tail(pre, build)):
            return False
    return True


def _valid_web_url(text, *, https_only):
    if (not isinstance(text, str) or "\\" in text or "://" not in text
            or any(c.isspace() or ord(c) < 0x20 or 0x7f <= ord(c) <= 0x9f for c in text)):
        return False
    scheme, rest = text.split("://", 1)
    authority = re.split(r"[/?#]", rest, maxsplit=1)[0]
    if (not scheme.isascii() or (scheme.lower() != "https" and (https_only or scheme.lower() != "http"))
            or not authority or "@" in authority or authority.endswith(":")):
        return False
    try:
        parsed = urllib.parse.urlsplit(text)
        _ = parsed.port
    except ValueError:
        return False
    return bool(parsed.hostname) and parsed.username is None and parsed.password is None


def _valid_repo_name(name):
    if not _valid_token(name) or "/" not in name:
        return False
    owner, repo = name.split("/", 1)
    return bool(owner and repo and "/" not in repo and owner not in (".", "..") and repo not in (".", ".."))


def _valid_package_path(path):
    if not isinstance(path, str):
        return False
    if path == ".":
        return True
    if not path or path.startswith("/") or "\\" in path or ":" in path or any(ord(c) < 0x20 or ord(c) == 0x7f for c in path):
        return False
    return all(seg and seg not in (".", "..") for seg in path.split("/"))


def _record_page_image(owner, path, limit, refs):
    prefix = f"pages/{owner}/"
    image = IMAGE.fullmatch(path.removeprefix(prefix)) if isinstance(path, str) and path.startswith(prefix) else None
    _require(image, "signed image path is not content-addressed under its owner")
    refs[path] = (min(refs.get(path, (limit, ""))[0], limit), image[1])


def _verify_builds(index, schema, valid_build):
    builds = index.get("builds", [])
    _require(isinstance(builds, list), "invalid signed builds list")
    seen = set()
    for build in builds:
        _require(isinstance(build, dict), "invalid signed build entry")
        bid, commit = build["id"], build["commit"]
        _require(valid_build(bid), f"invalid v{schema} build ID in signed index")
        _require(bid not in seen, "duplicate build ID in signed index")
        seen.add(bid)
        _require(_match(FULL_SHA, commit), "invalid build commit in signed index")
        _, expected_game, short_sha = _parse_build_id(bid)
        _require(short_sha is None or commit.startswith(short_sha), "build commit does not match build ID short SHA")
        if schema == 3:
            _require("game" in build, "missing build game in v3 signed index")
            _require(_match(MC_VERSION, build["game"]) and build["game"] == expected_game,
                     "invalid or mismatched build game in v3 signed index")
        else:
            _require("game" not in build, "unexpected build game field in v2 signed index")


def _verify_categories(index):
    categories = index["categories"]
    _require(isinstance(categories, list), "invalid signed categories list")
    declared = {}
    for category in categories:
        _require(isinstance(category, dict), "invalid signed category entry")
        cid, icon, kinds = category["id"], category["icon"], category["kinds"]
        _require(_match(SLUG, cid) and cid not in declared, "invalid or duplicate category id in signed index")
        _require(_match(SLUG, icon), "invalid category icon in signed index")
        _require(isinstance(kinds, list) and all(_valid_token(k) for k in kinds), "invalid category kinds in signed index")
        declared[cid] = set(kinds)
    return declared


def _verify_release(project_workflow, release, schema, valid_build):
    _require(isinstance(release, dict), "invalid signed release entry")
    version = release["version"]
    _require(_valid_semver(version), "invalid release version in signed index")
    _require(is_valid_calendar_date(release["published"]), "invalid release published date in signed index")
    _require(valid_build(release["sunrise"]), f"invalid v{schema} release sunrise build ID")
    wf = release["workflow"]
    _require(isinstance(wf, str) and "@" in wf, "invalid release workflow in signed index")
    wf_path, wf_ref = wf.split("@", 1)
    _require(wf_path == project_workflow and RELEASE_TAG_RE.fullmatch(wf_ref),
             "release workflow does not match project workflow or release-v tag")
    _require(release.get("repository") is None or _is_pos_u64(release["repository"]),
             "invalid release repository ID in signed index")
    fits, does_not_fit = release["fits"], release.get("does_not_fit", [])
    _require(isinstance(fits, list) and isinstance(does_not_fit, list), "invalid release fits or does_not_fit list")
    seen_verdicts = set()
    for field, entries in (("fits", fits), ("does_not_fit", does_not_fit)):
        for bid in entries:
            _require(valid_build(bid), f"invalid v{schema} release {field} build ID")
            _require(bid not in seen_verdicts, f"duplicate or conflicting release {field} build ID")
            seen_verdicts.add(bid)
    jars = release.get("jar_unavailable", [])
    _require(isinstance(jars, list), "invalid signed jar_unavailable list")
    for jar in jars:
        _require(isinstance(jar, dict), "invalid jar_unavailable entry")
        jid, jver, jhash = jar["id"], jar["version"], jar["sha512"]
        _require(_match(JAR_ID, jid) and ("-" not in jid or "a" <= jid[0] <= "z")
                 and isinstance(jver, str) and jver and _match(HEX128, jhash),
                 "invalid jar_unavailable fields in signed index")
    unavailable = release.get("dependency_unavailable", [])
    _require(isinstance(unavailable, list), "invalid signed dependency_unavailable list")
    for dep in unavailable:
        _require(isinstance(dep, dict) and valid_build(dep["build"]) and _valid_mod_id(dep["mod"]),
                 f"invalid v{schema} dependency_unavailable entry")
    f = release["file"]
    _require(isinstance(f, dict) and _valid_web_url(f["url"], https_only=True) and _is_pos_u64(f["size"])
             and _match(HEX64, f["sha256"]) and _valid_web_url(f["attestation"], https_only=True),
             "invalid release file metadata in signed index")
    deps = release.get("dependencies", [])
    _require(isinstance(deps, list), "invalid release dependencies list")
    for dep in deps:
        _require(isinstance(dep, dict) and _valid_mod_id(dep["mod"])
                 and _valid_semver_req(dep["version"]) and type(dep["required"]) is bool,
                 "invalid release dependency fields in signed index")
        provider = dep.get("project")
        _require(provider is None or _match(PROJECT, provider), "invalid release dependency project ID")
    return version


def _verify_projects(index, declared_categories, schema, valid_build, refs):
    projects = index["projects"]
    _require(isinstance(projects, list), "invalid signed projects list")
    projects_by_id, seen_slugs, seen_repo_paths = {}, set(), set()
    for project in projects:
        _require(isinstance(project, dict), "invalid signed project entry")
        pid = project["id"]
        _require(_match(PROJECT, pid) and pid not in projects_by_id, "invalid or duplicate signed project ID")
        slug = project["slug"]
        _require(_match(SLUG, slug) and slug not in seen_slugs, "invalid or duplicate project slug in signed index")
        seen_slugs.add(slug)
        _require(_valid_mod_id(project["mod"]) and _valid_token(project["kind"]),
                 "invalid project mod ID or kind in signed index")
        _require(all(_is_nonempty_str(project[f]) for f in ("name", "summary", "description", "license")),
                 "project name, summary, description, and license must be non-empty")
        for list_field in ("authors", "owners"):
            values = project[list_field]
            _require(isinstance(values, list) and all(isinstance(v, str) for v in values),
                     f"invalid project {list_field} list")
        for url_field in ("homepage", "issues", "source"):
            url = project.get(url_field)
            _require(url is None or _valid_web_url(url, https_only=False), f"invalid project {url_field} URL")
        _record_page_image(pid, project["icon"], ICON_LIMIT, refs)
        screenshots = project["screenshots"]
        _require(isinstance(screenshots, list) and screenshots, "project must have at least one screenshot")
        for shot in screenshots:
            _require(isinstance(shot, dict) and ("caption" not in shot or isinstance(shot["caption"], str)),
                     "invalid screenshot entry")
            _record_page_image(pid, shot["path"], SCREENSHOT_LIMIT, refs)
        categories = project.get("categories", [])
        _require(isinstance(categories, list) and len(categories) <= MAX_PROJECT_CATEGORIES,
                 "invalid project categories list")
        seen_cats = set()
        for cat in categories:
            _require(isinstance(cat, str) and cat not in seen_cats and cat in declared_categories
                     and project["kind"] in declared_categories[cat],
                     "invalid, duplicate, undeclared, or mismatched project category")
            seen_cats.add(cat)
        repo = project["repository"]
        _require(isinstance(repo, dict) and _is_pos_u64(repo["id"])
                 and _valid_repo_name(repo["name"]) and _valid_package_path(repo["path"]),
                 "invalid project repository metadata")
        repo_key = (repo["id"], repo["path"])
        _require(repo_key not in seen_repo_paths, "duplicate project repository and path")
        seen_repo_paths.add(repo_key)
        workflow = project["workflow"]
        _require(_valid_token(workflow) and "@" not in workflow, "invalid project workflow")
        releases = project["releases"]
        _require(isinstance(releases, list) and releases, "project must have at least one release")
        seen_versions = set()
        for release in releases:
            version = _verify_release(workflow, release, schema, valid_build)
            _require(version not in seen_versions, "duplicate release version in project")
            seen_versions.add(version)
        projects_by_id[pid] = project
    return projects_by_id


def _verify_collections(index, projects_by_id, refs):
    collections = index.get("collections", [])
    _require(isinstance(collections, list), "invalid signed collections list")
    seen_collections = set()
    for col in collections:
        _require(isinstance(col, dict), "invalid signed collection entry")
        cid = col["id"]
        _require(_match(PROJECT, cid) and cid not in projects_by_id and cid not in seen_collections,
                 "invalid or duplicate collection ID in signed index")
        seen_collections.add(cid)
        _require(_is_nonempty_str(col["name"]) and _is_nonempty_str(col["summary"]),
                 "collection name and summary must be non-empty")
        _require("description" not in col or isinstance(col["description"], str), "invalid collection description")
        publisher = col["publisher"]
        _require(isinstance(publisher, str) and publisher, "invalid collection publisher")
        _record_page_image(cid, col["icon"], ICON_LIMIT, refs)
        members = col["members"]
        _require(isinstance(members, list) and len(members) >= 2, "collection needs at least two members")
        seen_members, has_default = set(), False
        for member in members:
            _require(isinstance(member, dict) and type(member["default"]) is bool, "invalid collection member entry")
            pid = member["project"]
            _require(isinstance(pid, str) and pid in projects_by_id and pid not in seen_members,
                     "collection member is unlisted or duplicated")
            seen_members.add(pid)
            has_default = has_default or member["default"]
            _require(projects_by_id[pid]["repository"]["name"].split("/", 1)[0] == publisher,
                     "collection member is not published by collection publisher")
        _require(has_default, "collection needs at least one default member")


def _verify_revoked(index):
    revoked = index["revoked"]
    _require(isinstance(revoked, list), "invalid signed revoked list")
    seen_revoked = set()
    for row in revoked:
        _require(isinstance(row, dict), "invalid signed revoked entry")
        pid, digest = row["project"], row.get("sha256")
        _require(_match(PROJECT, pid), "invalid revoked project ID")
        _require(digest is None or _match(HEX64, digest), "invalid revoked sha256")
        _require(_is_nonempty_str(row["reason"]) and is_valid_calendar_date(row["date"]),
                 "invalid revoked reason or date")
        _require((pid, digest) not in seen_revoked, "duplicate revoked entry")
        seen_revoked.add((pid, digest))


def _no_duplicate_keys(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError(f"duplicate JSON key: {key!r}")
        obj[key] = value
    return obj


def _reject_json_constant(token):
    raise ValueError(f"invalid JSON constant: {token!r}")


def _parse_strict_json(body):
    try:
        text = body.decode("utf-8")
    except UnicodeDecodeError as error:
        raise ValueError("signed index is not valid UTF-8") from error
    _require(not text.startswith("\ufeff"), "signed index must not start with a UTF-8 BOM")
    return json.loads(text, object_pairs_hook=_no_duplicate_keys, parse_constant=_reject_json_constant)


def verify(root, key, bot, schema=2):
    _check_schema(schema)
    for name, limit in LIMITS.items():
        _require((root / name).stat().st_size <= limit, f"{name} exceeds the registry limit")
    result = subprocess.run(
        [bot, "verify-index", root / "index.json", root / "index.json.minisig", "--key", key],
        capture_output=True,
    )
    _require(result.returncode == 0, "index signature verification failed")
    trusted_comment = parse_signature_framing((root / "index.json.minisig").read_bytes())
    _require(schema != 3 or trusted_comment == TRUSTED_COMMENT_V3,
             "index signature trusted comment does not match schema 3")
    _require(schema != 2 or trusted_comment != TRUSTED_COMMENT_V3, "refusing v3 signature on v2 index")
    body = (root / "index.json").read_bytes()
    index = _parse_strict_json(body)
    _require(isinstance(index, dict), "signed index is not a JSON object")
    try:
        serial = index["serial"]
        _require(type(index["schema"]) is int and index["schema"] == schema and type(serial) is int and 0 <= serial < 2**64,
                 "unsupported signed index schema or serial")
        _require(_valid_rfc3339_utc(index["generated"]), "invalid generated timestamp in signed index")
        valid_build = valid_build_id_v3 if schema == 3 else valid_build_id_v2
        _verify_builds(index, schema, valid_build)
        declared_categories = _verify_categories(index)
        refs = {}
        projects_by_id = _verify_projects(index, declared_categories, schema, valid_build, refs)
        _verify_collections(index, projects_by_id, refs)
        _verify_revoked(index)
    except KeyError as error:
        raise ValueError(f"missing required field in signed index: {error}") from error
    return Index(serial, body, refs)


def bundle(root):
    sig_bytes = (root / "index.json.minisig").read_bytes()
    parse_signature_framing(sig_bytes)
    body_bytes = (root / "index.json").read_bytes()
    _require(len(body_bytes) <= LIMITS["index.json"], "index.json exceeds the registry limit")
    return sig_bytes + body_bytes


def confirm_live(root, key, bot, pause=time.sleep, schema=2):
    _check_schema(schema)
    verify(root, key, bot, schema=schema)
    expected = bundle(root)
    _require((root / BUNDLE).read_bytes() == expected,
             "the deployed snapshot's bundle is not its own index and signature")
    with tempfile.TemporaryDirectory(dir=root.parent) as work:
        file = Path(work) / BUNDLE
        seen = "nothing"
        for _ in range(2 * PAGES_CACHE_SECONDS // 30):
            try:
                if download(BUNDLE, file, sum(LIMITS.values()), schema=schema) and file.read_bytes() == expected:
                    return
                seen = "another publish's file"
            except ERRORS as error:
                seen = reason(error)
            pause(30)
    raise ValueError(f"LIVE_V{schema}_NOT_DEPLOYED: the site does not serve the deployed signed index ({seen})")


def check_images(root, index, fetch=False, schema=2):
    _check_schema(schema)
    for name, (limit, digest) in index.images.items():
        file = root / name
        _require(not fetch or download(name, file, limit, schema=schema), f"missing published image: {name!r}")
        _require(file.stat().st_size <= limit and hashlib.sha256(file.read_bytes()).hexdigest() == digest,
                 f"image does not match the signed catalogue: {name!r}")


def read_live(root, key, bot, with_images=False, schema=2):
    _check_schema(schema)
    bundle_path = root / BUNDLE
    if not download(BUNDLE, bundle_path, sum(LIMITS.values()), schema=schema):
        return None  # HTTP 404 on index.signed cleanly establishes bootstrap state.
    sig_bytes, body_bytes = split_signed_bundle(bundle_path.read_bytes())
    (root / "index.json.minisig").write_bytes(sig_bytes)
    (root / "index.json").write_bytes(body_bytes)
    index = verify(root, key, bot, schema=schema)
    if with_images:
        check_images(root, index, fetch=True, schema=schema)
    return index


def gh_api(endpoint):
    result = subprocess.run(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{endpoint}"],
                            check=True, capture_output=True)
    return json.loads(result.stdout)


def last_deployed():
    # Follow the Pages environment's last successful deployment back to its exact publish job.
    repo = re.escape(f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}")
    job_url = re.compile(rf"{repo}/actions/runs/([0-9]+)/job/([0-9]+)")
    for page in itertools.count(1):
        deployments = gh_api(f"deployments?environment=github-pages&per_page=100&page={page}")
        if not deployments:
            return None
        for deployment in deployments:
            statuses = gh_api(f"deployments/{deployment['id']}/statuses?per_page=100")
            status = next((row for row in statuses if row["state"] == "success"), None)
            if status is None:
                continue
            match = job_url.fullmatch(status["log_url"])
            _require(deployment["ref"] == "main" and match,
                     "last successful Pages deployment is not a main workflow job")
            run_id, job_id = match.groups()
            run, job, sha = gh_api(f"actions/runs/{run_id}"), gh_api(f"actions/jobs/{job_id}"), deployment["sha"]
            _require(run["path"] == ".github/workflows/publish.yml" and run["head_branch"] == "main"
                     and run["head_sha"] == sha and str(job["run_id"]) == run_id
                     and job["head_sha"] == sha and job["name"] == "deploy",
                     "last successful Pages deployment is not from the main publish job")
            return run_id, job["run_attempt"], sha


def require_publishable(sha):
    def follows(base, head):
        return gh_api(f"compare/{base}...{head}")["status"] in ("ahead", "identical")
    _require(follows(sha, "main"), "refusing to publish a commit that is not on main")
    deployed = last_deployed()
    _require(deployed is None or follows(deployed[2], sha), "refusing to publish a commit older than the deployed one")


def _tree_lookup(tree_sha, components, truncated_error):
    current = tree_sha
    for component in components:
        tree = gh_api(f"git/trees/{current}")
        entry = next((row for row in tree["tree"] if row["path"] == component), None)
        if entry is None:
            _require(not tree["truncated"], truncated_error)
            return None
        current = entry["sha"]
    return current


def read_deployed(root, key, bot, schema=2):
    _check_schema(schema)
    deployed = last_deployed()
    if deployed is None:
        return None
    run_id, deploy_attempt, sha = deployed
    commit_tree = gh_api(f"git/commits/{sha}")["tree"]["sha"]
    if _tree_lookup(commit_tree, ("registry", "index-key.pub"),
                    f"cannot establish whether the last Pages deployment had a v{schema} key") is None:
        return None
    if schema == 3:
        publish_blob = _tree_lookup(commit_tree, (".github", "workflows", "publish.yml"),
                                    "cannot establish whether the last Pages deployment published v3")
        _require(publish_blob is not None, "cannot establish whether the last Pages deployment published v3")
        blob = gh_api(f"git/blobs/{publish_blob}")
        _require(blob.get("encoding") == "base64" and isinstance(blob.get("content"), str),
                 "cannot read publish.yml blob from the last Pages deployment")
        if b"registry-v3/deployed" not in base64.b64decode(blob["content"]):
            return None  # Confirmed pre-v3 deployment, enabling clean initial v3 bootstrap.
    name = snapshot_name(schema, deploy_attempt)
    subprocess.run(["gh", "run", "download", run_id, "--repo", os.environ["GITHUB_REPOSITORY"],
                    "--name", name, "--dir", str(root)], check=True, capture_output=True)
    index = verify(root, key, bot, schema=schema)
    check_images(root, index, schema=schema)
    return index


def deployed_record(schema=2):
    _check_schema(schema)
    deployed = last_deployed()
    _require(deployed is not None, "no successful Pages deployment")
    run_id, attempt, sha = deployed
    run = f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{run_id}/attempts/{attempt}"
    context = record_context(schema)
    for page in itertools.count(1):
        rows = gh_api(f"commits/{sha}/statuses?per_page=100&page={page}")
        _require(rows, "the last Pages deployment recorded no serial")
        for row in rows:
            if (row["context"], row["target_url"], row["state"]) == (context, run, "success"):
                _require(row["creator"]["login"] == "github-actions[bot]",
                         "the deployment record was not written by the publish workflow")
                record = RECORD.fullmatch(row["description"])
                _require(record, "the deployment record is malformed")
                return int(record[1]), record[2]


def check_archive(root, index, schema=2):
    # Same GNU tar flags as upload-pages-artifact v3.0.1 at 56afc609.
    _check_schema(schema)
    result = subprocess.run(
        ["tar", "--dereference", "--hard-dereference", "--directory", str(root),
         "-cvf", os.devnull, "--exclude=.git", "--exclude=.github", "."],
        check=True, capture_output=True, text=True,
    )
    members = set(result.stdout.splitlines())
    _require(all(f"./v{schema}/{name}" in members for name in (*LIMITS, BUNDLE, *index.images)),
             f"Pages archive would omit signed v{schema} files")


def _populate_stage_dir(staging, root, index, schema):
    _check_schema(schema)
    target = staging / f"v{schema}"
    target.mkdir()
    for name in (*LIMITS, *index.images):
        file = target / name
        file.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / name, file)
    (target / BUNDLE).write_bytes(bundle(root))
    check_archive(staging, index, schema=schema)
    return target


def stage(site, work, root, index, schema=2):
    with tempfile.TemporaryDirectory(dir=work) as staging:
        shutil.move(_populate_stage_dir(Path(staging), root, index, schema), site / f"v{schema}")


def _stage_pair(site, work, root_v2, index_v2, root_v3, index_v3):
    with tempfile.TemporaryDirectory(dir=work) as staging_tmp:
        staging = Path(staging_tmp)
        target_v2 = _populate_stage_dir(staging, root_v2, index_v2, 2)
        target_v3 = _populate_stage_dir(staging, root_v3, index_v3, 3)
        _require(not (site / "v2").exists() and not (site / "v3").exists(),
                 "site already contains a staged v2 or v3 directory")
        shutil.move(target_v2, site / "v2")
        shutil.move(target_v3, site / "v3")


def _prepare_candidate(candidate, pages, key, bot, schema, work):
    index = verify(candidate, key, bot, schema=schema)
    staged = work / f"candidate-v{schema}"
    staged.mkdir()
    for name in LIMITS:
        shutil.copyfile(candidate / name, staged / name)
    with tarfile.open(pages, "r:") as archive:
        for member in archive:
            if member.name not in index.images:
                continue
            limit, _ = index.images[member.name]
            file = staged / member.name
            _require(member.isfile() and member.size <= limit and not file.exists(),
                     "invalid or duplicate staged image in candidate archive")
            file.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as body, file.open("xb") as output:
                shutil.copyfileobj(body, output)
    check_images(staged, index, schema=schema)
    return staged, index


def _collect_authenticated_snapshots(work, key, bot, schema):
    found = []
    for source, read in (
        ("live site", lambda root: read_live(root, key, bot, with_images=True, schema=schema)),
        ("previous deployment artifact", lambda root: read_deployed(root, key, bot, schema=schema)),
    ):
        root = work / f"v{schema}-{source.replace(' ', '-')}"
        try:
            index = read(root)
            _require(index is not None, f"no signed v{schema} snapshot")
            found.append((index.serial, source, root, index))
        except ERRORS as error:
            print(f"registry v{schema}: {source}: {reason(error)}")
    return found


def assemble(site, candidate, pages, key, bot, schema=2):
    _check_schema(schema)
    if not key.is_file():
        return False
    with tempfile.TemporaryDirectory(dir=site.parent) as work:
        work = Path(work)
        try:
            staged, index = _prepare_candidate(candidate, pages, key, bot, schema, work)
            stage(site, work, staged, index, schema=schema)
            return False
        except ERRORS as error:
            print(f"registry v{schema}: candidate: {reason(error)}")
        for _, source, root, index in sorted(_collect_authenticated_snapshots(work, key, bot, schema), key=lambda r: r[0], reverse=True):
            try:
                stage(site, work, root, index, schema=schema)
                print(f"registry v{schema}: carried over serial {index.serial} from the {source}")
                return True
            except ERRORS as error:
                print(f"registry v{schema}: {source}: {reason(error)}")
    raise ValueError(f"NO_AUTHENTICATED_V{schema}_SNAPSHOT: preserving the existing Pages site without deploying")


def assemble_pair(site, candidate_v2, pages_v2, candidate_v3, pages_v3, key, bot):
    if not key.is_file():
        return False
    with tempfile.TemporaryDirectory(dir=site.parent) as work:
        work = Path(work)
        try:
            src_v2, index_v2 = _prepare_candidate(candidate_v2, pages_v2, key, bot, 2, work)
            src_v3, index_v3 = _prepare_candidate(candidate_v3, pages_v3, key, bot, 3, work)
            _require(index_v2.serial == index_v3.serial,
                     f"mismatched fresh pair serials: v2={index_v2.serial}, v3={index_v3.serial}")
            _stage_pair(site, work, src_v2, index_v2, src_v3, index_v3)
            return False
        except ERRORS as error:
            print(f"registry pair: candidate: {reason(error)}")
        found_v2 = _collect_authenticated_snapshots(work, key, bot, 2)
        found_v3 = _collect_authenticated_snapshots(work, key, bot, 3)
        pairs = [(v2, v3) for v2 in found_v2 for v3 in found_v3 if v3[0] >= v2[0]]
        pairs.sort(key=lambda pair: (pair[1][0], pair[1][0] == pair[0][0], pair[0][0]), reverse=True)
        for (_, src_v2, root_v2, index_v2), (_, src_v3, root_v3, index_v3) in pairs:
            try:
                _stage_pair(site, work, root_v2, index_v2, root_v3, index_v3)
                print(f"registry pair: carried over v2 serial {index_v2.serial} ({src_v2}) and v3 serial {index_v3.serial} ({src_v3})")
                return True
            except ERRORS as error:
                print(f"registry pair: carry ({src_v2}, {src_v3}): {reason(error)}")
    raise ValueError("NO_AUTHENTICATED_PAIR: preserving the existing Pages site without deploying")


def _read_previous_state(work, key, bot, schema):
    try:
        live, live_unavailable = read_live(work / f"live-v{schema}", key, bot, schema=schema), False
    except ERRORS as error:
        print(f"registry v{schema}: unable to verify live index at deploy: {reason(error)}")
        live, live_unavailable = None, True
    try:
        deployed = read_deployed(work / f"deployed-v{schema}", key, bot, schema=schema)
    except ERRORS as error:
        print(f"registry v{schema}: unable to verify the stored deployment snapshot: {reason(error)}")
        try:
            record = deployed_record(schema=schema)
        except ERRORS as missing:
            raise ValueError(f"V{schema}_DEPLOYED_SERIAL_UNKNOWN: the last deployment's snapshot and record are both unavailable") from missing
        if live is None or (live.serial, hashlib.sha256(live.body).hexdigest()) != record:
            raise ValueError(f"V{schema}_DEPLOYED_SERIAL_UNKNOWN: the live site does not serve the recorded deployment and its snapshot is unavailable") from error
        deployed = live
    return live, deployed, live_unavailable


def _enforce_floor(candidate, previous_entries, *, carried, require_same_body, message):
    for previous in previous_entries:
        if previous is None or candidate.serial > previous.serial:
            continue
        if carried and candidate.serial == previous.serial and (not require_same_body or candidate.body == previous.body):
            continue
        raise ValueError(message)


def guard_deploy(root, key, bot, carried, schema=2):
    _check_schema(schema)
    if not key.is_file():
        return None
    candidate = verify(root, key, bot, schema=schema)
    check_images(root, candidate, schema=schema)
    _require((root / BUNDLE).read_bytes() == bundle(root), "the bundle is not this snapshot's index and signature")
    with tempfile.TemporaryDirectory(dir=root.parent) as work:
        work = Path(work)
        live, deployed, live_unavailable = _read_previous_state(work, key, bot, schema)
        _require(not (live is None and deployed is None and (live_unavailable or carried)),
                 f"V{schema}_DEPLOYED_SERIAL_UNKNOWN: neither the live site nor a deployment gives a serial")
        _enforce_floor(candidate, (live, deployed), carried=carried, require_same_body=True,
                       message="refusing to replace the deployed index with an old or different equal serial")
        if schema == 3:
            try:
                live_v2, deployed_v2, live_v2_unavailable = _read_previous_state(work, key, bot, schema=2)
            except ERRORS as error:
                raise ValueError(f"V3_DEPLOYED_SERIAL_UNKNOWN: unable to establish v2 serial floor: {error}") from error
            _require(not (live_v2 is None and deployed_v2 is None and live_v2_unavailable),
                     "V3_DEPLOYED_SERIAL_UNKNOWN: unable to establish v2 live serial floor")
            _enforce_floor(candidate, (live_v2, deployed_v2), carried=carried, require_same_body=False,
                           message="refusing to deploy v3 index with serial not ahead of v2 floor")
    return candidate


def guard_pair(site, key, bot, carried):
    if not key.is_file():
        return None
    v2 = guard_deploy(site / "v2", key, bot, carried=carried, schema=2)
    v3 = guard_deploy(site / "v3", key, bot, carried=carried, schema=3)
    if not carried:
        _require(v2.serial == v3.serial, f"refusing to deploy mismatched v2 and v3 serials (v2={v2.serial}, v3={v3.serial})")
    else:
        _require(v3.serial >= v2.serial, f"refusing to deploy v2 ahead of carried v3 (v2={v2.serial}, v3={v3.serial})")
    return v2, v3


def _write_github_output(**fields):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        for key, value in fields.items():
            print(f"{key}={value}", file=output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--assemble", type=Path, metavar="SITE")
    action.add_argument("--assemble-pair", type=Path, metavar="SITE")
    action.add_argument("--guard-deploy", type=Path, metavar="SNAPSHOT")
    action.add_argument("--guard-deploy-pair", type=Path, metavar="SITE")
    action.add_argument("--confirm-live", type=Path, metavar="SNAPSHOT")
    action.add_argument("--publishable", metavar="COMMIT",
                        help="require a commit of main that is not older than the deployed one")
    parser.add_argument("--schema", type=int, choices=SCHEMAS, default=2)
    parser.add_argument("--key", type=Path, default=Path("registry/index-key.pub"))
    parser.add_argument("--bot", type=Path)
    parser.add_argument("--candidate", type=Path, default=Path("candidate"))
    parser.add_argument("--pages", type=Path, default=None)
    parser.add_argument("--candidate-v2", type=Path, default=Path("candidate-v2"))
    parser.add_argument("--pages-v2", type=Path, default=Path("v2-pages.tar"))
    parser.add_argument("--candidate-v3", type=Path, default=Path("candidate-v3"))
    parser.add_argument("--pages-v3", type=Path, default=Path("v3-pages.tar"))
    parser.add_argument("--carried", action="store_true")
    args = parser.parse_args()
    if args.pages is None:
        args.pages = Path(f"v{args.schema}-pages.tar")
    if args.publishable is None and args.bot is None:
        parser.error("--bot is required")
    pair_mode = args.assemble_pair is not None or args.guard_deploy_pair is not None
    try:
        if args.publishable is not None:
            require_publishable(args.publishable)
        elif args.assemble is not None:
            carried = assemble(args.assemble, args.candidate, args.pages, args.key, args.bot, schema=args.schema)
            _write_github_output(carried=str(carried).lower())
        elif args.assemble_pair is not None:
            carried = assemble_pair(
                args.assemble_pair, args.candidate_v2, args.pages_v2,
                args.candidate_v3, args.pages_v3, args.key, args.bot,
            )
            _write_github_output(carried=str(carried).lower())
        elif args.confirm_live is not None:
            if args.key.is_file():
                confirm_live(args.confirm_live, args.key, args.bot, schema=args.schema)
        elif args.guard_deploy_pair is not None:
            pair = guard_pair(args.guard_deploy_pair, args.key, args.bot, args.carried)
            if pair is not None:
                v2, v3 = pair
                _write_github_output(
                    record=f"serial={v2.serial} sha256={hashlib.sha256(v2.body).hexdigest()}",
                    record_v3=f"serial={v3.serial} sha256={hashlib.sha256(v3.body).hexdigest()}",
                )
        else:
            candidate = guard_deploy(args.guard_deploy, args.key, args.bot, args.carried, schema=args.schema)
            if candidate is not None:
                _write_github_output(
                    record=f"serial={candidate.serial} sha256={hashlib.sha256(candidate.body).hexdigest()}"
                )
    except ERRORS as error:
        label = "registry pair" if pair_mode else f"registry v{args.schema}"
        parser.exit(1, f"{label}: {reason(error)}\n")


if __name__ == "__main__":
    main()
