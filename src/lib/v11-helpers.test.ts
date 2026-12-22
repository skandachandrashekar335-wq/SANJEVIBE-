import assert from "node:assert/strict";
import test from "node:test";
import {
  filterAndSortLibraryTracks,
  filterAndSortPlaylists,
  parseGithubReleases,
  parseSpotifyCsv,
  reorderQueueItems,
} from "./v11-helpers.ts";

test("reorderQueueItems moves element cleanly without mutating original", () => {
  const input = ["a", "b", "c", "d"];
  assert.deepEqual(reorderQueueItems(input, 0, 2), ["b", "c", "a", "d"]);
  assert.deepEqual(reorderQueueItems(input, 3, 1), ["a", "d", "b", "c"]);
  assert.deepEqual(reorderQueueItems(input, 1, 1), ["a", "b", "c", "d"]);
  assert.deepEqual(input, ["a", "b", "c", "d"]);
});

test("filterAndSortLibraryTracks filters by liked, downloads, query, and sorts", () => {
  const tracks = [
    {
      song: { id: "1", title: "Zebra", artist: "Bala", album: "One" },
      liked: true,
      playCount: 3,
      lastPlayedAt: 100,
    },
    {
      song: { id: "2", title: "Alpha", artist: "Anirudh", album: "Two" },
      liked: false,
      playCount: 1,
      lastPlayedAt: 300,
    },
    {
      song: { id: "3", title: "Mango", artist: "AR Rahman", album: "Three" },
      liked: true,
      playCount: 5,
      lastPlayedAt: 200,
    },
  ];
  const dl = new Set(["2", "3"]);

  assert.deepEqual(
    filterAndSortLibraryTracks(tracks, "", "all", "az", dl).map((t) => t.song.id),
    ["2", "3", "1"]
  );
  assert.deepEqual(
    filterAndSortLibraryTracks(tracks, "", "liked", "recent", dl).map((t) => t.song.id),
    ["3", "1"]
  );
  assert.deepEqual(
    filterAndSortLibraryTracks(tracks, "anirudh", "downloads", "recent", dl).map((t) => t.song.id),
    ["2"]
  );
});

test("filterAndSortPlaylists filters by name and sorts", () => {
  const pls = [
    { id: 1, name: "Chill", trackIds: ["a"], createdAt: 10 },
    { id: 2, name: "Workout", trackIds: ["b"], createdAt: 30 },
    { id: 3, name: "Ambient", trackIds: [], createdAt: 20 },
  ];
  assert.deepEqual(
    filterAndSortPlaylists(pls, "", "az").map((p) => p.name),
    ["Ambient", "Chill", "Workout"]
  );
  assert.deepEqual(
    filterAndSortPlaylists(pls, "work", "recent").map((p) => p.name),
    ["Workout"]
  );
});

test("parseSpotifyCsv parses Exportify quoted rows and deduplicates", () => {
  const csv = `\uFEFF"Track Name","Artist Name(s)","Album Name"\n"Katchi Sera","Sai Abhyankkar","Katchi Sera"\n"Oorum Blood","Sai Abhyankkar; Paal Dabba","Dude"\n"Katchi Sera","Sai Abhyankkar","Katchi Sera"\n`;
  const parsed = parseSpotifyCsv(csv);
  assert.equal(parsed.length, 2);
  assert.deepEqual(parsed[0], {
    title: "Katchi Sera",
    artist: "Sai Abhyankkar",
    album: "Katchi Sera",
  });
  assert.deepEqual(parsed[1], {
    title: "Oorum Blood",
    artist: "Sai Abhyankkar, Paal Dabba",
    album: "Dude",
  });
});

test("parseGithubReleases skips drafts and extracts highlights", () => {
  const rels = parseGithubReleases([
    {
      draft: true,
      tag_name: "v1.2.0",
      html_url: "https://example.com/1",
      body: "- Hidden",
      assets: [],
    },
    {
      draft: false,
      tag_name: "v1.1.0",
      name: "SanjeVibe v1.1.0",
      published_at: "2026-12-22T05:00:00Z",
      html_url: "https://github.com/skandachandrashekar335-wq/SANJEVIBE-/releases/tag/v1.1.0",
      body: "- **Signed Android APK**\n- **Library search & sort**",
      assets: [{}, {}],
    },
  ]);
  assert.equal(rels.length, 1);
  assert.equal(rels[0].tag, "v1.1.0");
  assert.equal(rels[0].assetCount, 2);
  assert.deepEqual(rels[0].highlights, [
    "Signed Android APK",
    "Library search & sort",
  ]);
});
