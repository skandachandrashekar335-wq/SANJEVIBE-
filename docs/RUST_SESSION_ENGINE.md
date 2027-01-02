# Rust session engine

This branch builds on the v2 playback branch. It keeps the React layout, Tauri contract, native controls and login bridges. It adds no backend service, ad SDK or telemetry upload. Provider availability and advertising policies remain outside the app's control.

## What changed

- A selection takes the queue lock before changing the playback generation, handing off audio and invalidating prior work. The lock is released before asynchronous loading. The initial request uses 128, 192 or 256 KiB based on measured throughput. A full body returned for a first Range header goes directly to bounded disk streaming. First byte timing on this path measures first nonempty body data, including retries for range reads. It does not measure audible output.
- One Rust planner serves both background and end-of-queue radio. It gathers independent sources concurrently with 2.3 s urgent and 4.8 s background budgets. Eight raw results from one seed source start a 220 ms grace period. Deadline values are tuning parameters. Network timeouts cannot guarantee a playable track. The planner reads indexed preferences and feedback off the async worker, scores outside the queue lock and rechecks exclusions at admission.
- [Lumo](https://github.com/Nagashreeshyl/lumo) inspired the use of overlap as a relevance signal. This implementation gives a small bonus for agreement between distinct candidate sources. A duplicate upload in one list cannot accumulate that bonus. Existing exact-order choices are respected. Exact order now falls back to the second source if no eligible primary result survives. New profiles default to Adaptive Taste Mix. Existing users can select Adaptive Taste Mix in radio settings.
- First sync uses actual likes and history for seeding. A proposed My Mix track cannot become listening evidence just because it appeared. SQLite writes feedback and weights in a single transaction and checks that taste is still empty before seeding. Existing taste data stays intact. Previously inferred events cannot reliably be distinguished from genuine events.
- Home, library and session requests run together. Radio shelves share a separate three-second window. This covers local profile refresh. Firebase backup and cross-device conflict resolution are unchanged.

## Verify before publishing

Run cargo test --locked -p sanjevibe-core, strict Clippy for that package, frontend tests and the production frontend build. Then test the actual candidate on a Galaxy A73 with both a fresh profile and an upgrade. Keep the user's existing data intact. Record device, build SHA, connection, first audible sound, track failures, stalls and peak memory. Separate uncached and cached results. Compare the same tracks on the previous build. Run at least 20 selections per condition and report failures alongside median and p95. Include rapid skips, manual queue insertion, offline recovery, repeat, a locked screen, headset disconnection and account changes. Check that cancelled tracks never play or influence taste. CI and HTTP fixtures cannot establish device latency or personal recommendation quality.

## macOS build cache cleanup

Stop Cargo, Gradle, Android Studio and development servers first. Run these commands at the checkout root on this branch.

```sh
du -hd 1 . | sort -h
work=$(mktemp -d)
rustc --edition=2021 scripts/clean-builds.rs -o "$work/clean-builds" && "$work/clean-builds"
```

Review the preview. To move eligible generated directories into a new folder in your own Mac Trash, run the following in the same shell.

```sh
"$work/clean-builds" --apply
```

The tool only considers ignored untracked Cargo intermediates and Android app build intermediates. It skips common signing and database files. Keep personal files out of build trees. No release bundle directory, source tree, Git history or global Cargo cache is targeted. macOS may restrict access to Trash. A failed rename leaves the original directory in place. Inspect the named SanjeVibe-builds folder in Trash before permanently removing only that folder to reclaim disk space. The next build regenerates the moved outputs. Development builds now use reduced debug info and disable incremental compilation to limit disk growth at the cost of slower rebuilds.

## Repeating Android verification on the rebuild branch

The workspace suite runs on PRs and in the release security job. It now checks out-of-order cancellation, a hanging radio provider, eligibility after exclusions, hardware frame consumption, stalls and sustained playback. A 12-second output watchdog reports an error when a playing hardware deck stops consuming frames. Urgent discovery and its three candidate preparations share one 18-second deadline. These budgets limit failure waits, not typical startup time.

For a signed testing artifact from a clean, current checkout on the Mac with GitHub CLI authenticated, use the following command. Review the branch before authorizing a signing build.

```sh
bash scripts/android-candidate.sh 24
```

The script waits for PR 21 verification, pins the source SHA, dispatches only the existing Android workflow and checks the build and API 34/35 smoke jobs. It downloads the ARM APK and writes a local checksum under Downloads. GitHub Actions artifacts follow the repository access settings. No release or tag is created. The app uses the usual package ID and signing key. Installing it can update an existing installation. Choose a higher Android version code for the subsequent stable release. The script cannot certify physical playback.

Cancellation dispatch and completion durations are relative to the cancellation request. Registered playback workers hold generation-specific tickets until they exit. Background metadata writes are excluded. A missing trace for a selection cancelled before preparation is unavailable, not a latency of zero.
