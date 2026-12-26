import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import path from "node:path";

test("MobileShell green dot strictly checks authDiagnostics.sessionValid (never Firebase-only)", () => {
  const src = fs.readFileSync(
    path.resolve("src/components/mobile/MobileShell.tsx"),
    "utf8"
  );
  assert.match(
    src,
    /const\s+ytMusicConnected\s*=\s*Boolean\(props\.authDiagnostics\?\.sessionValid\)/
  );
  assert.match(src, /\{ytMusicConnected\s*&&\s*\(/);
  assert.doesNotMatch(
    src,
    /const\s+isAuthenticated\s*=\s*Boolean\(\s*props\.authDiagnostics\?\.sessionValid\s*\|\|\s*props\.firebaseUser/
  );
});

test("App.tsx enforces monotonic homeEpochRef against stale Home responses", () => {
  const src = fs.readFileSync(path.resolve("src/App.tsx"), "utf8");
  assert.match(src, /const\s+homeEpochRef\s*=\s*useRef\(0\)/);
  assert.match(src, /incomingEpoch\s*<\s*homeEpochRef\.current/);
});

test("SearchBrowseView scopes feedCache key by account instead of bare 'home'", () => {
  const src = fs.readFileSync(
    path.resolve("src/components/SearchBrowseView.tsx"),
    "utf8"
  );
  assert.match(src, /const\s+cacheKey\s*=\s*`\$\{/);
  assert.doesNotMatch(src, /feedCache\.set\("home"/);
  assert.doesNotMatch(src, /feedCache\.get\(mode\)/);
});

test("AuthModal clearly separates Connect YouTube Music from Cloud Preferences Sync (Optional)", () => {
  const src = fs.readFileSync(
    path.resolve("src/components/AuthModal.tsx"),
    "utf8"
  );
  assert.match(src, /Connect YouTube Music/);
  assert.match(src, /Cloud Preferences Sync \(Optional\)/);
  assert.match(src, /Does not sync YouTube Music library or history/);
});

test("dist/ contains zero localhost:1420 dev URLs when built", () => {
  const indexDir = path.resolve("dist/assets");
  if (!fs.existsSync(indexDir)) return;
  for (const file of fs.readdirSync(indexDir)) {
    const content = fs.readFileSync(path.join(indexDir, file), "utf8");
    assert.ok(
      !content.includes("localhost:1420") && !content.includes("127.0.0.1:1420"),
      `Found dev URL inside dist/assets/${file}`
    );
  }
});

test("MobileExplore uses personalized Explore endpoint and App reconciles missed events on resume", () => {
  const mobileHome = fs.readFileSync(
    path.resolve("src/components/mobile/MobileHome.tsx"),
    "utf8"
  );
  assert.match(mobileHome, /\.explorePersonalized\(\)/);
  assert.doesNotMatch(mobileHome, /\.exploreFeed\(\)/);

  const appSrc = fs.readFileSync(path.resolve("src/App.tsx"), "utf8");
  assert.match(appSrc, /__SANJEVIBE_ON_RESUME__/);
  assert.match(appSrc, /visibilitychange/);

  const mobileDiag = fs.readFileSync(
    path.resolve("src/components/mobile/MobileSettingsSubviews.tsx"),
    "utf8"
  );
  assert.match(mobileDiag, /Sync &amp; Mix Diagnostics/);
  assert.match(mobileDiag, /rdmmCount/);

  const mobileQueue = fs.readFileSync(
    path.resolve("src/components/mobile/MobileNowPlaying.tsx"),
    "utf8"
  );
  assert.match(mobileQueue, /playback\.mixTitle/);
  assert.match(mobileQueue, /playback\.mixSubtitle/);

  const desktopQueue = fs.readFileSync(
    path.resolve("src/components/SearchBrowseView.tsx"),
    "utf8"
  );
  assert.match(desktopQueue, /mixTitle/);
  assert.match(desktopQueue, /mixSubtitle/);
});
