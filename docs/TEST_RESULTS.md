# Test Results — SanjeVibe v1.8.1

All results below reflect commands actually executed during the `v1.8.1` release cycle on branch `feat/v1.8.1-reliability-perf-polish`.

## Automated Verification Matrix

| Check | Result | Notes |
| --- | --- | --- |
| `npm run build` (`tsc && vite build`) | **PASS** | Zero TypeScript errors; built in `978 ms` |
| `node --experimental-strip-types --test src/lib/*.test.ts` | **PASS** | `20/20` passed (`113 ms`) |
| `python3 scripts/configure-android-release.py --self-test` | **PASS** | Idempotency, multi-origin cookies, `onResume()`, `allowBackup="false"` verified |
| `python3 scripts/test_altstore.py` | **PASS** | `1/1` passed (`0.001 s`) |
| `cargo test --locked --workspace` | **PASS** | `122/122` passed (`107` core lib, `2` `mock_innertube_e2e` in `0.05 s`, `1` `perf_bench`, `3` `perf_latency`, `6` `regression_shield`, `3` `sanjevibe-desktop`) |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | **PASS** | Zero warnings |
| `cargo run --locked -p sanjevibe-desktop -- --self-check` | **PASS** | `{"ok":true,"thumbCacheSelfCheck":true,"atomicSessionOverwrite":true,"clientIsolation":"VISIONOS/WEB_REMIX","tasteEngineReset":true}` |
| `npm audit --omit=dev` | **PASS** | `0` vulnerabilities |
| `git diff --check` | **PASS** | Clean |

## Platform & Hardware Status

| Platform | Verification Type | Status |
| --- | --- | --- |
| macOS Apple Silicon (`arm64`) | Native release `.app` build + ad-hoc `codesign` + `--self-check` + CI `.dmg` | Verified locally and in CI |
| Windows (`x64`) | Native `windows-latest` CI build (`.msi`/`.exe`) + Rust workspace tests + `--self-check` | CI verified (no physical Windows PC available) |
| Android (`arm64-v8a` + `armeabi-v7a`, `vc19`) | Signed APK (`v2`/`v3`, `16 KB` ELF) + API 34 & API 35 emulator smoke tests | CI/emulator verified |
| Samsung Galaxy A73 (`R5CT42Y701R`) | Physical USB device test | **NOT TESTED** (`adb devices -l` empty during session) |
| iOS (`arm64` unsigned `.ipa`) | CI `macos-15` archive + `scripts/prepare-altstore.py` bundle/plist/size check | CI metadata verified (no physical iPhone sideload test in session) |
