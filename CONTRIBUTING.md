# Contributing to SanjeVibe

Start with the [desktop setup](README.md#build-from-source). Use guest mode and synthetic test data. Never use production accounts or signing keys for tests.

## Before you open a pull request

1. Search existing issues. Describe the user-visible problem and affected platforms.
2. Fork the repository and create a focused branch from current main.
3. Add a regression test for a fix. For interface work, check keyboard navigation, narrow windows and mobile layouts. Use anonymous screenshots.
4. Run the relevant checks below and describe any checks you could not run.
5. Open a pull request explaining the behavior change, test evidence and any compatibility impact. Leave release version changes to the maintainer.

## Local checks

From the repository root after `npm ci`, run the following in a shell with wildcard expansion.

```sh
npm run build
node --experimental-strip-types --test src/lib/*.test.ts
npm audit --omit=dev
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo run --locked -p sanjevibe-desktop -- --self-check
python3 scripts/configure-android-release.py --self-test
python3 scripts/test_altstore.py
git diff --check
```

For cloud changes, use the isolated demo Firestore emulator setup in [Verify SanjeVibe](.github/workflows/verify.yml). Test owner access, cross-account isolation and invalid data. Emulator results apply to the tested rules file only.

## Where to work

| Area | Starting point |
| --- | --- |
| Desktop and mobile UI | [Components](src/components) |
| TypeScript integrations | [Client library](src/lib) |
| Native commands and windows | [Tauri host](src-tauri/src) |
| Playback, DSP and library | [Rust core](crates/sanjevibe-core/src) |
| Packaging | [Scripts](scripts) and [workflows](.github/workflows) |

## Privacy and security

Use a GitHub noreply commit address if you want to keep your email private. Review staged files before committing. Exclude cookies, credentials, device identifiers, cloud exports and private reports. Follow [SECURITY.md](SECURITY.md) for sensitive issues.

When updating download instructions, match all filenames to the same published release, check signing status and verify the manifest link. Keep the [known issues](docs/KNOWN_ISSUES.md) current.
