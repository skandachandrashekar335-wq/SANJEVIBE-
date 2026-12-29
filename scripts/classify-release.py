#!/usr/bin/env python3
"""Strict semantic-version release classifier and safety validator for GitHub Actions."""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from dataclasses import dataclass
from typing import Iterable, Optional

STABLE_RE = re.compile(r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
PRERELEASE_RE = re.compile(
    r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-(alpha|beta|rc)\.?([1-9]\d*)$"
)
SHA_RE = re.compile(r"^[0-9a-fA-F]{7,40}$")
ALLOWED_MODES = ("verify_only", "prerelease", "stable")


@dataclass(frozen=True)
class ReleaseClassification:
    tag: str
    base_version: str
    channel: str  # "stable" | "prerelease"
    prerelease_kind: str  # "" | "alpha" | "beta" | "rc"
    mode: str  # "verify_only" | "prerelease" | "stable"
    should_publish: bool
    prerelease: bool
    make_latest: str  # "true" | "false"


def classify_tag(tag: str) -> tuple[str, str, str]:
    """Return (channel, base_version, prerelease_kind) or raise ValueError."""
    raw = tag.strip()
    if not raw or raw != tag:
        raise ValueError(f"Malformed release tag (whitespace): {tag!r}")
    m_stable = STABLE_RE.match(raw)
    if m_stable:
        base = ".".join(m_stable.groups())
        return ("stable", base, "")
    m_pre = PRERELEASE_RE.match(raw)
    if m_pre:
        base = ".".join(m_pre.groups()[:3])
        kind = m_pre.group(4)
        return ("prerelease", base, kind)
    raise ValueError(
        f"Invalid release tag {tag!r}. Expected vX.Y.Z or vX.Y.Z-(alpha|beta|rc)[.]N (N>=1, no leading zeros)."
    )


def evaluate_release(
    tag: str,
    mode: str = "verify_only",
    *,
    event_name: str = "workflow_dispatch",
    package_version: Optional[str] = None,
    tag_commit: Optional[str] = None,
    checkout_commit: Optional[str] = None,
    expected_commit: Optional[str] = None,
    existing_release_assets: Optional[Iterable[str]] = None,
    version_code: Optional[int] = None,
    min_version_code: Optional[int] = None,
) -> ReleaseClassification:
    """Validate tag, mode, version parity, commit identity, and overwrite protection."""
    channel, base_version, kind = classify_tag(tag)

    resolved_mode = mode.strip()
    if resolved_mode == "auto":
        if event_name == "push":
            # Tag pushes NEVER auto-publish pre-releases as stable; pre-release tags only verify.
            resolved_mode = "stable" if channel == "stable" else "verify_only"
        else:
            raise ValueError("mode=auto is only permitted for tag push events")

    if resolved_mode not in ALLOWED_MODES:
        raise ValueError(f"Unsupported mode {mode!r}; expected one of {ALLOWED_MODES}")

    if resolved_mode == "stable" and channel != "stable":
        raise ValueError(
            f"Refusing stable publication for non-stable tag {tag!r} (channel={channel})"
        )
    if resolved_mode == "prerelease" and channel != "prerelease":
        raise ValueError(
            f"Refusing pre-release publication for stable tag {tag!r} (channel={channel})"
        )

    if package_version is not None and package_version.strip() != base_version:
        raise ValueError(
            f"package.json version {package_version!r} does not match tag base version {base_version!r}"
        )

    if expected_commit:
        ec = expected_commit.strip().lower()
        if not SHA_RE.match(ec):
            raise ValueError(f"Invalid expected_commit SHA: {expected_commit!r}")
        if checkout_commit and not checkout_commit.strip().lower().startswith(ec):
            raise ValueError(
                f"Checkout commit {checkout_commit!r} does not match expected_commit {expected_commit!r}"
            )
        if tag_commit and not tag_commit.strip().lower().startswith(ec):
            raise ValueError(
                f"Tag commit {tag_commit!r} does not match expected_commit {expected_commit!r}"
            )

    if tag_commit and checkout_commit:
        if tag_commit.strip().lower() != checkout_commit.strip().lower():
            raise ValueError(
                f"Tag commit {tag_commit!r} differs from checkout commit {checkout_commit!r}"
            )

    if version_code is not None:
        if version_code < 1:
            raise ValueError(f"Android version_code must be >= 1, got {version_code}")
        if min_version_code is not None and version_code <= min_version_code:
            raise ValueError(
                f"Android version_code {version_code} must exceed previous minimum {min_version_code}"
            )

    should_publish = resolved_mode in ("prerelease", "stable")
    if should_publish and existing_release_assets is not None:
        existing = [a for a in existing_release_assets if a]
        if existing:
            raise ValueError(
                f"Refusing to overwrite existing release assets for {tag!r}: {', '.join(existing)}"
            )

    prerelease = channel == "prerelease"
    make_latest = "true" if (resolved_mode == "stable" and channel == "stable") else "false"
    return ReleaseClassification(
        tag=tag,
        base_version=base_version,
        channel=channel,
        prerelease_kind=kind,
        mode=resolved_mode,
        should_publish=should_publish,
        prerelease=prerelease,
        make_latest=make_latest,
    )


def can_publish_release(
    classification: ReleaseClassification,
    platform_results: dict[str, str],
    required_platforms: Iterable[str] = ("macos", "windows", "android"),
) -> bool:
    """Only allow publishing when classification permits it and every required build succeeded."""
    if not classification.should_publish:
        return False
    for name in required_platforms:
        if platform_results.get(name) != "success":
            return False
    return True


def write_github_output(cls: ReleaseClassification, output_path: Optional[str]) -> None:
    lines = [
        f"tag={cls.tag}",
        f"base_version={cls.base_version}",
        f"channel={cls.channel}",
        f"prerelease_kind={cls.prerelease_kind}",
        f"mode={cls.mode}",
        f"should_publish={'true' if cls.should_publish else 'false'}",
        f"prerelease={'true' if cls.prerelease else 'false'}",
        f"make_latest={cls.make_latest}",
    ]
    text = "\n".join(lines) + "\n"
    if output_path:
        with open(output_path, "a", encoding="utf-8") as fh:
            fh.write(text)
    else:
        sys.stdout.write(text)


def main(argv: Optional[list[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Validate and classify a SanjeVibe release tag.")
    parser.add_argument("--tag", required=True)
    parser.add_argument("--mode", default="verify_only")
    parser.add_argument("--event", default="workflow_dispatch")
    parser.add_argument("--package-json")
    parser.add_argument("--tag-commit")
    parser.add_argument("--checkout-commit")
    parser.add_argument("--expected-commit")
    parser.add_argument("--existing-assets-json")
    parser.add_argument("--version-code", type=int)
    parser.add_argument("--min-version-code", type=int)
    parser.add_argument("--github-output", default=os.environ.get("GITHUB_OUTPUT"))
    args = parser.parse_args(argv)

    pkg_ver = None
    if args.package_json:
        with open(args.package_json, "r", encoding="utf-8") as fh:
            pkg_ver = json.load(fh)["version"]

    existing = None
    if args.existing_assets_json:
        existing = json.loads(args.existing_assets_json)

    cls = evaluate_release(
        tag=args.tag,
        mode=args.mode,
        event_name=args.event,
        package_version=pkg_ver,
        tag_commit=args.tag_commit or None,
        checkout_commit=args.checkout_commit or None,
        expected_commit=args.expected_commit or None,
        existing_release_assets=existing,
        version_code=args.version_code,
        min_version_code=args.min_version_code,
    )
    write_github_output(cls, args.github_output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
