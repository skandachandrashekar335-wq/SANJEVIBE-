#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# Owner-triggered QA only. No release, tag, checkout change or device install.
set -euo pipefail
repo=skandachandrashekar335-wq/SANJEVIBE-
branch=rebuild/rust-session-engine
code=${1:-24}
[[ "$code" =~ ^[1-9][0-9]{0,8}$ ]] || { echo 'Expected positive Android version code'; exit 1; }
cd "$(git rev-parse --show-toplevel)"
sha=$(git rev-parse HEAD)
[[ "$(git branch --show-current)" == "$branch" && -z "$(git status --porcelain)" ]] ||
    { echo 'Use a clean rebuild/rust-session-engine checkout.'; exit 1; }
check_head() {
    [[ "$(gh api "repos/$repo/branches/rebuild%2Frust-session-engine" --jq .commit.sha)" == "$sha" ]] ||
        { echo 'Local and remote revisions differ. Check git status and pull --ff-only.'; exit 1; }
}
check_head
# Refuse a stale green check from a previous commit.
gh pr checks 21 --repo "$repo" --watch --fail-fast
[[ "$(gh pr view 21 --repo "$repo" --json headRefOid --jq .headRefOid)" == "$sha" ]]
checks=$(gh pr checks 21 --repo "$repo" --json name,state --jq '.[] | select(.state == "SUCCESS") | .name')
for name in 'verify' 'Firestore Rules Emulator Tests'; do
    grep -Fxq "$name" <<<"$checks" || { echo "Missing successful job $name"; exit 1; }
done
check_head
runs() {
    gh api "repos/$repo/actions/workflows/android-apk.yml/runs?event=workflow_dispatch&branch=$branch&head_sha=$sha&per_page=50" --jq '.workflow_runs[].id'
}
before=$(runs)
echo "Starting Android QA for $sha (versionCode $code)"
gh workflow run android-apk.yml --repo "$repo" --ref "$branch" -f ref="$sha" -f version_code="$code"
id=''
for attempt in {1..30}; do
    sleep 4
    current=$(runs)
    new=$(comm -13 <(printf '%s\n' "$before" | sort) <(printf '%s\n' "$current" | sort) | sed '/^$/d')
    [[ -n "$new" ]] || continue
    [[ "$new" =~ ^[0-9]+$ ]] || { echo 'Concurrent builds detected. Inspect Actions.'; exit 1; }
    id=$new
    break
done
[[ -n "$id" ]] || { echo 'Could not identify a matching run. Check Actions.'; exit 1; }
echo "https://github.com/$repo/actions/runs/$id"
gh run watch "$id" --repo "$repo" --exit-status --interval 20
jobs=$(gh run view "$id" --repo "$repo" --json jobs --jq '.jobs[] | select(.conclusion == "success") | .name')
for name in 'Build & Statically Verify Android APKs' 'Emulator Smoke Test (API 34)' 'Emulator Smoke Test (API 35)'; do
    grep -Fxq "$name" <<<"$jobs" || { echo "Missing successful job $name"; exit 1; }
done
dest="$HOME/Downloads/SanjeVibe-QA-$id"
mkdir -p "$HOME/Downloads"
mkdir "$dest"
gh run download "$id" --repo "$repo" --name sanjevibe-android --dir "$dest"
cd "$dest"
set -- SanjeVibe-v*-android.apk
[[ $# == 1 && -s "$1" ]]
shasum -a 256 "$1" | tee SHA256SUMS.txt
printf 'Commit %s\nRun %s\nRequested versionCode %s\n' "$sha" "$id" "$code" > BUILD.txt
echo "QA build $dest/$1"
echo 'No installation performed. This signed build uses the normal package ID.'
