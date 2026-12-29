#!/usr/bin/env python3
"""Regression tests for scripts/classify-release.py."""

import importlib.util
import pathlib
import unittest

MOD_PATH = pathlib.Path(__file__).with_name("classify-release.py")
SPEC = importlib.util.spec_from_file_location("classify_release", MOD_PATH)
assert SPEC and SPEC.loader
MOD = importlib.util.module_from_spec(SPEC)
import sys
sys.modules[SPEC.name] = MOD
SPEC.loader.exec_module(MOD)


class ReleaseClassifierTest(unittest.TestCase):
    def test_stable_tags(self) -> None:
        for tag, ver in [("v2.0.0", "2.0.0"), ("v2.0.1", "2.0.1"), ("v2.1.0", "2.1.0")]:
            cls = MOD.evaluate_release(tag, mode="stable", package_version=ver)
            self.assertEqual(cls.channel, "stable")
            self.assertEqual(cls.base_version, ver)
            self.assertFalse(cls.prerelease)
            self.assertEqual(cls.make_latest, "true")
            self.assertTrue(cls.should_publish)

    def test_alpha_beta_rc_tags_never_become_latest_stable(self) -> None:
        for tag, kind in [
            ("v2.0.0-alpha.1", "alpha"),
            ("v2.0.0-beta.1", "beta"),
            ("v2.0.0-rc1", "rc"),
            ("v2.0.0-rc2", "rc"),
            ("v2.0.0-rc.3", "rc"),
        ]:
            cls = MOD.evaluate_release(tag, mode="prerelease", package_version="2.0.0")
            self.assertEqual(cls.channel, "prerelease")
            self.assertEqual(cls.prerelease_kind, kind)
            self.assertTrue(cls.prerelease)
            self.assertEqual(cls.make_latest, "false")
            self.assertTrue(cls.should_publish)
            # Refuses stable mode!
            with self.assertRaises(ValueError):
                MOD.evaluate_release(tag, mode="stable", package_version="2.0.0")
            # Tag push auto mode verifies only, NEVER publishes!
            push_cls = MOD.evaluate_release(tag, mode="auto", event_name="push", package_version="2.0.0")
            self.assertFalse(push_cls.should_publish)
            self.assertEqual(push_cls.mode, "verify_only")
            self.assertEqual(push_cls.make_latest, "false")

    def test_stable_tag_rejects_prerelease_mode(self) -> None:
        with self.assertRaises(ValueError):
            MOD.evaluate_release("v2.0.0", mode="prerelease", package_version="2.0.0")

    def test_malformed_versions_rejected(self) -> None:
        for bad in [
            "",
            "2.0.0",
            "v2.0",
            "v02.0.0",
            "v2.0.0-",
            "v2.0.0-rc",
            "v2.0.0-rc0",
            "v2.0.0-draft.1",
            "v2.0.0 ",
            "v2.0.0;rm -rf /",
            "v2.0.0+build.1",
        ]:
            with self.assertRaises(ValueError, msg=f"expected rejection for {bad!r}"):
                MOD.classify_tag(bad)

    def test_verify_only_never_publishes(self) -> None:
        for tag in ["v2.0.0", "v2.0.0-rc2"]:
            cls = MOD.evaluate_release(tag, mode="verify_only", package_version="2.0.0")
            self.assertFalse(cls.should_publish)
            self.assertEqual(cls.make_latest, "false")

    def test_existing_assets_block_overwrite(self) -> None:
        with self.assertRaises(ValueError):
            MOD.evaluate_release(
                "v2.0.0-rc1",
                mode="prerelease",
                package_version="2.0.0",
                existing_release_assets=["SanjeVibe-v2.0.0-rc1-android.apk"],
            )
        # Verify-only is still allowed when assets already exist
        cls = MOD.evaluate_release(
            "v2.0.0-rc1",
            mode="verify_only",
            package_version="2.0.0",
            existing_release_assets=["SanjeVibe-v2.0.0-rc1-android.apk"],
        )
        self.assertFalse(cls.should_publish)

    def test_tag_and_commit_mismatch_rejected(self) -> None:
        with self.assertRaises(ValueError):
            MOD.evaluate_release(
                "v2.0.0-rc2",
                mode="prerelease",
                package_version="2.0.0",
                tag_commit="1c2394fc45e1136487278b85eec0e9b7956be81a",
                checkout_commit="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            )
        with self.assertRaises(ValueError):
            MOD.evaluate_release(
                "v2.0.0-rc2",
                mode="prerelease",
                package_version="2.0.0",
                expected_commit="bbbbbbb",
                checkout_commit="1c2394fc45e1136487278b85eec0e9b7956be81a",
            )

    def test_package_version_mismatch_and_version_code(self) -> None:
        with self.assertRaises(ValueError):
            MOD.evaluate_release("v2.0.1", mode="verify_only", package_version="2.0.0")
        with self.assertRaises(ValueError):
            MOD.evaluate_release("v2.0.0-rc2", mode="verify_only", version_code=21, min_version_code=21)
        cls = MOD.evaluate_release("v2.0.0-rc2", mode="verify_only", version_code=22, min_version_code=21)
        self.assertEqual(cls.base_version, "2.0.0")

    def test_failed_or_cancelled_platform_blocks_publish(self) -> None:
        cls = MOD.evaluate_release("v2.0.0", mode="stable", package_version="2.0.0")
        self.assertTrue(
            MOD.can_publish_release(
                cls,
                {"macos": "success", "windows": "success", "android": "success", "ios": "failure"},
            )
        )
        self.assertFalse(
            MOD.can_publish_release(
                cls,
                {"macos": "success", "windows": "cancelled", "android": "success"},
            )
        )
        self.assertFalse(
            MOD.can_publish_release(
                cls,
                {"macos": "success", "windows": "success", "android": "failure"},
            )
        )


if __name__ == "__main__":
    unittest.main()
