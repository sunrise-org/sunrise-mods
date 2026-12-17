#!/usr/bin/env python3
"""How often each listed project and collection was installed, for the index's `downloads`.

Every project and collection has a counter: a small file in this repository's `install-counters`
release (`project-<id>`, `collection-<id>`; install-counters.yml uploads them). The launcher
downloads a project's counter once when a player installs that project, and a collection's once
when a player installs the collection; nothing else downloads them. So a counter's GitHub
`download_count` is installs by players and never the registry's own downloads (the watcher, the
release check and the judging job fetch the `.smod` itself, which this does not read).

Usage: downloads.py <checkout> <out.json>

Writes {"projects": {id: {"installs": n, "counter": url}}, "collections": {...}}. Anything GitHub
can't answer is left out, so the index omits that count for this publish; the script never fails
a publish over a count.
"""
import json
import os
import re
import subprocess
import sys
from pathlib import Path

TAG = "install-counters"
ID = re.compile(r"[0-9A-Za-z]{8}", re.ASCII)


def counter_assets(repository):
    """The counter release's assets as name to download count, or None when GitHub can't say."""
    try:
        listing = subprocess.run(
            ["gh", "api", f"repos/{repository}/releases/tags/{TAG}"],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            timeout=60,
        ).stdout
        release = json.loads(listing)
    except (subprocess.SubprocessError, OSError, ValueError):
        return None
    counts = {}
    for asset in release.get("assets") or []:
        name, count = asset.get("name"), asset.get("download_count")
        if isinstance(name, str) and isinstance(count, int) and count >= 0:
            counts[name] = count
    return counts


def ids(folder):
    """The registry IDs that are folders under `folder`."""
    if not folder.is_dir():
        return []
    return sorted(entry.name for entry in folder.iterdir() if ID.fullmatch(entry.name))


def installs(checkout, repository, counts):
    """Each project and collection that has a counter: its installs and the counter's address."""
    base = f"https://github.com/{repository}/releases/download/{TAG}"
    out = {}
    for kind, folder in (("projects", "registry/projects"), ("collections", "registry/collections")):
        prefix = kind[:-1]
        found = {}
        for id in ids(checkout / folder):
            name = f"{prefix}-{id}"
            if name in counts:
                found[id] = {"installs": counts[name], "counter": f"{base}/{name}"}
        out[kind] = found
    return out


def main(checkout, out):
    repository = os.environ.get("GITHUB_REPOSITORY", "sunrise-org/sunrise-mods")
    counts = counter_assets(repository)
    if counts is None:
        sys.exit("The install counters could not be read.")
    result = installs(Path(checkout), repository, counts)
    Path(out).write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    print(f"Counted {len(result['projects'])} projects and {len(result['collections'])} collections.")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2])
