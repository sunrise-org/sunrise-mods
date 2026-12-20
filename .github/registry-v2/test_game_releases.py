#!/usr/bin/env python3
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("game_releases.py")


class GameReleases(unittest.TestCase):
    def write(self, pages):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        file = Path(folder.name) / "github/repos/sunrise-org/sunrise/releases"
        run = subprocess.run([sys.executable, "-I", SCRIPT, file], input=json.dumps(pages), text=True,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        return run, file

    def test_every_page_is_one_list_without_the_draft(self):
        stable = {"tag_name": "26.3-0.1.0", "draft": False, "prerelease": False, "assets": [{"name": "sdk.json"}]}
        draft = {"tag_name": "dev-next", "draft": True, "prerelease": True, "assets": []}
        dev = {"tag_name": "dev-7", "draft": False, "prerelease": True, "assets": []}
        run, file = self.write([[stable, draft], [dev]])
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(json.loads(file.read_text()), [stable, dev])

    def test_multiline_releases_across_pages_flatten_without_drafts(self):
        stable_263 = {"tag_name": "26.3-0.1.0", "draft": False, "prerelease": False, "assets": [{"name": "sdk.json"}]}
        draft_264 = {"tag_name": "26.4-0.2.0", "draft": True, "prerelease": False, "assets": [{"name": "sdk.json"}]}
        stable_264 = {"tag_name": "26.4-0.1.0", "draft": False, "prerelease": False, "assets": [{"name": "sdk.json"}]}
        patch_2641 = {"tag_name": "26.4.1-0.1.0", "draft": False, "prerelease": False, "assets": [{"name": "sdk.json"}]}
        nightly_264 = {"tag_name": "nightly-26.4", "draft": False, "prerelease": True, "assets": [{"name": "sdk.json"}]}
        dev_264 = {"tag_name": "dev-26.4-2026-12-20-1a2b3c4", "draft": False, "prerelease": True, "assets": [{"name": "sdk.json"}]}
        sdk_264 = {"tag_name": "sdk-1a2b3c4d5e6f", "draft": False, "prerelease": True, "assets": [{"name": "sdk.json"}]}
        draft_nightly = {"tag_name": "nightly-26.5", "draft": True, "prerelease": True, "assets": []}
        run, file = self.write([
            [stable_263, draft_264, stable_264],
            [patch_2641, nightly_264],
            [dev_264, sdk_264, draft_nightly],
        ])
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(
            json.loads(file.read_text()),
            [stable_263, stable_264, patch_2641, nightly_264, dev_264, sdk_264],
        )

    def test_nothing_is_written_for_an_empty_list_or_a_release_not_plainly_published(self):
        for pages in ([[]], [[{"tag_name": "dev-8", "draft": True}]], [[{"tag_name": "dev-8", "draft": None}]]):
            run, file = self.write(pages)
            self.assertIn("GAME_RELEASE_LIST_REFUSED", run.stderr)
            self.assertFalse(file.exists())


if __name__ == "__main__":
    unittest.main()
