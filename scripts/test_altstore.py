import json
import plistlib
import runpy
import tempfile
import unittest
import zipfile
from pathlib import Path

prepare = runpy.run_path("scripts/prepare-altstore.py")["prepare"]


class AltStoreTest(unittest.TestCase):
    def test_package_metadata(self):
        app = json.loads(Path("altstore.json").read_text())["apps"][0]
        version = json.loads(Path("package.json").read_text())["version"]
        tag = "v" + version
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            ipa = folder / f"SanjeVibe-{tag}-ios-unsigned.ipa"
            for identifier in ["wrong.bundle", app["bundleIdentifier"]]:
                with zipfile.ZipFile(ipa, "w") as archive:
                    archive.writestr("Payload/Test.app/Info.plist", plistlib.dumps({
                        "CFBundleIdentifier": identifier,
                        "CFBundleShortVersionString": version,
                        "CFBundleExecutable": "Test",
                    }, fmt=plistlib.FMT_BINARY))
                    archive.writestr("Payload/Test.app/Test", b"test fixture")
                if identifier == "wrong.bundle":
                    with self.assertRaises(ValueError):
                        prepare(folder, tag)
                    self.assertFalse((folder / "altstore.json").exists())
            with self.assertRaises(ValueError):
                prepare(folder, "v0.0.0")
            prepare(folder, tag)
            feed = json.loads((folder / "altstore.json").read_text())
            self.assertEqual(feed["apps"][0]["versions"][0]["size"], ipa.stat().st_size)


if __name__ == "__main__":
    unittest.main()
