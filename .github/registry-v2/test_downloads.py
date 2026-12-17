"""downloads.py's pure part: which projects and collections have a counter, and their address."""
import tempfile
import unittest
from pathlib import Path

import downloads

BASE = "https://github.com/sunrise-org/sunrise-mods/releases/download/install-counters"


class Downloads(unittest.TestCase):
    def test_each_project_and_collection_with_a_counter_gets_its_installs(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for path in ["registry/projects/0NGqlII7", "registry/projects/M8bq6zGg",
                         "registry/projects/not-an-id", "registry/collections/4pggl9jF"]:
                (root / path).mkdir(parents=True)
            counts = {"project-0NGqlII7": 42, "collection-4pggl9jF": 12, "project-not-an-id": 9,
                      # A project's counter never counts for a collection of the same id.
                      "project-4pggl9jF": 99}
            found = downloads.installs(root, "sunrise-org/sunrise-mods", counts)
            self.assertEqual(found, {
                "projects": {"0NGqlII7": {"installs": 42, "counter": f"{BASE}/project-0NGqlII7"}},
                "collections": {"4pggl9jF": {"installs": 12, "counter": f"{BASE}/collection-4pggl9jF"}},
            })

    def test_a_checkout_without_collections_still_counts_projects(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "registry/projects/0NGqlII7").mkdir(parents=True)
            found = downloads.installs(root, "o/r", {"project-0NGqlII7": 0})
            self.assertEqual(found["projects"]["0NGqlII7"]["installs"], 0)
            self.assertEqual(found["collections"], {})


if __name__ == "__main__":
    unittest.main()
