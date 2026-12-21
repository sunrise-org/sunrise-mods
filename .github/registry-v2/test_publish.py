"""Offline fixtures for the signed Pages publish and recovery decisions."""
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import live

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
PORTS = REPO / "bot/tests/fixtures/two-ports"
FIXTURES = HERE / "fixtures"
KEY = FIXTURES / "index-key.pub"
# The bytes the fixture signatures were made over: an index of the two-ports registry.
OLDER = (FIXTURES / "older.json").read_bytes()
NEWER = OLDER.replace(b'"serial": 41,', b'"serial": 42,', 1)
BODIES = {"older": OLDER, "newer": NEWER, "equal-different": OLDER + b"\n"}

# TEST-ONLY deterministic public key from v3-index-contract §6 (never used in production).
V3_TEST_PUB = (
    "untrusted comment: test-only deterministic public key\n"
    "RWRTVU5SSVNFM/KeOw43w0lMTMFs1Bnt3LuaUn4qoxpbs4SRdVX1LEmh\n"
)
V3_ICON = "pages/Ab3dE9xQ/b8aada138ace0aa9fa50eb75bfca71c8902fd11d174b49b238dc77724bedabf9.png"


def _v3_doc(serial=100):
    return {
        "schema": 3,
        "serial": serial,
        "generated": "2026-12-20T00:00:00Z",
        "builds": [
            {"id": "26.3-0.1.0", "commit": "0c02067000000000000000000000000000000001", "game": "26.3"},
            {"id": "nightly-2026-12-20-0c02067", "commit": "0c02067000000000000000000000000000000001", "game": "26.3"},
            {"id": "nightly-26.4-2026-12-20-1a2b3c4", "commit": "1a2b3c4000000000000000000000000000000002", "game": "26.4"},
            {"id": "dev-26.4.1-2026-12-20-2b3c4d5", "commit": "2b3c4d5000000000000000000000000000000003", "game": "26.4.1"},
        ],
        "categories": [{"id": "utility", "icon": "wrench", "kinds": ["mod", "native-mod"]}],
        "projects": [{
            "id": "Ab3dE9xQ",
            "slug": "wayfinder",
            "mod": "wayfinder",
            "kind": "native-mod",
            "name": "Wayfinder",
            "summary": "Find your way across Minecraft lines.",
            "description": "Multi-line Wayfinder fixture for v3 publish tests.",
            "authors": ["Example"],
            "owners": ["Example"],
            "license": "MIT",
            "icon": V3_ICON,
            "screenshots": [{"path": V3_ICON, "caption": "Map."}],
            "categories": ["utility"],
            "repository": {"id": 123456789, "name": "example/wayfinder", "path": "."},
            "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml",
            "releases": [{
                "version": "1.0.0",
                "published": "2026-12-20",
                "sunrise": "nightly-26.4-2026-12-20-1a2b3c4",
                "workflow": "sunrise-org/sunrise-mods/.github/workflows/release.yml@refs/tags/release-v1",
                "fits": ["26.3-0.1.0", "nightly-26.4-2026-12-20-1a2b3c4", "dev-26.4.1-2026-12-20-2b3c4d5"],
                "does_not_fit": ["nightly-2026-12-20-0c02067"],
                "dependency_unavailable": [{"build": "dev-26.4.1-2026-12-20-2b3c4d5", "mod": "map_markers"}],
                "file": {
                    "url": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod",
                    "size": 123456,
                    "sha256": "a" * 64,
                    "attestation": "https://github.com/example/wayfinder/releases/download/v1.0.0/wayfinder-1.0.0.smod.sigstore.json",
                },
                "dependencies": [],
            }],
        }],
        "collections": [],
        "revoked": [],
    }


def _v2_doc(serial=100):
    doc = _v3_doc(serial)
    doc["schema"] = 2
    doc["builds"] = [
        {"id": "26.3-0.1.0", "commit": "0c02067000000000000000000000000000000001"},
        {"id": "nightly-2026-12-20-0c02067", "commit": "0c02067000000000000000000000000000000001"},
    ]
    rel = doc["projects"][0]["releases"][0]
    rel["sunrise"] = "26.3-0.1.0"
    rel["fits"] = ["26.3-0.1.0", "nightly-2026-12-20-0c02067"]
    rel["does_not_fit"] = []
    rel["dependency_unavailable"] = []
    return doc


def _encode(doc):
    return (json.dumps(doc, indent=2) + "\n").encode("utf-8")


def _build_v3_bodies():
    v2_ver_build = _v2_doc(100)
    v2_ver_build["builds"].append({"id": "nightly-26.4-2026-12-20-1a2b3c4", "commit": "1a2b3c4000000000000000000000000000000002"})
    v2_ver_rel = _v2_doc(100)
    v2_ver_rel["projects"][0]["releases"][0]["fits"].append("nightly-26.4-2026-12-20-1a2b3c4")
    v2_with_game = _v2_doc(100)
    v2_with_game["builds"][0]["game"] = "26.3"
    v3_missing_game = _v3_doc(100)
    del v3_missing_game["builds"][0]["game"]
    v3_mismatch_game = _v3_doc(100)
    v3_mismatch_game["builds"][2]["game"] = "26.3"
    v3_legacy_mismatch_game = _v3_doc(100)
    v3_legacy_mismatch_game["builds"][1]["game"] = "26.4"
    v3_bad_generated = _v3_doc(100)
    v3_bad_generated["generated"] = "2026-02-29T00:00:00Z"
    v3_missing_license = _v3_doc(100)
    del v3_missing_license["projects"][0]["license"]
    v3_bad_screenshot = _v3_doc(100)
    v3_bad_screenshot["projects"][0]["screenshots"] = [{"path": "pages/Ab3dE9xQ/../escape.png", "caption": "Bad"}]
    v3_conflicting_fits = _v3_doc(100)
    v3_conflicting_fits["projects"][0]["releases"][0]["does_not_fit"].append("26.3-0.1.0")
    v3_bad_collection = _v3_doc(100)
    v3_bad_collection["collections"] = [{
        "id": "Col12345", "name": "Pack", "summary": "One item", "publisher": "example",
        "icon": "pages/Col12345/" + "b" * 64 + ".png",
        "members": [{"project": "Ab3dE9xQ", "default": True}],
    }]
    v3_bad_revoked = _v3_doc(100)
    v3_bad_revoked["revoked"] = [{"project": "Ab3dE9xQ", "sha256": None, "reason": "   ", "date": "2026-12-20"}]
    v3_100 = _encode(_v3_doc(100))
    v2_100 = _encode(_v2_doc(100))
    return {
        "v3_100": v3_100,
        "v3_101": _encode(_v3_doc(101)),
        "v3_99": _encode(_v3_doc(99)),
        "v3_100_different": v3_100 + b"\n",
        "v2_99": _encode(_v2_doc(99)),
        "v2_100": v2_100,
        "v2_101": _encode(_v2_doc(101)),
        "v3_wrong_domain": v3_100,
        "v2_signed_as_v3": v2_100,
        "v2_versioned_build": _encode(v2_ver_build),
        "v2_versioned_release": _encode(v2_ver_rel),
        "v2_with_game": _encode(v2_with_game),
        "v3_missing_game": _encode(v3_missing_game),
        "v3_mismatch_game": _encode(v3_mismatch_game),
        "v3_legacy_mismatch_game": _encode(v3_legacy_mismatch_game),
        "v3_bad_generated": _encode(v3_bad_generated),
        "v3_missing_license": _encode(v3_missing_license),
        "v3_bad_screenshot": _encode(v3_bad_screenshot),
        "v3_conflicting_fits": _encode(v3_conflicting_fits),
        "v3_bad_collection": _encode(v3_bad_collection),
        "v3_bad_revoked": _encode(v3_bad_revoked),
    }


V3_BODIES = _build_v3_bodies()
_HDR = "untrusted comment: test-only deterministic publish fixture\n"
_T2, _T3 = "\ntrusted comment: Sunrise mod registry v2\n", "\ntrusted comment: Sunrise mod registry v3\n"
V3_SIGS = {
    "v3_100": _HDR + "RURTVU5SSVNFM/XNd9a1D5BZjr7GboREg8saBhDpt327CZzrTgMhaDo6u7NQOIawK6YEuCu1/Epr6t0cEtIO8oyRxG8UbtudCwA=" + _T3 + "LWGWl6G+Lqy3j2IjVLUkTbEnOv+Tik1+ZXcsNaKhVdsjV3tHRwJLaMuvS3jS/vFuhYINCchuqwwpuDQpl+xUAw==\n",
    "v3_101": _HDR + "RURTVU5SSVNFM1RWIrUXNdLZ/WYACT63w5Sq8VPAxOPmE4sGu3MD/MWJvlgvx9XZGw5uIYMy1szgOCkKU8xP4o7fhJOD4aq8jgY=" + _T3 + "VWk/l+pAi6MDNIdGvKKU7KPZwUmC6Nm/PZaEN01qdryRqS5XewuqQZiNJ9z/k7nIH6kp9RzG+p70tHnvRfvmDQ==\n",
    "v3_99": _HDR + "RURTVU5SSVNFMy62FzlbSUFz9BI2N9CFCfWOWCHgRg69X0JAi2KkENX7rrm0Ll/3N2Y5YSn1AtquvPIcywfLdP2Wh39BazeuOQE=" + _T3 + "2DNYzcMKCNxlWERhSlQziCsp0PN0R9qkgyYjEKjECtmsMsnEDt5uRcjGzmmCmBd6uz8wks4ZQvE33wr25dsYAw==\n",
    "v3_100_different": _HDR + "RURTVU5SSVNFM1Ln+k5qdtWGBW9BYSzbFu+tejiKXpm790qTUzP+m+QNWUxmn4l5H3IAltT/mtS6mT0QSOTPqOxYI6MqokeV3gs=" + _T3 + "mfboJp1JvrAUWmKxb6Frog6Fln7UtOn5/UznMQ7UKXxprdWr7nJx0+CQoAK++WUiiGD2BmbSE/WoIm8ssaKUCA==\n",
    "v2_99": _HDR + "RURTVU5SSVNFM02vIFvx05ekpCEBxlmrV0ixlgf2z/Xst74rTlevYWnPr7pkno5sqQCOB3KMRycDEPpgEoX+HV+XkERbIqx/0Ag=" + _T2 + "XJe3BML3AUxVXddTTJACSsRA0OGoM/lP/ntnInGNpkWRxRu0X0uhAjtc42cFOV+h8nKHganAX2EIB83ShdkfBQ==\n",
    "v2_100": _HDR + "RURTVU5SSVNFM4ygRwPPDjqwajRH9QNufbK3kMvvmBJ0lF69HE2JnD+0bqcVvG6q5CucpQEqHKmu+gRrm9OQL8bCawi8NsWbGAo=" + _T2 + "bvyQD2D3EkgexaiW2Gf0DOhIsbuAU/InM3WdTnh6ydB4C9TciSBfHJx1Ge1GNeEJGj72xv2UaoKAcXJeDQXWBA==\n",
    "v2_101": _HDR + "RURTVU5SSVNFM1m4nS/AUyqw4vD5AfdbjjL/oe6ERFw8AvmVKTTh9pNvrlEkDYt3H89M54uWg/d9EmiBJ32GBrK9kXzL26B7ZQ4=" + _T2 + "D5WTjbMUh3HPLkFiBbG38rlfP1b2DWnoTpjZRdtGUHJxvo5he6VSn9v5vYtPPmT9XWa7sBLGEUtj3ce+Xt3MAQ==\n",
    "v3_wrong_domain": _HDR + "RURTVU5SSVNFM/XNd9a1D5BZjr7GboREg8saBhDpt327CZzrTgMhaDo6u7NQOIawK6YEuCu1/Epr6t0cEtIO8oyRxG8UbtudCwA=" + _T2 + "s1DwfnvOoYhdiZAkWyKGMkJXeRMvfn649rL2A466M7LoW8yXUjTmAt0tIMGbDo/eE2gI/0eujdzgtt5gAS3pBA==\n",
    "v2_signed_as_v3": _HDR + "RURTVU5SSVNFM4ygRwPPDjqwajRH9QNufbK3kMvvmBJ0lF69HE2JnD+0bqcVvG6q5CucpQEqHKmu+gRrm9OQL8bCawi8NsWbGAo=" + _T3 + "mBB+7atL6Rc8yc9tXfWOKnu5FYtasY8ENhg9Yc3MfoOTYVbKmH3sBs7KeF8IAeGFbw386aBlZEHjv/UXFJ1yAg==\n",
    "v2_versioned_build": _HDR + "RURTVU5SSVNFMwYN/6THlILO3hnHrLigVgWcgoCLvs4vTVK/Q0lmkP2cOn7n9ZldOJxEGSn84ON8090zHQI1PNE0ySCn/ooVGwo=" + _T2 + "tnv8MTkKHHYvyvaT517dSL8A7eU/zDX555JoL+xSB7/qhxju/gr+iPHjuAmdOKkg8zgo1lab5eXeiXFp5cn3BA==\n",
    "v2_versioned_release": _HDR + "RURTVU5SSVNFM+AR1ZP8BnlcNZyr1/EZQWNEpjyNw/A/YWLckVRv1KobmrFTYMdMH0coOgAoqb2m69OYE3frC5Au4kNv19XXuwU=" + _T2 + "8wbBOABsoxDuqcKegsfHt42jZamEOSpVXR5MhcMjsJzAY3ffrc+han6Ks0kJqrus+NKM4nge28V/dA07hxuDAA==\n",
    "v2_with_game": _HDR + "RURTVU5SSVNFM8UdSJ88ZM/CCBpTHhcKNa0FFR5DZm52TT6klvnwR0qJKT0fyzHsJ62Uf439ez2e3NcvaonePWq/Dxu6BnG5nQs=" + _T2 + "lB74A6VtQzIm6ntrX8I8Itd30WHBLk5Wd8QDpbdb6TA5qgyEXRO09RGOnH2ckzEPleyVTJIENeWlCYZqDOaKBg==\n",
    "v3_missing_game": _HDR + "RURTVU5SSVNFMx0aKJkVPLotcyHW+L1RF/E/YvH4C8pjpPKdsj//w5LBIvI16WVa3wTAV0bfzAxF1HSIRUMSvG26ZIp+zzv3LgE=" + _T3 + "NViNeHqPrdW7hZq8rbSb3GOx+XEGtdhT+kdqD7mXGmOVqWI9njS9oMXIeRd0CnJsK102AFKk54KFLh4hm+wJAQ==\n",
    "v3_mismatch_game": _HDR + "RURTVU5SSVNFM1eZCHduTseX2VxF0OHKT/f9ul6oxIzVEraX0xz9A8/UEgbQnURU1T0OtgVMI+oLRIQYtJLHT/0QWjfyJlxHRAc=" + _T3 + "G9fnO+3F+iXsBv+F3SaOaOyrx/lPkK0qLJbNj8JCRMC+PfIyosyZ6pugE23dWGBhy9dScOrgWtydTAdCynJPAw==\n",
    "v3_legacy_mismatch_game": _HDR + "RURTVU5SSVNFMwSzFDB/dpnGrsW1NS2Ur20pfFveytRqF7d0iw6NLYc0kaM+gNx/6mZQlD+EXn6/KMbjsMBrwHxLifWV9at85Qo=" + _T3 + "q8rzMNMmHiq5xuY0HAWhI0PQTQ2bYEjp/+E8hzQw92CMI6hBJD7oEy3Pm9f+83uD0Mwu5Y2KVofnDVNXPc3hBg==\n",
    "v3_bad_generated": _HDR + "RURTVU5SSVNFM/YLWY24Uko9q0UklMVMEzYsQZ+L4BmtmRbmWZx/xif4jkIeLUTAVyW/9aMYdVKgddQdsbTMkN9PjOarg19DrAw=" + _T3 + "YFrp5RZtNOtddm1GPK7CUT5HyeJVqSUfOoRGVS2pJ2W60sAbgOhEPD4X0fk+ooC8r6pVGRuTieIhMjdEw6UICg==\n",
    "v3_missing_license": _HDR + "RURTVU5SSVNFM93/+5B40a2eFfOeu8uAq6jU+MXAT8/SFXiKn0/Ha1e9XrJY0hHGsXrIjQgGa91cCCpeXspQSQcd0VYOGOKq8QM=" + _T3 + "zQJvqjDqwAO1NyuRHBDAp+YJbgtHvQ/JBrxkmY3uNiaoZSt2A5s9UjLXW3lTQI0zGAW/dJ1Oqf+q7XolcNMbBA==\n",
    "v3_bad_screenshot": _HDR + "RURTVU5SSVNFM6JffJl9BPMS0cgWuT5N7pvNzfd/Ulo+Uvwg5L+x6rygRwncBAxhxMpgojmo8UUEwYGrjbyMn5Nmjuvlbn2Wkgo=" + _T3 + "XlGbTRM7kCOxI3+xQvQROqRSS6bkY7zZNFUz6iFWii/s+vgcHOG0R1Gq/sS2w0N7Rb5v6/Q91XRjQ3XFWRa0Dw==\n",
    "v3_conflicting_fits": _HDR + "RURTVU5SSVNFMw409E6t7lL8QnVd5ke+vOWM8q2FeypkQUXOX6F7U/HxVCqSkPa8RtNMjn4ObRv7zjbhB7YdvmJv25K9zI04XQQ=" + _T3 + "Q1oCn6MfUvWwst0lsCPOqQKZf4jdEahvTjgZKjz4skE4VZmhKH/VO4HTZpo245dmO3LRdn2O2LiIROmb4lEnAA==\n",
    "v3_bad_collection": _HDR + "RURTVU5SSVNFM1loIUCkOnJL4iBiH4pKB9npurQcW8iSeXacLx3Nf9IAT9Ysbj4+1uLXfbm6zEvYUnBRQP7AHRckHe6ZWZH4agI=" + _T3 + "Xsp13IPqhsvKrfniGGYIx7ehi/jID1Pha1/7OOPcSsvklYzQ9EZEbYZiTURUHT/RCSVfu0Ny3Sp9Q8rf7TZ0CQ==\n",
    "v3_bad_revoked": _HDR + "RURTVU5SSVNFM+YW2Ik0Q2u8DyEkdT4K5mvIlI8JoBdTQA/iN9XU/XkKyn7c6DbCj6FGrJ2dNNt9tzm81jbDCNQBATMHEAFYyws=" + _T3 + "wiMzY3FPTsofsyATsOsEFtCIz+37B+EkfInmJpSM98xXQhOVpmCUiujs49rnOgmsUpeY4gy5rLPmwBxALa2lAQ==\n",
}


class Publish(unittest.TestCase):
    def setUp(self):
        output = Path(os.environ["CARGO_TARGET_DIR"])
        scratch = tempfile.TemporaryDirectory(dir=output)
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.bot = Path(os.environ["REGISTRY_BOT"])
        self.verifier = Path(os.environ["REGISTRY_VERIFIER"])
        self.site = self.root / "site"
        self.site.mkdir()
        self.v3_key = self.root / "v3-test-key.pub"
        self.v3_key.write_text(V3_TEST_PUB, encoding="utf-8")

    def snapshot(self, root, variant):
        root.mkdir(exist_ok=True)
        (root / "index.json").write_bytes(BODIES[variant])
        shutil.copyfile(FIXTURES / f"{variant}.minisig", root / "index.json.minisig")
        (root / live.BUNDLE).write_bytes(live.bundle(root))
        for project in json.loads(OLDER)["projects"]:
            source = PORTS / "registry/projects" / project["id"] / "page/icon.png"
            # The golden fixture's screenshots are byte-identical to each project's icon.
            file = root / project["icon"]
            file.parent.mkdir(parents=True)
            shutil.copyfile(source, file)
        return root

    def v3_snapshot(self, root, variant):
        root.mkdir(exist_ok=True)
        (root / "index.json").write_bytes(V3_BODIES[variant])
        (root / "index.json.minisig").write_text(V3_SIGS[variant], encoding="utf-8")
        (root / live.BUNDLE).write_bytes(live.bundle(root))
        source = PORTS / "registry/projects/Ab3dE9xQ/page/icon.png"
        file = root / V3_ICON
        file.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, file)
        return root

    def live_from(self, root):
        roots = root if isinstance(root, dict) else {2: root, 3: root}

        def download(name, file, _limit, schema=2):
            base = roots.get(schema)
            if base is None:
                return False
            source = base / name
            if not source.is_file():
                return False
            file.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, file)
            return True
        return patch.object(live, "download", side_effect=download)

    def assert_site(self, variant=None):
        # The catalogue is the whole site.
        self.assertEqual([path.name for path in self.site.iterdir()], [] if variant is None else ["v2"])
        if variant is not None:
            published = self.site / "v2"
            index = live.verify(published, KEY, self.verifier)
            live.check_images(published, index)
            self.assertEqual(index.body, BODIES[variant])
            signature = (published / "index.json.minisig").read_bytes()
            self.assertEqual((published / live.BUNDLE).read_bytes(), signature + BODIES[variant])

    def test_deploy_is_confirmed_only_once_the_site_serves_its_one_signed_file(self):
        deployed = self.snapshot(self.root / "deployed", "newer")
        stale = self.snapshot(self.root / "stale", "older")
        # The mix a reader of two files could get: the new index beside the old signature.
        mixed = self.root / "mixed"
        mixed.mkdir()
        (mixed / live.BUNDLE).write_bytes((stale / "index.json.minisig").read_bytes() + BODIES["newer"])
        served = iter([stale, mixed, deployed])
        current = [next(served)]
        waits = []

        def pause(seconds):
            waits.append(seconds)
            current[0] = next(served, current[0])

        def download(name, file, _limit, schema=2):
            shutil.copyfile(current[0] / name, file)
            return True

        with patch.object(live, "download", side_effect=download):
            live.confirm_live(deployed, KEY, self.verifier, pause)
            self.assertEqual(len(waits), 2)
            current[0] = mixed
            with self.assertRaisesRegex(ValueError, "LIVE_V2_NOT_DEPLOYED"):
                live.confirm_live(deployed, KEY, self.verifier, lambda _seconds: None)

    def test_a_commit_publishes_unless_it_left_main_or_is_older_than_the_deployed_one(self):
        workflow = (REPO / ".github/workflows/publish.yml").read_text()
        for job in ("sign", "stage"):
            self.assertIn('live.py --publishable "$GITHUB_SHA"', workflow.split(f"\n  {job}:\n", 1)[1].split("\n\n", 1)[0])
        env, api = self.deployed_api()
        deployed, merged, tip = "c" * 40, "a" * 40, "b" * 40

        def publishable(sha, to_main, from_deployed):
            compare = {f"compare/{sha}...main": {"status": to_main},
                       f"compare/{deployed}...{sha}": {"status": from_deployed}}
            with patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect={**api, **compare}.__getitem__):
                live.require_publishable(sha)

        # Another pull request merged while this run worked: main moved on, and this commit still publishes.
        publishable(merged, "ahead", "ahead")
        publishable(tip, "identical", "ahead")
        publishable(deployed, "ahead", "identical")
        with self.assertRaisesRegex(ValueError, "older than the deployed one"):
            publishable(merged, "ahead", "behind")
        with self.assertRaisesRegex(ValueError, "not on main"):
            publishable(merged, "diverged", "ahead")

    def test_deploy_retry_refuses_an_older_signed_candidate(self):
        candidate = self.snapshot(self.root / "candidate", "older")
        published = self.snapshot(self.root / "published", "newer")
        with self.live_from(published), patch.object(live, "read_deployed", return_value=None):
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_deploy(candidate, KEY, self.verifier, carried=False)

    def test_deploy_retry_uses_last_deployment_when_public_pages_lags(self):
        candidate = self.snapshot(self.root / "candidate", "older")
        published = self.snapshot(self.root / "published", "newer")
        verified = live.verify(published, KEY, self.verifier)
        with self.live_from(candidate), patch.object(live, "read_deployed", return_value=verified):
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_deploy(candidate, KEY, self.verifier, carried=True)

    def test_carry_only_reuses_equal_serial_for_identical_index_bytes(self):
        published = self.snapshot(self.root / "published", "older")
        equal = self.snapshot(self.root / "different", "equal-different")
        with self.live_from(published), patch.object(live, "read_deployed", return_value=None):
            live.guard_deploy(published, KEY, self.verifier, carried=True)
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_deploy(equal, KEY, self.verifier, carried=True)
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_deploy(published, KEY, self.verifier, carried=False)

    def test_publish_carries_live_snapshot_after_generation_failure(self):
        self.assert_failed_candidate_carries_live("generation")

    def test_publish_carries_live_snapshot_after_signing_failure(self):
        self.assert_failed_candidate_carries_live("signing")

    def test_publish_carries_live_snapshot_after_verification_failure(self):
        self.assert_failed_candidate_carries_live("verification")

    def assert_failed_candidate_carries_live(self, phase):
        candidate = self.root / "candidate"
        pages = self.root / "v2-pages.tar"
        published = self.snapshot(self.root / "published", "older")
        if phase in ("signing", "verification"):
            candidate.mkdir()
            (candidate / "index.json").write_bytes(NEWER)
            subprocess.run(["tar", "-C", published, "-cf", pages, "pages"], check=True)
        if phase == "verification":
            shutil.copyfile(FIXTURES / "older.minisig", candidate / "index.json.minisig")
        with self.live_from(published), patch.object(live, "read_deployed", return_value=None):
            self.assertTrue(live.assemble(self.site, candidate, pages, KEY, self.verifier))
        self.assert_site("older")

    def test_failed_candidate_carries_the_deployed_snapshot_when_public_pages_lags(self):
        # Pages still serves serial 41 while serial 42 is what the last deployment published.
        stale = self.snapshot(self.root / "stale", "older")
        deployed = self.snapshot(self.root / "deployed", "newer")

        def read_deployed(root, key, bot, schema=2):
            shutil.copytree(deployed, root)
            index = live.verify(root, key, bot, schema=schema)
            live.check_images(root, index, schema=schema)
            return index

        with self.live_from(stale), patch.object(live, "read_deployed", side_effect=read_deployed):
            self.assertTrue(live.assemble(self.site, self.root / "none", self.root / "none.tar", KEY, self.verifier))
            live.guard_deploy(self.site / "v2", KEY, self.verifier, carried=True)
        self.assert_site("newer")

    def deployed_api(self, *, keyed=True, has_v3=False):
        env = {"GITHUB_SERVER_URL": "https://github.com", "GITHUB_REPOSITORY": "example/mods"}
        sha = "c" * 40
        log_url = f"{env['GITHUB_SERVER_URL']}/{env['GITHUB_REPOSITORY']}/actions/runs/70/job/80"
        workflow_body = b"context=registry-v2/deployed\ncontext=registry-v3/deployed\n" if has_v3 else b"context=registry-v2/deployed\n"
        api = {
            "deployments?environment=github-pages&per_page=100&page=1": [{"id": 10}, {"id": 9, "ref": "main", "sha": sha}],
            "deployments/10/statuses?per_page=100": [{"state": "in_progress"}],
            "deployments/9/statuses?per_page=100": [{"state": "success", "log_url": log_url}],
            "actions/runs/70": {"head_branch": "main", "path": ".github/workflows/publish.yml", "head_sha": sha,
                                "conclusion": "failure"},  # Pages succeeded before v2 was reported red.
            "actions/jobs/80": {"run_id": 70, "name": "deploy", "run_attempt": 2, "head_sha": sha},
            f"git/commits/{sha}": {"tree": {"sha": "d" * 40}},
            f"git/trees/{'d' * 40}": {"truncated": False, "tree": [
                {"path": "registry", "sha": "e" * 40},
                {"path": ".github", "sha": "1" * 40},
            ]},
            f"git/trees/{'e' * 40}": {"truncated": False, "tree": (
                [{"path": "index-key.pub", "sha": "f" * 40}] if keyed else []
            )},
            f"git/trees/{'1' * 40}": {"truncated": False, "tree": [{"path": "workflows", "sha": "2" * 40}]},
            f"git/trees/{'2' * 40}": {"truncated": False, "tree": [{"path": "publish.yml", "sha": "3" * 40}]},
            f"git/blobs/{'3' * 40}": {"encoding": "base64", "content": base64.b64encode(workflow_body).decode("ascii")},
        }
        return env, api

    def test_live_read_failure_uses_last_successful_deploy_run_artifact(self):
        published = self.snapshot(self.root / "previous", "older")
        # Attempt 2 deployed, so its snapshot is the deployed one.
        env, api = self.deployed_api()
        run = subprocess.run
        downloads = []

        def run_with_artifact(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                self.assertEqual(command[3:-1], ["70", "--repo", "example/mods", "--name", "v2-snapshot-2", "--dir"])
                shutil.copytree(published, command[-1])
                downloads.append(command[3])
                return subprocess.CompletedProcess(command, 0)
            return run(command, **kwargs)

        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              patch.object(live, "download", side_effect=ValueError("live Pages returned HTTP 503")),
              patch.object(subprocess, "run", side_effect=run_with_artifact)):
            self.assertTrue(live.assemble(self.site, self.root / "none", self.root / "none.tar", KEY, self.verifier))
            live.guard_deploy(self.site / "v2", KEY, self.verifier, carried=True)
        self.assertEqual(downloads, ["70", "70"])
        self.assert_site("older")

    def test_deploy_retry_refuses_stale_pages_when_the_deployed_snapshot_is_unavailable(self):
        stale = self.snapshot(self.root / "stale", "older")
        env, api = self.deployed_api()
        run = subprocess.run
        downloads = []

        def run_with_missing_snapshot(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                name = command[command.index("--name") + 1]
                downloads.append(name)
                if name == "v2-snapshot-1":
                    shutil.copytree(stale, command[-1])  # A stale artifact is still retained.
                    return subprocess.CompletedProcess(command, 0)
                # The successful deployment used attempt 2's newer signed catalogue.
                raise subprocess.CalledProcessError(1, command)
            return run(command, **kwargs)

        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              self.live_from(stale), patch.object(subprocess, "run", side_effect=run_with_missing_snapshot)):
            with self.assertRaisesRegex(ValueError, "V2_DEPLOYED_SERIAL_UNKNOWN.*both unavailable"):
                live.guard_deploy(stale, KEY, self.verifier, carried=True)
            # The deployment recorded the newer catalogue, so stale Pages still cannot stand in.
            api.update(self.record("newer"))
            with self.assertRaisesRegex(ValueError, "V2_DEPLOYED_SERIAL_UNKNOWN.*does not serve"):
                live.guard_deploy(stale, KEY, self.verifier, carried=True)
        self.assertEqual(downloads, ["v2-snapshot-2", "v2-snapshot-2"])

    def record(self, variant, *, schema=2, body=None, **changes):
        body = BODIES[variant] if body is None else body
        row = {"context": live.record_context(schema), "state": "success", "creator": {"login": "github-actions[bot]"},
               "target_url": "https://github.com/example/mods/actions/runs/70/attempts/2",
               "description": f"serial={json.loads(body)['serial']} sha256={hashlib.sha256(body).hexdigest()}"}
        unrelated = {**row, "context": "registry-v2/release-check"}
        return {f"commits/{'c' * 40}/statuses?per_page=100&page=1": [unrelated, {**row, **changes}],
                f"commits/{'c' * 40}/statuses?per_page=100&page=2": []}

    def test_matching_live_site_stands_in_for_an_unavailable_deployment_snapshot(self):
        published = self.snapshot(self.root / "published", "older")
        newer = self.snapshot(self.root / "newer", "newer")
        env, api = self.deployed_api()
        run = subprocess.run

        def run_without_artifacts(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                raise subprocess.CalledProcessError(1, command)  # Expired, or the Actions API failed.
            return run(command, **kwargs)

        def guard(candidate, carried, **changes):
            api.update(self.record("older", **changes))
            with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
                  self.live_from(published), patch.object(subprocess, "run", side_effect=run_without_artifacts)):
                return live.guard_deploy(candidate, KEY, self.verifier, carried=carried)

        self.assertEqual(guard(newer, False).serial, 42)
        self.assertEqual(guard(published, True).serial, 41)  # A carried snapshot is the same index.
        with self.assertRaisesRegex(ValueError, "old or different equal serial"):
            guard(published, False)
        for changes in ({"target_url": "https://github.com/example/mods/actions/runs/70/attempts/1"},
                        {"state": "pending"}, {"creator": {"login": "someone"}},
                        {"description": "serial=041 sha256=" + "0" * 64}):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "V2_DEPLOYED_SERIAL_UNKNOWN"):
                guard(newer, False, **changes)

    def test_first_keyed_deploy_can_follow_a_deploy_without_a_key(self):
        candidate = self.snapshot(self.root / "candidate", "older")
        env, api = self.deployed_api(keyed=False)
        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__) as request,
              self.live_from(self.root / "not-published")):
            live.guard_deploy(candidate, KEY, self.verifier, carried=False)
        self.assertNotIn("actions/runs/70/jobs?filter=all&per_page=100&page=1",
                         [call.args[0] for call in request.call_args_list])

    def test_no_key_never_reads_v2_and_stages_nothing(self):
        with patch.object(live, "download") as download, patch.object(live, "gh_api") as api:
            no_key = self.root / "no-key"
            self.assertFalse(live.assemble(self.site, self.root / "none", self.root / "no.tar", no_key, self.verifier))
            live.guard_deploy(self.root / "none", no_key, self.verifier, carried=False)
            download.assert_not_called()
            api.assert_not_called()
        self.assert_site()

    def test_missing_authenticated_snapshot_has_a_named_failure(self):
        with (patch.object(live, "read_live", side_effect=ValueError("live read failed")),
              patch.object(live, "read_deployed", return_value=None)):
            with self.assertRaisesRegex(ValueError, "NO_AUTHENTICATED_V2_SNAPSHOT"):
                live.assemble(self.site, self.root / "none", self.root / "no.tar", KEY, self.verifier)
        self.assert_site()

    def test_author_dot_github_screenshot_survives_the_pages_archive_rule(self):
        source = PORTS / "registry/projects/Zz91kLmN/page/.github/map #1 %.png"
        digest = hashlib.sha256(source.read_bytes()).hexdigest()
        relative = f"pages/Zz91kLmN/{digest}.png"
        candidate = self.root / "candidate"
        subprocess.run([self.bot, "index", PORTS, "--serial", "41", "--out", candidate], check=True)
        generated = json.loads((candidate / "index.json").read_bytes())
        self.assertEqual(generated["projects"][1]["screenshots"][0]["path"], relative)
        pages = self.root / "v2-pages.tar"
        subprocess.run(["tar", "-C", candidate, "-cf", pages, "pages"], check=True)
        shutil.rmtree(candidate / "pages")
        (candidate / "index.json").write_bytes(OLDER)
        shutil.copyfile(FIXTURES / "older.minisig", candidate / "index.json.minisig")
        self.assertFalse(live.assemble(self.site, candidate, pages, KEY, self.verifier))
        self.assert_site("older")
        # Also prove the guard would reject an otherwise staged image that Pages strips.
        stripped = "pages/Zz91kLmN/.github/shot.png"
        file = self.site / "v2" / stripped
        file.parent.mkdir()
        file.write_bytes(source.read_bytes())
        with self.assertRaisesRegex(ValueError, "Pages archive would omit signed v2 files"):
            live.check_archive(self.site, live.Index(41, OLDER, {stripped: (live.SCREENSHOT_LIMIT, digest)}))

    def test_v3_assemble_guard_deploy_and_confirm_live_succeed(self):
        live_v2 = self.v3_snapshot(self.root / "live-v2", "v2_100")
        live_v3 = self.v3_snapshot(self.root / "live-v3", "v3_100")
        cand_src = self.v3_snapshot(self.root / "cand-v3-src", "v3_101")
        pages = self.root / "v3-pages.tar"
        subprocess.run(["tar", "-C", cand_src, "-cf", pages, "pages"], check=True)
        candidate = self.root / "cand-v3"
        candidate.mkdir()
        shutil.copyfile(cand_src / "index.json", candidate / "index.json")
        shutil.copyfile(cand_src / "index.json.minisig", candidate / "index.json.minisig")

        self.assertFalse(live.assemble(self.site, candidate, pages, self.v3_key, self.verifier, schema=3))
        staged = self.site / "v3"
        verified = live.verify(staged, self.v3_key, self.verifier, schema=3)
        self.assertEqual(verified.serial, 101)
        self.assertEqual(verified.body, V3_BODIES["v3_101"])
        with self.live_from({2: live_v2, 3: live_v3}), patch.object(live, "read_deployed", return_value=None):
            guarded = live.guard_deploy(staged, self.v3_key, self.verifier, carried=False, schema=3)
            self.assertEqual(guarded.serial, 101)

        mixed = self.root / "mixed-v3"
        mixed.mkdir()
        (mixed / live.BUNDLE).write_bytes((live_v3 / "index.json.minisig").read_bytes() + V3_BODIES["v3_101"])
        served = iter([live_v3, mixed, staged])
        current = [next(served)]
        waits = []

        def pause(seconds):
            waits.append(seconds)
            current[0] = next(served, current[0])

        def download(name, file, _limit, schema=2):
            self.assertEqual(schema, 3)
            shutil.copyfile(current[0] / name, file)
            return True

        with patch.object(live, "download", side_effect=download):
            live.confirm_live(staged, self.v3_key, self.verifier, pause, schema=3)
            self.assertEqual(len(waits), 2)
            current[0] = mixed
            with self.assertRaisesRegex(ValueError, "LIVE_V3_NOT_DEPLOYED"):
                live.confirm_live(staged, self.v3_key, self.verifier, lambda _seconds: None, schema=3)

    def test_domain_separation_rejects_cross_schema_trusted_comments(self):
        wrong_domain = self.v3_snapshot(self.root / "v3-wrong-domain", "v3_wrong_domain")
        signed_as_v3 = self.v3_snapshot(self.root / "v2-signed-as-v3", "v2_signed_as_v3")
        with self.assertRaisesRegex(ValueError, "trusted comment does not match schema 3"):
            live.verify(wrong_domain, self.v3_key, self.verifier, schema=3)
        with self.assertRaisesRegex(ValueError, "unsupported signed index schema or serial"):
            live.verify(wrong_domain, self.v3_key, self.verifier, schema=2)
        with self.assertRaisesRegex(ValueError, "refusing v3 signature on v2 index"):
            live.verify(signed_as_v3, self.v3_key, self.verifier, schema=2)
        with self.assertRaisesRegex(ValueError, "unsupported signed index schema or serial"):
            live.verify(signed_as_v3, self.v3_key, self.verifier, schema=3)

    def test_schema_build_id_and_game_field_enforcement(self):
        self.assertEqual(live.build_game_line("nightly-2026-12-20-0c02067"), "26.3")
        self.assertEqual(live.build_game_line("nightly-26.4-2026-12-20-1a2b3c4"), "26.4")
        self.assertEqual(live.build_game_line("dev-26.4.1-2026-12-20-2b3c4d5"), "26.4.1")
        self.assertEqual(live.build_game_line("26.4.1-0.1.0"), "26.4.1")
        self.assertTrue(live.valid_build_id_v3("99999999999999999999999999.0-0.1.0"))
        self.assertFalse(live.valid_build_id_v2("99999999999999999999999999.0-0.1.0"))
        for bad in ("nightly-026.4-2026-12-20-1a2b3c4", "dev-26.04-2026-12-20-1a2b3c4",
                    "26.4.1.2-0.1.0", "26.4-0.1.0-alpha.1", "nightly-26.4-2026-02-29-1a2b3c4"):
            self.assertIsNone(live.build_game_line(bad), bad)
            self.assertFalse(live.valid_build_id_v3(bad), bad)
            self.assertFalse(live.valid_build_id_v2(bad), bad)

        for variant, schema, pattern in (
            ("v2_versioned_build", 2, "invalid v2 build ID"),
            ("v2_versioned_release", 2, "invalid v2 release fits build ID"),
            ("v2_with_game", 2, "unexpected build game field"),
            ("v3_missing_game", 3, "missing build game"),
            ("v3_mismatch_game", 3, "invalid or mismatched build game"),
            ("v3_legacy_mismatch_game", 3, "invalid or mismatched build game"),
        ):
            snap = self.v3_snapshot(self.root / variant, variant)
            with self.subTest(variant=variant), self.assertRaisesRegex(ValueError, pattern):
                live.verify(snap, self.v3_key, self.verifier, schema=schema)

    def test_v3_initial_bootstrap_enforces_v2_serial_floor(self):
        v2_100 = self.v3_snapshot(self.root / "boot-v2-100", "v2_100")
        v3_101 = self.v3_snapshot(self.root / "boot-v3-101", "v3_101")
        v3_100 = self.v3_snapshot(self.root / "boot-v3-100", "v3_100")
        v3_99 = self.v3_snapshot(self.root / "boot-v3-99", "v3_99")
        env, api = self.deployed_api(keyed=True, has_v3=False)
        run = subprocess.run
        downloads = []

        def run_with_v2_only(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                name = command[command.index("--name") + 1]
                downloads.append(name)
                if name == "v2-snapshot-2":
                    shutil.copytree(v2_100, command[-1])
                    return subprocess.CompletedProcess(command, 0)
                raise subprocess.CalledProcessError(1, command)
            return run(command, **kwargs)

        live_map = {2: v2_100, 3: self.root / "v3-not-published"}
        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              self.live_from(live_map), patch.object(subprocess, "run", side_effect=run_with_v2_only)):
            self.assertEqual(live.guard_deploy(v3_101, self.v3_key, self.verifier, carried=False, schema=3).serial, 101)
            with self.assertRaisesRegex(ValueError, "not ahead of v2 floor"):
                live.guard_deploy(v3_100, self.v3_key, self.verifier, carried=False, schema=3)
            with self.assertRaisesRegex(ValueError, "not ahead of v2 floor"):
                live.guard_deploy(v3_99, self.v3_key, self.verifier, carried=False, schema=3)
        self.assertEqual(downloads, ["v2-snapshot-2", "v2-snapshot-2", "v2-snapshot-2"])

        def run_without_artifacts(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                raise subprocess.CalledProcessError(1, command)
            return run(command, **kwargs)

        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              self.live_from(live_map), patch.object(subprocess, "run", side_effect=run_without_artifacts)):
            with self.assertRaisesRegex(ValueError, "V3_DEPLOYED_SERIAL_UNKNOWN"):
                live.guard_deploy(v3_101, self.v3_key, self.verifier, carried=False, schema=3)

    def test_v3_post_bootstrap_fails_closed_and_supports_carry(self):
        v2_100 = self.v3_snapshot(self.root / "post-v2-100", "v2_100")
        v3_100 = self.v3_snapshot(self.root / "post-v3-100", "v3_100")
        v3_101 = self.v3_snapshot(self.root / "post-v3-101", "v3_101")
        v3_diff = self.v3_snapshot(self.root / "post-v3-diff", "v3_100_different")
        env, api = self.deployed_api(keyed=True, has_v3=True)
        run = subprocess.run

        def run_without_v3_snapshot(command, **kwargs):
            if command[:3] == ["gh", "run", "download"]:
                name = command[command.index("--name") + 1]
                if name == "v2-snapshot-2":
                    shutil.copytree(v2_100, command[-1])
                    return subprocess.CompletedProcess(command, 0)
                raise subprocess.CalledProcessError(1, command)
            return run(command, **kwargs)

        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              self.live_from({2: v2_100, 3: self.root / "v3-missing"}),
              patch.object(subprocess, "run", side_effect=run_without_v3_snapshot)):
            with self.assertRaisesRegex(ValueError, "V3_DEPLOYED_SERIAL_UNKNOWN"):
                live.guard_deploy(v3_101, self.v3_key, self.verifier, carried=False, schema=3)

        api.update(self.record("v3_100", schema=3, body=V3_BODIES["v3_100"]))
        with (patch.dict(os.environ, env), patch.object(live, "gh_api", side_effect=api.__getitem__),
              self.live_from({2: v2_100, 3: v3_100}),
              patch.object(subprocess, "run", side_effect=run_without_v3_snapshot)):
            self.assertEqual(live.guard_deploy(v3_101, self.v3_key, self.verifier, carried=False, schema=3).serial, 101)
            self.assertEqual(live.guard_deploy(v3_100, self.v3_key, self.verifier, carried=True, schema=3).serial, 100)
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_deploy(v3_diff, self.v3_key, self.verifier, carried=True, schema=3)

        with (patch.object(live, "read_live", side_effect=ValueError("live read failed")),
              patch.object(live, "read_deployed", return_value=None)):
            with self.assertRaisesRegex(ValueError, "NO_AUTHENTICATED_V3_SNAPSHOT"):
                live.assemble(self.site, self.root / "none", self.root / "no.tar", self.v3_key, self.verifier, schema=3)

    def _make_cand_and_tar(self, name, variant):
        src = self.v3_snapshot(self.root / f"{name}-src", variant)
        tar = self.root / f"{name}-pages.tar"
        subprocess.run(["tar", "-C", src, "-cf", tar, "pages"], check=True)
        cand = self.root / f"{name}-cand"
        cand.mkdir()
        shutil.copyfile(src / "index.json", cand / "index.json")
        shutil.copyfile(src / "index.json.minisig", cand / "index.json.minisig")
        return cand, tar

    def test_pair_assemble_and_guard_prevent_v2_advancing_ahead_of_v3(self):
        prev_v2 = self.v3_snapshot(self.root / "pair-prev-v2", "v2_99")
        prev_v3 = self.v3_snapshot(self.root / "pair-prev-v3", "v3_99")
        cand_v2_100, tar_v2_100 = self._make_cand_and_tar("p-v2-100", "v2_100")
        cand_v3_100, tar_v3_100 = self._make_cand_and_tar("p-v3-100", "v3_100")
        cand_v3_101, tar_v3_101 = self._make_cand_and_tar("p-v3-101", "v3_101")

        # 1. One-sided failure (F92): fresh v2=100 + failed v3 MUST carry BOTH v2=99 and v3=99.
        with self.live_from({2: prev_v2, 3: prev_v3}), patch.object(live, "read_deployed", return_value=None):
            self.assertTrue(live.assemble_pair(
                self.site, cand_v2_100, tar_v2_100,
                self.root / "missing-v3", self.root / "missing-v3.tar",
                self.v3_key, self.verifier,
            ))
            v2_staged, v3_staged = live.guard_pair(self.site, self.v3_key, self.verifier, carried=True)
            self.assertEqual((v2_staged.serial, v3_staged.serial), (99, 99))

        # 2. Fresh serial mismatch (v2=100, v3=101) carries the prior pair together.
        site_mismatch = self.root / "site-mismatch"
        site_mismatch.mkdir()
        with self.live_from({2: prev_v2, 3: prev_v3}), patch.object(live, "read_deployed", return_value=None):
            self.assertTrue(live.assemble_pair(
                site_mismatch, cand_v2_100, tar_v2_100, cand_v3_101, tar_v3_101, self.v3_key, self.verifier,
            ))
            self.assertEqual(live.verify(site_mismatch / "v2", self.v3_key, self.verifier, schema=2).serial, 99)
            self.assertEqual(live.verify(site_mismatch / "v3", self.v3_key, self.verifier, schema=3).serial, 99)

        # 3. guard_pair rejects site/v2=100 + site/v3=99 under both carried=True and carried=False.
        mixed_site = self.root / "mixed-site"
        mixed_site.mkdir()
        self.v3_snapshot(mixed_site / "v2", "v2_100")
        self.v3_snapshot(mixed_site / "v3", "v3_99")
        with self.live_from({2: prev_v2, 3: prev_v3}), patch.object(live, "read_deployed", return_value=None):
            with self.assertRaisesRegex(ValueError, "v2 ahead of carried v3"):
                live.guard_pair(mixed_site, self.v3_key, self.verifier, carried=True)
            with self.assertRaisesRegex(ValueError, "old or different equal serial"):
                live.guard_pair(mixed_site, self.v3_key, self.verifier, carried=False)
        with self.live_from({}), patch.object(live, "read_deployed", return_value=None):
            with self.assertRaisesRegex(ValueError, "mismatched v2 and v3 serials"):
                live.guard_pair(mixed_site, self.v3_key, self.verifier, carried=False)

        # 4. Initial v3 bootstrap with failed v3 candidate raises NO_AUTHENTICATED_PAIR and stages nothing.
        boot_site = self.root / "boot-site"
        boot_site.mkdir()
        with self.live_from({2: prev_v2, 3: self.root / "no-v3"}), patch.object(live, "read_deployed", return_value=None):
            with self.assertRaisesRegex(ValueError, "NO_AUTHENTICATED_PAIR"):
                live.assemble_pair(
                    boot_site, cand_v2_100, tar_v2_100,
                    self.root / "missing-v3", self.root / "missing-v3.tar",
                    self.v3_key, self.verifier,
                )
        self.assertEqual(list(boot_site.iterdir()), [])

        # 5. Fresh synchronized pair (v2=100, v3=100) stages and guards cleanly via CLI flags too.
        fresh_site = self.root / "fresh-site"
        fresh_site.mkdir()
        gh_out = self.root / "pair.out"
        with (self.live_from({2: prev_v2, 3: prev_v3}), patch.object(live, "read_deployed", return_value=None),
              patch.dict(os.environ, {"GITHUB_OUTPUT": str(gh_out)})):
            with patch("sys.argv", [
                "live.py", "--bot", str(self.verifier), "--key", str(self.v3_key),
                "--assemble-pair", str(fresh_site),
                "--candidate-v2", str(cand_v2_100), "--pages-v2", str(tar_v2_100),
                "--candidate-v3", str(cand_v3_100), "--pages-v3", str(tar_v3_100),
            ]):
                live.main()
            with patch("sys.argv", [
                "live.py", "--bot", str(self.verifier), "--key", str(self.v3_key),
                "--guard-deploy-pair", str(fresh_site),
            ]):
                live.main()
        lines = gh_out.read_text(encoding="utf-8").splitlines()
        self.assertIn("carried=false", lines)
        self.assertTrue(any(line.startswith("record=serial=100 sha256=") for line in lines))
        self.assertTrue(any(line.startswith("record_v3=serial=100 sha256=") for line in lines))

    def test_read_live_uses_signed_bundle_and_bootstraps_from_bundle_404(self):
        # F96: CDN dir has valid index.signed alongside corrupt/missing loose files.
        src = self.v3_snapshot(self.root / "bundle-src", "v3_100")
        bundle_only = self.root / "bundle-only"
        bundle_only.mkdir()
        shutil.copyfile(src / live.BUNDLE, bundle_only / live.BUNDLE)
        (bundle_only / "index.json").write_bytes(b"stale-or-corrupt")
        dest = self.root / "bundle-read"
        dest.mkdir()
        with self.live_from({3: bundle_only}):
            got = live.read_live(dest, self.v3_key, self.verifier, schema=3)
        self.assertIsNotNone(got)
        self.assertEqual(got.serial, 100)
        self.assertEqual(got.body, V3_BODIES["v3_100"])

        # HTTP 404 on index.signed returns None even if loose files exist.
        loose_only = self.root / "loose-only"
        loose_only.mkdir()
        shutil.copyfile(src / "index.json", loose_only / "index.json")
        shutil.copyfile(src / "index.json.minisig", loose_only / "index.json.minisig")
        dest2 = self.root / "bundle-404"
        dest2.mkdir()
        with self.live_from({3: loose_only}):
            self.assertIsNone(live.read_live(dest2, self.v3_key, self.verifier, schema=3))

        # Truncated or CRLF-framed bundle is rejected.
        with self.assertRaisesRegex(ValueError, "fewer than 4 signature lines"):
            live.split_signed_bundle(b"line1\nline2\nline3\n")
        with self.assertRaisesRegex(ValueError, "CR not allowed"):
            live.split_signed_bundle(V3_SIGS["v3_100"].replace("\n", "\r\n").encode("utf-8") + V3_BODIES["v3_100"])

    def test_signature_framing_rejects_missing_lf_crlf_and_wrong_line_count(self):
        # F97: detached .minisig missing terminal LF or using CRLF is rejected by verify() and bundle().
        sig_lf = V3_SIGS["v3_100"].encode("utf-8")
        self.assertEqual(live.parse_signature_framing(sig_lf), live.TRUSTED_COMMENT_V3)
        for label, bad_sig, pattern in (
            ("missing-lf", sig_lf[:-1], "missing terminal LF"),
            ("crlf", sig_lf.replace(b"\n", b"\r\n"), "CR not allowed"),
            ("five-lines", sig_lf + b"extra\n", "expected 4 LF-terminated lines"),
        ):
            with self.subTest(label=label):
                with self.assertRaisesRegex(ValueError, pattern):
                    live.parse_signature_framing(bad_sig)
                snap = self.root / f"framing-{label}"
                snap.mkdir()
                (snap / "index.json").write_bytes(V3_BODIES["v3_100"])
                (snap / "index.json.minisig").write_bytes(bad_sig)
                with self.assertRaisesRegex(ValueError, pattern):
                    live.bundle(snap)
                with self.assertRaises(ValueError):
                    live.verify(snap, self.v3_key, self.verifier, schema=3)

    def test_verify_enforces_launcher_wire_contract_fields(self):
        # F98: full wire validation rejects malformed signed payloads before deploy.
        for variant, pattern in (
            ("v3_bad_generated", "invalid generated timestamp"),
            ("v3_missing_license", "missing required field"),
            ("v3_bad_screenshot", "not content-addressed"),
            ("v3_conflicting_fits", "duplicate or conflicting"),
            ("v3_bad_collection", "at least two members"),
            ("v3_bad_revoked", "invalid revoked reason or date"),
        ):
            snap = self.v3_snapshot(self.root / f"f98-{variant}", variant)
            with self.subTest(variant=variant), self.assertRaisesRegex(ValueError, pattern):
                live.verify(snap, self.v3_key, self.verifier, schema=3)
        self.assertTrue(live._valid_rfc3339_utc("2026-12-20T12:34:56.789+02:00"))
        self.assertFalse(live._valid_rfc3339_utc("2026-12-20T12:34:56"))
        self.assertTrue(live._valid_web_url("https://github.com/a/b", https_only=True))
        self.assertFalse(live._valid_web_url("http://github.com/a/b", https_only=True))
        self.assertFalse(live._valid_web_url("https://user:pass@github.com/a/b", https_only=True))
        self.assertFalse(live._valid_web_url("https://github.com\\a", https_only=True))

    def test_verify_rejects_non_utf8_bom_duplicate_keys_and_v2_null_game(self):
        # F98: match launcher's strict UTF-8, no-BOM, no-duplicate-key, and v2 game-key absence rules.
        valid_v2 = V3_BODIES["v2_100"]
        dup_top = valid_v2.replace(b'"schema": 2,', b'"schema": 2, "schema": 2,', 1)
        dup_nested = valid_v2.replace(b'"id": "26.3-0.1.0",', b'"id": "26.3-0.1.0", "id": "26.3-0.1.0",', 1)
        v2_null_game = _v2_doc(100)
        v2_null_game["builds"][0]["game"] = None
        ok = subprocess.CompletedProcess(["verify-index"], 0)

        def check_payload(label, payload, schema=2):
            snap = self.root / f"f98-strict-{label}"
            snap.mkdir()
            (snap / "index.json").write_bytes(payload)
            (snap / "index.json.minisig").write_text(V3_SIGS["v2_100" if schema == 2 else "v3_100"], encoding="utf-8")
            with patch.object(subprocess, "run", return_value=ok):
                return live.verify(snap, self.v3_key, self.verifier, schema=schema)

        self.assertEqual(check_payload("valid-v2", valid_v2).serial, 100)
        for label, payload, pattern in (
            ("utf16-bom", valid_v2.decode("utf-8").encode("utf-16"), "not valid UTF-8"),
            ("utf8-bom", b"\xef\xbb\xbf" + valid_v2, "UTF-8 BOM"),
            ("dup-top-key", dup_top, "duplicate JSON key"),
            ("dup-nested-key", dup_nested, "duplicate JSON key"),
            ("v2-null-game", _encode(v2_null_game), "unexpected build game field"),
        ):
            with self.subTest(label=label), self.assertRaisesRegex(ValueError, pattern):
                check_payload(label, payload)

    def test_publish_workflow_dual_publishes_v2_and_v3(self):
        workflow = (REPO / ".github/workflows/publish.yml").read_text(encoding="utf-8")
        self.assertIn("-t 'Sunrise mod registry v2'", workflow)
        self.assertIn("-t 'Sunrise mod registry v3'", workflow)
        self.assertIn("--assemble-pair site", workflow)
        self.assertIn("--guard-deploy-pair site", workflow)
        self.assertNotIn("--assemble site", workflow)
        self.assertNotIn("--guard-deploy site/v2", workflow)
        self.assertIn("pair_failed:", workflow)
        self.assertIn("report-pair-failure:", workflow)
        confirm = workflow.split("\n  confirm-live:\n", 1)[1].split("\n  record-deployment:\n", 1)[0]
        confirm_steps = confirm.split("\n      - ")
        dl_v2 = next(s for s in confirm_steps if "id: download_v2" in s)
        dl_v3 = next(s for s in confirm_steps if "id: download_v3" in s)
        wait_step = next(s for s in confirm_steps if "Wait until the site serves the deployed signed indexes" in s)
        self.assertIn("continue-on-error: true", dl_v2)
        self.assertIn("continue-on-error: true", dl_v3)
        self.assertIn("if: always() && !cancelled() && needs.stage.outputs.snapshot_v3 != ''", dl_v3)
        self.assertIn("if: always() && !cancelled()", wait_step)
        self.assertIn("DL_V2: ${{ steps.download_v2.outcome }}", wait_step)
        self.assertIn("DL_V3: ${{ steps.download_v3.outcome }}", wait_step)
        wait_run = wait_step.split("run: |\n", 1)[1]
        self.assertNotIn("${{", wait_run)
        self.assertIn("--schema 2 --bot \"$verifier\" --confirm-live deployed-v2 || rc_v2=$?", wait_run)
        self.assertIn("--schema 3 --bot \"$verifier\" --confirm-live deployed-v3 || rc_v3=$?", wait_run)
        self.assertIn("Failed to download v2 snapshot artifact", wait_run)
        self.assertIn("Failed to download v3 snapshot artifact", wait_run)
        record = workflow.split("\n  record-deployment:\n", 1)[1].split("\n  report-pair-failure:\n", 1)[0]
        self.assertIn("context=registry-v2/deployed", record)
        self.assertIn("context=registry-v3/deployed", record)
        self.assertIn("|| rc_v2=$?", record)
        self.assertIn("|| rc_v3=$?", record)
        for job in ("sign", "stage"):
            self.assertIn('live.py --publishable "$GITHUB_SHA"', workflow.split(f"\n  {job}:\n", 1)[1].split("\n\n", 1)[0])


if __name__ == "__main__":
    unittest.main()
