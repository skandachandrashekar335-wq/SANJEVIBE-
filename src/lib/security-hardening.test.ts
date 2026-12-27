import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";

test("React IPC contract exposes sanitized AuthViewState without raw cookies", () => {
  const apiSrc = fs.readFileSync(path.resolve("src/lib/sanjevibe-api.ts"), "utf8");
  assert.match(apiSrc, /export interface AuthViewState/);
  assert.doesNotMatch(apiSrc, /setAuthState\s*:/);
  assert.match(apiSrc, /getAuthState:\s*\(\)\s*=>\s*call<AuthViewState>/);

  const libRs = fs.readFileSync(path.resolve("src-tauri/src/lib.rs"), "utf8");
  assert.doesNotMatch(libRs, /async fn set_auth_state/);
  assert.doesNotMatch(libRs, /app\.emit\(AUTH_EVENT_NAME/);
  assert.doesNotMatch(libRs, /app\.emit\(HOME_EVENT_NAME/);
  assert.match(libRs, /app\.emit_to\("main", AUTH_EVENT_NAME/);
  assert.match(libRs, /app\.emit_to\("main", HOME_EVENT_NAME/);
  assert.match(libRs, /\.on_navigation\(is_allowed_signin_url\)/);
});

test("firestore.rules enforces owner-only profile docId, schema keys, and size bounds", () => {
  const rules = fs.readFileSync(path.resolve("firestore.rules"), "utf8");
  assert.match(rules, /docId == 'profile'/);
  assert.match(rules, /request\.auth\.uid == userId/);
  assert.match(rules, /keys\(\)\.hasAll\(/);
  assert.match(rules, /keys\(\)\.hasOnly\(/);
  assert.match(rules, /backupJson\.size\(\) <= 950000/);
  assert.match(rules, /tastePreferencesJson\.size\(\) <= 16384/);
  assert.match(rules, /allow read, write: if false;/);
});

test("Tauri CSP removes unused external script origins and blocks unsafe-eval", () => {
  const conf = JSON.parse(
    fs.readFileSync(path.resolve("src-tauri/tauri.conf.json"), "utf8")
  );
  const csp: string = conf.app.security.csp;
  assert.match(csp, /script-src 'self';/);
  assert.doesNotMatch(csp, /unsafe-eval/);
  assert.doesNotMatch(csp, /apis\.google\.com/);
  assert.match(csp, /object-src 'none'/);
  assert.equal(conf.app.withGlobalTauri, false);
});

test("GitHub Actions workflows enforce fail-closed cargo-audit and env keystore passwords", () => {
  const releaseYml = fs.readFileSync(
    path.resolve(".github/workflows/release.yml"),
    "utf8"
  );
  assert.doesNotMatch(releaseYml, /cargo-audit[\s\S]{0,120}continue-on-error:\s*true/);
  assert.doesNotMatch(releaseYml, /secrets:\s*inherit/);
  assert.match(releaseYml, /trap 'rm -rf "\$STAGE" "\$CERT_PATH" "\$KEYCHAIN_PATH"' EXIT/);

  const androidYml = fs.readFileSync(
    path.resolve(".github/workflows/android-apk.yml"),
    "utf8"
  );
  assert.doesNotMatch(androidYml, /--ks-pass "pass:/);
  assert.match(androidYml, /--ks-pass "env:ANDROID_KEY_PASSWORD"/);
  assert.match(androidYml, /--key-pass "env:ANDROID_KEY_PASSWORD"/);
});

test("No production plaintext session fallback remains in Rust core", () => {
  const coreLib = fs.readFileSync(
    path.resolve("crates/sanjevibe-core/src/lib.rs"),
    "utf8"
  );
  assert.doesNotMatch(coreLib, /save_auth_to_private_file/);
  assert.doesNotMatch(coreLib, /"sqlite-fallback"/);
  const innertubeMod = fs.readFileSync(
    path.resolve("crates/sanjevibe-core/src/innertube/mod.rs"),
    "utf8"
  );
  assert.doesNotMatch(innertubeMod, /save_auth_to_private_file/);
});
