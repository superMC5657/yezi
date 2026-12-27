"""Offline contract tests for the GitHub metadata collector and replay comparison."""
import importlib
import unittest
from unittest.mock import patch

collector = importlib.import_module("collect-release-corpus")
diff = importlib.import_module("diff-release-decisions")


def page(name, more=False, release_id="42"):
    return {
        "nameWithOwner": "org/release",
        "isPrivate": False,
        "release": {
            "tagName": "v2",
            "id": release_id,
            "isDraft": False,
            "isPrerelease": False,
            "publishedAt": "2026-01-01T00:00:00Z",
            "releaseAssets": {
                "nodes": [{"name": name, "size": 1000000}],
                "totalCount": 2,
                "pageInfo": {"hasNextPage": more, "endCursor": "next"},
            },
        },
    }


class CollectorTests(unittest.TestCase):
    def test_pages_are_pinned_to_the_first_release(self):
        with patch.object(collector, "github", return_value={"r": page("A.exe")}) as github:
            result = collector.collect(page("B.exe", True))
        self.assertIn('release(tagName:"v2")', github.call_args.args[0])
        self.assertIn('after:"next"', github.call_args.args[0])
        self.assertEqual(result["assets"], [("A.exe", 1000000), ("B.exe", 1000000)])

    def test_partial_duplicate_or_replaced_assets_are_not_published(self):
        with self.assertRaises(ValueError):
            collector.collect(page("A.exe"))
        for next_page in (page("A.exe"), page("B.exe", release_id="43"), page("B.exe", True)):
            with patch.object(collector, "github", return_value={"r": next_page}):
                with self.assertRaises(ValueError):
                    collector.collect(page("A.exe", True))

    def test_missing_release_and_empty_release_are_distinct(self):
        node = page("A.exe")
        node["release"]["releaseAssets"].update(nodes=[], totalCount=0)
        self.assertEqual(collector.collect(node)["assets"], [])
        node["release"] = None
        self.assertEqual(collector.collect(node)["status"], "no_stable_release")
        node["isPrivate"] = True
        with self.assertRaises(ValueError):
            collector.collect(node)

    def test_new_tag_is_sample_churn_not_a_rule_change(self):
        key = ("org/app", "v1")
        old = {key: ({"a": "setup"}, {"windows": "a"})}
        candidate = ({"a": "portable"}, {})
        changes = list(diff.compare(old, {key: candidate}))
        self.assertEqual([change[0] for change in changes], ["file", "pick"])
        changes = list(diff.compare(old, {("org/app", "v2"): candidate}))
        self.assertEqual([change[0] for change in changes], ["sample", "sample"])


if __name__ == "__main__":
    unittest.main()
