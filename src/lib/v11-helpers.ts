// SPDX-License-Identifier: GPL-3.0-only
// Pure helpers for SanjeVibe v1.1.0 features (queue DnD, library search/sort, CSV import, What's New).

export type LibraryFilter = "all" | "liked" | "playlists" | "downloads";
export type LibrarySort = "recent" | "az" | "artist";

export interface LibraryTrackLike<TSong extends { id: string; title: string; artist: string } = { id: string; title: string; artist: string }> {
  song: TSong;
  liked: boolean;
  playCount: number;
  lastPlayed?: string | null;
  lastPlayedAt?: number;
}

export interface PlaylistLike {
  id: number;
  name: string;
  trackIds: string[];
  createdAt?: string | number;
}

export interface CsvImportEntry {
  title: string;
  artist: string;
  album?: string;
}

export interface ReleaseSummary {
  tag: string;
  name: string;
  publishedAt: string;
  url: string;
  highlights: string[];
  assetCount: number;
}

/**
 * Reorder an item in an array from `fromIndex` to `toIndex`, returning a new array.
 */
export function reorderQueueItems<T>(items: readonly T[], fromIndex: number, toIndex: number): T[] {
  if (
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= items.length ||
    toIndex >= items.length ||
    fromIndex === toIndex
  ) {
    return [...items];
  }
  const next = [...items];
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return next;
}

const LIBRARY_COLLATOR = new Intl.Collator();

/**
 * Filter and sort library tracks for the inline "Search in Your Library" bar.
 */
export function filterAndSortLibraryTracks<T extends LibraryTrackLike>(
  tracks: readonly T[],
  query: string,
  filter: LibraryFilter,
  sort: LibrarySort,
  downloadedIds?: ReadonlySet<string>
): T[] {
  const q = query.trim().toLowerCase();
  const filtered = tracks.filter((t) => {
    if (filter === "liked" && !t.liked) return false;
    if (filter === "downloads" && downloadedIds && !downloadedIds.has(t.song.id)) return false;
    if (!q) return true;
    return (
      t.song.title.toLowerCase().includes(q) ||
      t.song.artist.toLowerCase().includes(q)
    );
  });

  if (sort === "az") {
    filtered.sort((a, b) => LIBRARY_COLLATOR.compare(a.song.title, b.song.title));
  } else if (sort === "artist") {
    filtered.sort((a, b) => {
      const cmp = LIBRARY_COLLATOR.compare(a.song.artist, b.song.artist);
      return cmp !== 0 ? cmp : LIBRARY_COLLATOR.compare(a.song.title, b.song.title);
    });
  } else {
    const timestamps = new Map<T, number>();
    for (const t of filtered) {
      timestamps.set(
        t,
        t.lastPlayedAt ?? (t.lastPlayed ? Date.parse(t.lastPlayed) || 0 : 0)
      );
    }
    filtered.sort((a, b) => (timestamps.get(b) ?? 0) - (timestamps.get(a) ?? 0));
  }
  return filtered;
}

/**
 * Filter and sort playlists by query and sort order.
 */
export function filterAndSortPlaylists<T extends PlaylistLike>(
  playlists: readonly T[],
  query: string,
  sort: LibrarySort
): T[] {
  const q = query.trim().toLowerCase();
  const filtered = q
    ? playlists.filter((p) => p.name.toLowerCase().includes(q))
    : [...playlists];

  if (sort === "az" || sort === "artist") {
    filtered.sort((a, b) => LIBRARY_COLLATOR.compare(a.name, b.name));
  } else {
    const timestamps = new Map<T, number>();
    for (const p of filtered) {
      timestamps.set(
        p,
        typeof p.createdAt === "number"
          ? p.createdAt
          : p.createdAt
          ? Date.parse(p.createdAt) || p.id
          : p.id
      );
    }
    filtered.sort((a, b) => (timestamps.get(b) ?? 0) - (timestamps.get(a) ?? 0));
  }
  return filtered;
}

function splitCsvRow(line: string): string[] {
  const cells: string[] = [];
  let cur = "";
  let inQuotes = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (ch === '"') {
      if (inQuotes && line[i + 1] === '"') {
        cur += '"';
        i++;
      } else {
        inQuotes = !inQuotes;
      }
    } else if (ch === "," && !inQuotes) {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  cells.push(cur.trim());
  return cells;
}

/**
 * Parse a Spotify / Exportify / Apple Music / generic CSV playlist export into deduplicated entries.
 */
export function parseSpotifyCsv(csvText: string): CsvImportEntry[] {
  const cleaned = csvText.replace(/^\uFEFF/, "").trim();
  if (!cleaned) return [];

  const lines = cleaned.split(/\r?\n/).filter((l) => l.trim().length > 0);
  if (lines.length < 2) return [];

  const headers = splitCsvRow(lines[0]).map((h) => h.toLowerCase());
  const titleIdx = headers.findIndex((h) =>
    ["track name", "title", "song", "name", "track"].includes(h)
  );
  const artistIdx = headers.findIndex((h) =>
    ["artist name(s)", "artist names", "artist name", "artist", "artists"].includes(h)
  );
  const albumIdx = headers.findIndex((h) => ["album name", "album"].includes(h));

  if (titleIdx === -1 || artistIdx === -1) {
    return [];
  }

  const seen = new Set<string>();
  const entries: CsvImportEntry[] = [];
  for (let i = 1; i < lines.length; i++) {
    const cols = splitCsvRow(lines[i]);
    const title = (cols[titleIdx] ?? "").trim();
    const rawArtist = (cols[artistIdx] ?? "").trim();
    // Exportify uses semicolon-separated artists; normalize gently for search
    const artist = rawArtist.replace(/\s*;\s*/g, ", ");
    const album = albumIdx >= 0 ? (cols[albumIdx] ?? "").trim() || undefined : undefined;
    if (!title || !artist) continue;
    const key = `${title.toLowerCase()}::${artist.toLowerCase()}`;
    if (seen.has(key)) continue;
    seen.add(key);
    entries.push({ title, artist, album });
  }
  return entries;
}

/**
 * Parse public GitHub Releases API JSON into concise ReleaseSummary entries.
 */
export function parseGithubReleases(raw: unknown): ReleaseSummary[] {
  if (!Array.isArray(raw)) return [];
  const out: ReleaseSummary[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const rec = item as Record<string, unknown>;
    if (rec.draft === true) continue;
    const tag = typeof rec.tag_name === "string" ? rec.tag_name : "";
    const name = typeof rec.name === "string" && rec.name ? rec.name : tag;
    const url = typeof rec.html_url === "string" ? rec.html_url : "";
    const publishedAt =
      typeof rec.published_at === "string" ? rec.published_at.slice(0, 10) : "";
    const body = typeof rec.body === "string" ? rec.body : "";
    const assets = Array.isArray(rec.assets) ? rec.assets : [];
    const highlights = body
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter((l) => l.startsWith("- ") || l.startsWith("* "))
      .map((l) => l.slice(2).replace(/\*\*/g, "").trim())
      .filter(Boolean)
      .slice(0, 4);
    if (!tag || !url) continue;
    out.push({
      tag,
      name,
      publishedAt,
      url,
      highlights,
      assetCount: assets.length,
    });
  }
  return out;
}
