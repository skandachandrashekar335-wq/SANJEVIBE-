"""Generate the public AltStore feed from the actual unsigned iOS release."""
import json
import plistlib
import re
import sys
import zipfile
from pathlib import Path


def prepare(directory, tag):
    version = json.loads(Path("package.json").read_text())["version"]
    if tag != f"v{version}":
        raise ValueError(f"Release tag {tag} does not match package version {version}")
    ipa = directory / f"SanjeVibe-{tag}-ios-unsigned.ipa"
    feed = json.loads(Path("altstore.json").read_text())
    app = feed["apps"][0]
    latest = app["versions"][0]
    if latest["version"] != version or not latest["downloadURL"].endswith(f"/{tag}/{ipa.name}"):
        raise ValueError("Update the AltStore version and download URL before releasing")
    with zipfile.ZipFile(ipa) as archive:
        entries = [name for name in archive.namelist()
                   if re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", name)]
        if len(entries) != 1:
            raise ValueError("Expected exactly one application in the IPA")
        info = plistlib.loads(archive.read(entries[0]))
        if (info["CFBundleIdentifier"] != app["bundleIdentifier"]
                or info["CFBundleShortVersionString"] != version):
            raise ValueError("IPA bundle identifier or version does not match AltStore")
        binary = entries[0].removesuffix("Info.plist") + info["CFBundleExecutable"]
        if not archive.getinfo(binary).file_size or archive.testzip() is not None:
            raise ValueError("Invalid IPA contents")
    latest["size"] = ipa.stat().st_size
    (directory / "altstore.json").write_text(json.dumps(feed, indent=2, ensure_ascii=False) + "\n")
    print(f"Verified {ipa.name} ({latest['size']} bytes)")


if __name__ == "__main__":
    prepare(Path(sys.argv[1]), sys.argv[2])
