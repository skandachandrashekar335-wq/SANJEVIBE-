import {
  Activity,
  ArrowLeft,
  Download,
  Heart,
  ListMusic,
  Play,
  Plus,
  Search as SearchIcon,
  ThumbsDown,
  Trash2,
} from "lucide-react";
import { useEffect, useState } from "react";
import {
  formatTime,
  sanjeVibeApi,
  songArtwork,
  type BrowseItem,
  type BrowsePage,
  type BrowseSection,
  type PageRef,
  type PlaylistRecord,
  type SearchFilter,
  type SearchPage,
  type Song,
  type TrackRecord,
} from "../lib/sanjevibe-api";

export type BrowseMode =
  | "home"
  | "explore"
  | "search"
  | "library"
  | "liked"
  | "playlists"
  | "downloads"
  | "queue"
  | "playlist";

interface SearchBrowseViewProps {
  mode: BrowseMode;
  externalSearchQuery: string;
  externalSearchSeq: number;
  likedIds: Set<string>;
  libraryTracks: TrackRecord[];
  downloads: TrackRecord[];
  playlists: PlaylistRecord[];
  queueSongs: Song[];
  queueIndex: number;
  playlistSongs: Song[];
  playlistTitle: string;
  onPlaySongs: (songs: Song[], index: number) => void;
  onToggleLike: (song: Song) => void;
  onDownloadOffline: (song: Song) => void;
  onDislike: (song: Song) => void;
  onAddToPlaylistPrompt: (song: Song) => void;
  onSelectPlaylist: (id: number) => void;
  onCreatePlaylist: (name: string) => void;
  onDeletePlaylist: (id: number) => void;
  onNavigateSearch: () => void;
  onNavigateAutoMix: () => void;
}

const FILTERS: { id: SearchFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "songs", label: "Songs" },
  { id: "albums", label: "Albums" },
  { id: "artists", label: "Artists" },
  { id: "videos", label: "Videos" },
  { id: "playlists", label: "Playlists" },
];

export function SearchBrowseView({
  mode,
  externalSearchQuery,
  externalSearchSeq,
  likedIds,
  libraryTracks,
  downloads,
  playlists,
  queueSongs,
  queueIndex,
  playlistSongs,
  playlistTitle,
  onPlaySongs,
  onToggleLike,
  onDownloadOffline,
  onDislike,
  onAddToPlaylistPrompt,
  onSelectPlaylist,
  onCreatePlaylist,
  onDeletePlaylist,
  onNavigateSearch,
  onNavigateAutoMix,
}: SearchBrowseViewProps) {
  const [query, setQuery] = useState("");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [filter, setFilter] = useState<SearchFilter>("all");
  const [searchResult, setSearchResult] = useState<SearchPage | null>(null);
  const [sections, setSections] = useState<BrowseSection[]>([]);
  const [openPage, setOpenPage] = useState<BrowsePage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [newPlaylistName, setNewPlaylistName] = useState("");

  useEffect(() => {
    setOpenPage(null);
    setError(null);
    if (mode === "home") {
      setLoading(true);
      sanjeVibeApi
        .homeFeed()
        .then(setSections)
        .catch((e: unknown) =>
          setError(e instanceof Error ? e.message : String(e))
        )
        .finally(() => setLoading(false));
    } else if (mode === "explore") {
      setLoading(true);
      sanjeVibeApi
        .exploreFeed()
        .then(setSections)
        .catch((e: unknown) =>
          setError(e instanceof Error ? e.message : String(e))
        )
        .finally(() => setLoading(false));
    }
  }, [mode]);

  const runSearch = (q: string, f: SearchFilter, customParams?: string) => {
    if (!q.trim()) return;
    setOpenPage(null);
    setSuggestions([]);
    setLoading(true);
    setError(null);
    sanjeVibeApi
      .search(q, f, customParams)
      .then(setSearchResult)
      .catch((e: unknown) =>
        setError(e instanceof Error ? e.message : String(e))
      )
      .finally(() => setLoading(false));
  };

  // Trigger search whenever the top header quick-search bar submits
  useEffect(() => {
    if (mode === "search" && externalSearchSeq > 0 && externalSearchQuery.trim()) {
      setQuery(externalSearchQuery);
      runSearch(externalSearchQuery, filter);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [externalSearchSeq, mode]);

  useEffect(() => {
    if (mode !== "search" || !query.trim()) {
      setSuggestions([]);
      return;
    }
    const timer = setTimeout(() => {
      sanjeVibeApi
        .searchSuggestions(query)
        .then(setSuggestions)
        .catch(() => setSuggestions([]));
    }, 180);
    return () => clearTimeout(timer);
  }, [query, mode]);

  const handleOpenRef = (page: PageRef) => {
    setLoading(true);
    setError(null);
    sanjeVibeApi
      .browsePage(page.kind, page.id, page.params ?? undefined)
      .then(setOpenPage)
      .catch((e: unknown) =>
        setError(e instanceof Error ? e.message : String(e))
      )
      .finally(() => setLoading(false));
  };

  if (mode === "playlist") {
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex items-end justify-between border-b border-[#272D38] pb-5">
          <div>
            <h1 className="font-editorial text-4xl text-[#F1F2F5]">
              {playlistTitle}
            </h1>
            <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
              {playlistSongs.length}{" "}
              {playlistSongs.length === 1 ? "track" : "tracks"}
            </p>
          </div>
          {playlistSongs.length > 0 && (
            <button
              type="button"
              onClick={() => onPlaySongs(playlistSongs, 0)}
              className="flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] transition-opacity hover:opacity-90"
            >
              <Play className="h-3.5 w-3.5 fill-current" />
              Play All
            </button>
          )}
        </div>
        <SongList
          songs={playlistSongs}
          likedIds={likedIds}
          onPlay={(idx) => onPlaySongs(playlistSongs, idx)}
          onToggleLike={onToggleLike}
          onDownloadOffline={onDownloadOffline}
          onDislike={onDislike}
          onAddToPlaylist={onAddToPlaylistPrompt}
        />
      </div>
    );
  }

  if (mode === "liked") {
    const likedSongs = libraryTracks.filter((t) => t.liked).map((t) => t.song);
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex items-end justify-between border-b border-[#272D38] pb-5">
          <div>
            <h1 className="font-display text-3xl font-semibold tracking-tight text-[#F1F2F5]">
              Liked Songs
            </h1>
            <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
              {likedSongs.length} saved locally in SQLite
            </p>
          </div>
          {likedSongs.length > 0 && (
            <button
              type="button"
              onClick={() => onPlaySongs(likedSongs, 0)}
              className="flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] hover:opacity-90"
            >
              <Play className="h-3.5 w-3.5 fill-current" />
              Play All
            </button>
          )}
        </div>
        <SongList
          songs={likedSongs}
          likedIds={likedIds}
          onPlay={(idx) => onPlaySongs(likedSongs, idx)}
          onToggleLike={onToggleLike}
          onDownloadOffline={onDownloadOffline}
          onDislike={onDislike}
          onAddToPlaylist={onAddToPlaylistPrompt}
        />
      </div>
    );
  }

  if (mode === "downloads") {
    const offlineSongs = downloads.map((d) => d.song);
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="border-b border-[#272D38] pb-5">
          <h1 className="font-display text-3xl font-semibold tracking-tight text-[#F1F2F5]">
            Downloads &amp; Storage
          </h1>
          <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
            {offlineSongs.length} tracks cached locally for offline playback
          </p>
        </div>
        <SongList
          songs={offlineSongs}
          likedIds={likedIds}
          onPlay={(idx) => onPlaySongs(offlineSongs, idx)}
          onToggleLike={onToggleLike}
          onDownloadOffline={onDownloadOffline}
          onDislike={onDislike}
          onAddToPlaylist={onAddToPlaylistPrompt}
        />
      </div>
    );
  }

  if (mode === "playlists") {
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex flex-wrap items-end justify-between gap-4 border-b border-[#272D38] pb-5">
          <div>
            <h1 className="font-display text-3xl font-semibold tracking-tight text-[#F1F2F5]">
              Playlists
            </h1>
            <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
              {playlists.length} local playlists
            </p>
          </div>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (newPlaylistName.trim()) {
                onCreatePlaylist(newPlaylistName.trim());
                setNewPlaylistName("");
              }
            }}
            className="flex gap-2"
          >
            <input
              type="text"
              value={newPlaylistName}
              onChange={(e) => setNewPlaylistName(e.target.value)}
              placeholder="New playlist name..."
              className="rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            />
            <button
              type="submit"
              className="flex items-center gap-1.5 rounded-[5px] bg-[#269FD6] px-3.5 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
            >
              <Plus className="h-3.5 w-3.5" />
              Create
            </button>
          </form>
        </div>

        {playlists.length === 0 ? (
          <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-6 text-sm text-[#9299A6]">
            No playlists yet. Create one above or click + on any track.
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
            {playlists.map((pl) => (
              <div
                key={pl.id}
                className="flex flex-col justify-between rounded-[8px] border border-[#272D38] bg-[#12151C] p-4 transition-colors hover:bg-[#191E28]"
              >
                <button
                  type="button"
                  onClick={() => onSelectPlaylist(pl.id)}
                  className="text-left"
                >
                  <div className="flex h-12 w-12 items-center justify-center rounded-[4px] border border-[#272D38] bg-[#191E28] text-[#269FD6]">
                    <ListMusic className="h-5 w-5" />
                  </div>
                  <h2 className="mt-3 truncate text-sm font-semibold text-[#F1F2F5]">
                    {pl.name}
                  </h2>
                  <p className="mt-0.5 text-xs tabular-nums text-[#9299A6]">
                    {pl.trackIds.length}{" "}
                    {pl.trackIds.length === 1 ? "track" : "tracks"}
                  </p>
                </button>
                <div className="mt-4 flex items-center justify-between border-t border-[#272D38] pt-3">
                  <button
                    type="button"
                    onClick={() => onSelectPlaylist(pl.id)}
                    className="text-xs font-medium text-[#269FD6] hover:underline"
                  >
                    Open
                  </button>
                  <button
                    type="button"
                    onClick={() => onDeletePlaylist(pl.id)}
                    aria-label={`Delete ${pl.name}`}
                    className="rounded p-1 text-[#626B79] hover:text-[#EF4444]"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }

  if (mode === "queue") {
    const current = queueSongs[queueIndex] ?? null;
    const upNext = queueSongs.slice(queueIndex + 1);
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="border-b border-[#272D38] pb-5">
          <h1 className="font-display text-3xl font-semibold tracking-tight text-[#F1F2F5]">
            Queue
          </h1>
          <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
            {upNext.length} tracks up next
          </p>
        </div>

        {current && (
          <section className="space-y-2">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
              Now Playing
            </h2>
            <TrackRow
              song={current}
              liked={likedIds.has(current.id)}
              highlight
              onPlay={() => onPlaySongs(queueSongs, queueIndex)}
              onToggleLike={() => onToggleLike(current)}
              onDownloadOffline={() => onDownloadOffline(current)}
              onDislike={() => onDislike(current)}
              onAddToPlaylist={() => onAddToPlaylistPrompt(current)}
            />
          </section>
        )}

        <section className="space-y-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
            Up Next
          </h2>
          {upNext.length === 0 ? (
            <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 text-sm text-[#626B79]">
              Queue is empty. Play a song from Home, Explore, or Search to fill Up Next.
            </div>
          ) : (
            <SongList
              songs={upNext}
              likedIds={likedIds}
              onPlay={(idx) => onPlaySongs(queueSongs, queueIndex + 1 + idx)}
              onToggleLike={onToggleLike}
              onDownloadOffline={onDownloadOffline}
              onDislike={onDislike}
              onAddToPlaylist={onAddToPlaylistPrompt}
            />
          )}
        </section>
      </div>
    );
  }

  if (mode === "library") {
    const recentSongs = libraryTracks.slice(0, 12).map((t) => t.song);
    const likedSongs = libraryTracks.filter((t) => t.liked).map((t) => t.song);
    return (
      <div className="mx-auto max-w-[1200px] space-y-8">
        <div className="border-b border-[#272D38] pb-5">
          <h1 className="font-display text-3xl font-semibold tracking-tight text-[#F1F2F5]">
            Your Library
          </h1>
          <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
            {likedSongs.length} liked · {downloads.length} offline ·{" "}
            {playlists.length} playlists
          </p>
        </div>

        <section className="space-y-4">
          <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
            Recently Played
          </h2>
          {recentSongs.length === 0 ? (
            <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 text-sm text-[#626B79]">
              Tracks you play appear here automatically.
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
              {recentSongs.slice(0, 8).map((s, idx) => (
                <MediaCard
                  key={`${s.id}-${idx}`}
                  title={s.title}
                  subtitle={s.artist}
                  thumbnail={songArtwork(s, 360)}
                  onClick={() => onPlaySongs(recentSongs, idx)}
                />
              ))}
            </div>
          )}
        </section>

        <section className="space-y-3">
          <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
            Offline Downloads ({downloads.length})
          </h2>
          <SongList
            songs={downloads.map((d) => d.song)}
            likedIds={likedIds}
            onPlay={(idx) =>
              onPlaySongs(
                downloads.map((d) => d.song),
                idx
              )
            }
            onToggleLike={onToggleLike}
            onDownloadOffline={onDownloadOffline}
            onDislike={onDislike}
            onAddToPlaylist={onAddToPlaylistPrompt}
          />
        </section>
      </div>
    );
  }

  if (openPage) {
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <button
          type="button"
          onClick={() => setOpenPage(null)}
          className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back
        </button>
        {openPage.header && (
          <div className="flex items-center gap-6 border-b border-[#272D38] pb-6">
            {openPage.header.thumbnail && (
              <img
                src={openPage.header.thumbnail}
                alt={openPage.header.title}
                className="h-32 w-32 rounded-[6px] border border-[#272D38] object-cover"
              />
            )}
            <div>
              <h1 className="font-editorial text-4xl text-[#F1F2F5]">
                {openPage.header.title}
              </h1>
              <p className="mt-1.5 text-sm text-[#9299A6]">
                {openPage.header.subtitle}
              </p>
            </div>
          </div>
        )}
        {openPage.sections.map((sec, idx) => (
          <StitchSection
            key={`${sec.title}-${idx}`}
            section={sec}
            variant="list"
            likedIds={likedIds}
            onPlaySongs={onPlaySongs}
            onOpenRef={handleOpenRef}
            onToggleLike={onToggleLike}
            onDownloadOffline={onDownloadOffline}
            onDislike={onDislike}
            onAddToPlaylist={onAddToPlaylistPrompt}
          />
        ))}
      </div>
    );
  }

  // Extract recent tracks for Home's Stitch compact 4-col tile row
  const recentTiles = libraryTracks.slice(0, 4).map((t) => t.song);
  // Extract first song or page item from live feed for Featured Hero Card
  const heroItem: BrowseItem | null =
    sections.flatMap((sec) => sec.items).find((it) =>
      it.type === "song" ? true : Boolean(it.page.thumbnail)
    ) ?? null;

  return (
    <div className="mx-auto max-w-[1200px] space-y-9">
      {mode === "home" && (
        <>
          {/* Compact 4-column horizontal Recently Played tiles matching sanjevibe_desktop_home */}
          {recentTiles.length > 0 && (
            <section className="space-y-4">
              <div className="flex items-center justify-between">
                <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                  Recently Played
                </h2>
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
                {recentTiles.map((s, idx) => (
                  <button
                    key={s.id}
                    type="button"
                    onClick={() => onPlaySongs(recentTiles, idx)}
                    className="group flex items-center gap-3 rounded-[8px] border border-[#272D38]/70 bg-[#12151C] p-2.5 text-left transition-colors hover:bg-[#191E28]"
                  >
                    <img
                      src={songArtwork(s, 140)}
                      alt={s.title}
                      className="h-12 w-12 shrink-0 rounded-[4px] object-cover"
                    />
                    <div className="min-w-0">
                      <p className="truncate text-[13.5px] font-medium text-[#F1F2F5] transition-colors group-hover:text-[#269FD6]">
                        {s.title}
                      </p>
                      <p className="truncate text-xs text-[#9299A6]">
                        {s.artist}
                      </p>
                    </div>
                  </button>
                ))}
              </div>
            </section>
          )}

          {/* Featured Editorial Hero Banner Card matching Stitch grid-cols-12 card-action */}
          {heroItem && !loading && (
            <section>
              <article className="grid grid-cols-1 overflow-hidden rounded-[10px] border border-[#272D38] bg-[#12151C] md:grid-cols-12">
                <div className="flex flex-col justify-between gap-6 p-7 md:col-span-6 lg:p-8">
                  <div className="space-y-2.5">
                    <span className="text-[11px] font-semibold uppercase tracking-wider text-[#269FD6]">
                      Featured Selection
                    </span>
                    <h2 className="font-editorial text-4xl leading-tight text-[#F1F2F5]">
                      {heroItem.type === "song"
                        ? heroItem.song.title
                        : heroItem.page.title}
                    </h2>
                    <p className="max-w-md text-sm leading-relaxed text-[#9299A6]">
                      {heroItem.type === "song"
                        ? `${heroItem.song.artist} · Streamed directly through the lock-free Rust f64 DSP engine.`
                        : heroItem.page.subtitle ||
                          "Curated selection fetched live from InnerTube."}
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center gap-3">
                    <button
                      type="button"
                      onClick={() => {
                        if (heroItem.type === "song") {
                          onPlaySongs([heroItem.song], 0);
                        } else {
                          handleOpenRef(heroItem.page);
                        }
                      }}
                      className="inline-flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2.5 text-sm font-semibold text-[#07080B] transition-opacity hover:opacity-90"
                    >
                      <Play className="h-4 w-4 fill-current" />
                      {heroItem.type === "song" ? "Play" : "Open"}
                    </button>
                    <button
                      type="button"
                      onClick={onNavigateAutoMix}
                      className="inline-flex items-center gap-2 rounded-[5px] border border-[#272D38] bg-[#202633] px-5 py-2.5 text-sm font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
                    >
                      <Activity className="h-4 w-4 text-[#269FD6]" />
                      AutoMix
                    </button>
                  </div>
                </div>
                <div className="relative min-h-[220px] bg-[#07080B] md:col-span-6">
                  <img
                    src={
                      heroItem.type === "song"
                        ? songArtwork(heroItem.song, 720)
                        : heroItem.page.thumbnail ?? ""
                    }
                    alt={
                      heroItem.type === "song"
                        ? heroItem.song.title
                        : heroItem.page.title
                    }
                    className="h-full w-full object-cover"
                  />
                </div>
              </article>
            </section>
          )}
        </>
      )}

      {mode === "explore" && (
        <section className="border-b border-[#272D38] pb-4">
          <p className="max-w-prose text-sm text-[#9299A6]">
            New releases, trending tracks, and curated listening rooms fetched
            live from InnerTube.
          </p>
        </section>
      )}

      {mode === "search" && (
        <section className="space-y-4">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              runSearch(query, filter);
            }}
            className="relative flex max-w-3xl gap-2"
          >
            <div className="relative flex-1">
              <SearchIcon className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-[#269FD6]" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search songs, albums, artists, videos, playlists..."
                className="w-full rounded-[5px] border border-[#272D38] bg-[#12151C] py-2.5 pr-4 pl-10 text-sm text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
              />
              {suggestions.length > 0 && (
                <ul className="absolute z-20 mt-1 w-full divide-y divide-[#272D38] rounded-[8px] border border-[#272D38] bg-[#12151C] shadow-2xl">
                  {suggestions.slice(0, 6).map((s) => (
                    <li key={s}>
                      <button
                        type="button"
                        onClick={() => {
                          setQuery(s);
                          runSearch(s, filter);
                        }}
                        className="w-full px-3.5 py-2.5 text-left text-sm text-[#F1F2F5] hover:bg-[#191E28]"
                      >
                        {s}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
            <button
              type="submit"
              className="rounded-[5px] bg-[#269FD6] px-5 py-2.5 text-sm font-semibold text-[#07080B] transition-opacity hover:opacity-90"
            >
              Search
            </button>
          </form>

          {/* Stitch bordered rounded-control filter chips */}
          <div className="flex flex-wrap gap-2">
            {FILTERS.map((f) => {
              const active = filter === f.id;
              return (
                <button
                  key={f.id}
                  type="button"
                  onClick={() => {
                    setFilter(f.id);
                    if (query.trim()) runSearch(query, f.id);
                  }}
                  className={`rounded-[5px] border px-4 py-1.5 text-xs font-medium transition-colors ${
                    active
                      ? "border-[#269FD6] bg-[#202633] text-[#269FD6]"
                      : "border-[#272D38] bg-[#12151C] text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
                  }`}
                >
                  {f.label}
                </button>
              );
            })}
          </div>
        </section>
      )}

      {loading && (
        <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
          {[0, 1, 2, 3].map((i) => (
            <div
              key={i}
              className="h-52 animate-pulse rounded-[8px] border border-[#272D38] bg-[#12151C]"
            />
          ))}
        </div>
      )}

      {error && (
        <div className="rounded-[10px] border border-[#EF4444]/40 bg-[#1A1014] p-4 text-sm text-[#FCA5A5]">
          {error}
        </div>
      )}

      {/* Search results: Stitch 12-col split (Top Result 5 cols + Songs 7 cols) + Albums card grid */}
      {mode === "search" && searchResult && !loading && (
        <div className="space-y-8">
          <section className="grid grid-cols-1 items-start gap-8 lg:grid-cols-12">
            {searchResult.top && (
              <div className="space-y-4 lg:col-span-5">
                <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                  Top Result
                </h2>
                <TopResultCard
                  item={searchResult.top}
                  onPlaySong={(s) => onPlaySongs([s], 0)}
                  onOpenRef={handleOpenRef}
                />
              </div>
            )}

            <div
              className={`space-y-4 ${
                searchResult.top ? "lg:col-span-7" : "lg:col-span-12"
              }`}
            >
              <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                Results
              </h2>
              <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                {searchResult.items
                  .filter((it) => it.type === "song")
                  .slice(0, 8)
                  .map((item, idx, arr) => {
                    if (item.type !== "song") return null;
                    const songs = arr
                      .filter(
                        (x): x is { type: "song"; song: Song } =>
                          x.type === "song"
                      )
                      .map((x) => x.song);
                    return (
                      <TrackRow
                        key={`${item.song.id}-${idx}`}
                        song={item.song}
                        liked={likedIds.has(item.song.id)}
                        onPlay={() => onPlaySongs(songs, idx)}
                        onToggleLike={() => onToggleLike(item.song)}
                        onDownloadOffline={() => onDownloadOffline(item.song)}
                        onDislike={() => onDislike(item.song)}
                        onAddToPlaylist={() =>
                          onAddToPlaylistPrompt(item.song)
                        }
                        flat
                      />
                    );
                  })}
              </div>
            </div>
          </section>

          {/* Albums / Artists / Playlists cards */}
          {searchResult.items.some((it) => it.type === "page") && (
            <section className="space-y-4">
              <div className="border-b border-[#272D38] pb-2.5">
                <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                  Albums, Artists &amp; Playlists
                </h2>
              </div>
              <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
                {searchResult.items
                  .filter(
                    (x): x is { type: "page"; page: PageRef } =>
                      x.type === "page"
                  )
                  .map((x, idx) => (
                    <MediaCard
                      key={`${x.page.id}-${idx}`}
                      title={x.page.title}
                      subtitle={
                        x.page.subtitle || x.page.kind.toUpperCase()
                      }
                      thumbnail={x.page.thumbnail ?? ""}
                      onClick={() => handleOpenRef(x.page)}
                    />
                  ))}
              </div>
            </section>
          )}
        </div>
      )}

      {(mode === "home" || mode === "explore") &&
        !loading &&
        sections.length === 0 &&
        !error && (
          <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-6">
            <p className="text-sm text-[#9299A6]">
              No feed items loaded yet. Ensure the desktop app is connected to
              InnerTube, or jump to Search.
            </p>
            <button
              type="button"
              onClick={onNavigateSearch}
              className="mt-4 rounded-[5px] bg-[#269FD6] px-4 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
            >
              Open Search
            </button>
          </div>
        )}

      {/* Render live InnerTube sections as Stitch 4-col square card grids & split lists */}
      {(mode === "home" || mode === "explore") &&
        !loading &&
        sections.map((sec, idx) => (
          <StitchSection
            key={`${sec.title}-${idx}`}
            section={sec}
            variant={idx % 3 === 2 ? "list" : "grid"}
            ranked={mode === "explore" && idx === 0}
            likedIds={likedIds}
            onPlaySongs={onPlaySongs}
            onOpenRef={handleOpenRef}
            onToggleLike={onToggleLike}
            onDownloadOffline={onDownloadOffline}
            onDislike={onDislike}
            onAddToPlaylist={onAddToPlaylistPrompt}
          />
        ))}
    </div>
  );
}

function StitchSection({
  section,
  variant,
  ranked = false,
  likedIds,
  onPlaySongs,
  onOpenRef,
  onToggleLike,
  onDownloadOffline,
  onDislike,
  onAddToPlaylist,
}: {
  section: BrowseSection;
  variant: "grid" | "list";
  ranked?: boolean;
  likedIds: Set<string>;
  onPlaySongs: (songs: Song[], idx: number) => void;
  onOpenRef: (page: PageRef) => void;
  onToggleLike: (song: Song) => void;
  onDownloadOffline: (song: Song) => void;
  onDislike: (song: Song) => void;
  onAddToPlaylist: (song: Song) => void;
}) {
  const sectionSongs = section.items
    .filter((i): i is { type: "song"; song: Song } => i.type === "song")
    .map((i) => i.song);

  if (variant === "grid") {
    return (
      <section className="space-y-4">
        {section.title && (
          <div className="flex items-center justify-between border-b border-[#272D38] pb-2.5">
            <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
              {section.title}
            </h2>
          </div>
        )}
        <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
          {section.items.slice(0, 8).map((item, idx) => {
            if (item.type === "page") {
              return (
                <MediaCard
                  key={`${item.page.id}-${idx}`}
                  title={item.page.title}
                  subtitle={item.page.subtitle || item.page.kind.toUpperCase()}
                  thumbnail={item.page.thumbnail ?? ""}
                  badge={ranked ? `#0${idx + 1}` : undefined}
                  onClick={() => onOpenRef(item.page)}
                />
              );
            }
            const s = item.song;
            const pos = sectionSongs.findIndex((x) => x.id === s.id);
            return (
              <MediaCard
                key={`${s.id}-${idx}`}
                title={s.title}
                subtitle={s.artist}
                thumbnail={songArtwork(s, 360)}
                badge={ranked ? `#0${idx + 1}` : undefined}
                onClick={() =>
                  onPlaySongs(
                    sectionSongs.length ? sectionSongs : [s],
                    Math.max(pos, 0)
                  )
                }
              />
            );
          })}
        </div>
      </section>
    );
  }

  return (
    <section className="space-y-3">
      {section.title && (
        <div className="flex items-center justify-between border-b border-[#272D38] pb-2.5">
          <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
            {section.title}
          </h2>
        </div>
      )}
      <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
        {section.items.map((item, idx) => {
          if (item.type === "page") {
            return (
              <button
                key={`${item.page.id}-${idx}`}
                type="button"
                onClick={() => onOpenRef(item.page)}
                className="flex w-full items-center gap-3.5 px-4 py-2.5 text-left transition-colors hover:bg-[#191E28]"
              >
                {item.page.thumbnail && (
                  <img
                    src={item.page.thumbnail}
                    alt={item.page.title}
                    className="h-10 w-10 rounded-[4px] object-cover"
                  />
                )}
                <div className="min-w-0 flex-1">
                  <div className="truncate text-sm font-medium text-[#F1F2F5]">
                    {item.page.title}
                  </div>
                  <div className="truncate text-xs text-[#9299A6]">
                    {item.page.kind.toUpperCase()}
                    {item.page.subtitle ? ` · ${item.page.subtitle}` : ""}
                  </div>
                </div>
              </button>
            );
          }
          const s = item.song;
          const pos = sectionSongs.findIndex((x) => x.id === s.id);
          return (
            <TrackRow
              key={`${s.id}-${idx}`}
              song={s}
              liked={likedIds.has(s.id)}
              flat
              onPlay={() =>
                onPlaySongs(
                  sectionSongs.length ? sectionSongs : [s],
                  Math.max(pos, 0)
                )
              }
              onToggleLike={() => onToggleLike(s)}
              onDownloadOffline={() => onDownloadOffline(s)}
              onDislike={() => onDislike(s)}
              onAddToPlaylist={() => onAddToPlaylist(s)}
            />
          );
        })}
      </div>
    </section>
  );
}

function MediaCard({
  title,
  subtitle,
  thumbnail,
  badge,
  onClick,
}: {
  title: string;
  subtitle: string;
  thumbnail: string;
  badge?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="group flex flex-col gap-3 rounded-[8px] border border-[#272D38]/70 bg-[#12151C] p-3 text-left transition-colors hover:border-[#272D38] hover:bg-[#191E28]"
    >
      <div className="relative aspect-square w-full overflow-hidden rounded-[4px] bg-[#07080B]">
        {thumbnail ? (
          <img
            src={thumbnail}
            alt={title}
            className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center text-[#626B79]">
            <ListMusic className="h-8 w-8" />
          </div>
        )}
        {badge && (
          <span className="absolute top-2 left-2 rounded-[4px] bg-[#07080B]/85 px-2 py-0.5 text-[11px] font-semibold tabular-nums text-[#269FD6]">
            {badge}
          </span>
        )}
        <span className="absolute right-2.5 bottom-2.5 flex h-9 w-9 translate-y-1 items-center justify-center rounded-full bg-[#269FD6] text-[#07080B] opacity-0 shadow-lg transition-all group-hover:translate-y-0 group-hover:opacity-100">
          <Play className="ml-0.5 h-4 w-4 fill-current" />
        </span>
      </div>
      <div className="min-w-0">
        <p className="truncate text-[13.5px] font-medium text-[#F1F2F5] transition-colors group-hover:text-[#269FD6]">
          {title}
        </p>
        <p className="mt-0.5 truncate text-xs text-[#9299A6]">{subtitle}</p>
      </div>
    </button>
  );
}

function TopResultCard({
  item,
  onPlaySong,
  onOpenRef,
}: {
  item: BrowseItem;
  onPlaySong: (s: Song) => void;
  onOpenRef: (p: PageRef) => void;
}) {
  const isSong = item.type === "song";
  const title = isSong ? item.song.title : item.page.title;
  const subtitle = isSong
    ? item.song.artist
    : item.page.subtitle || item.page.kind.toUpperCase();
  const thumb = isSong
    ? songArtwork(item.song, 320)
    : item.page.thumbnail ?? "";

  return (
    <article className="flex flex-col justify-between gap-5 rounded-[10px] border border-[#272D38] bg-[#12151C] p-6">
      <div className="flex items-center gap-4">
        {thumb && (
          <img
            src={thumb}
            alt={title}
            className="h-24 w-24 shrink-0 rounded-[6px] border border-[#272D38] object-cover"
          />
        )}
        <div className="min-w-0">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-[#269FD6]">
            {isSong ? "Best Match" : item.page.kind}
          </span>
          <h3 className="font-editorial mt-1 truncate text-3xl text-[#F1F2F5]">
            {title}
          </h3>
          <p className="mt-0.5 truncate text-sm text-[#9299A6]">{subtitle}</p>
        </div>
      </div>
      <div>
        <button
          type="button"
          onClick={() =>
            isSong ? onPlaySong(item.song) : onOpenRef(item.page)
          }
          className="inline-flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] hover:opacity-90"
        >
          <Play className="h-3.5 w-3.5 fill-current" />
          {isSong ? "Play Now" : "Open"}
        </button>
      </div>
    </article>
  );
}

function TrackRow({
  song,
  liked,
  highlight = false,
  flat = false,
  onPlay,
  onToggleLike,
  onDownloadOffline,
  onDislike,
  onAddToPlaylist,
}: {
  song: Song;
  liked: boolean;
  highlight?: boolean;
  flat?: boolean;
  onPlay: () => void;
  onToggleLike: () => void;
  onDownloadOffline: () => void;
  onDislike: () => void;
  onAddToPlaylist: () => void;
}) {
  return (
    <div
      className={`group flex items-center gap-3.5 px-4 py-2.5 transition-colors ${
        flat
          ? "hover:bg-[#191E28]"
          : highlight
          ? "rounded-[8px] border border-[#269FD6]/40 bg-[#191E28]"
          : "rounded-[8px] border border-transparent bg-[#12151C] hover:border-[#272D38] hover:bg-[#191E28]"
      }`}
    >
      <button
        type="button"
        onClick={onPlay}
        aria-label={`Play ${song.title}`}
        className="relative h-10 w-10 shrink-0 overflow-hidden rounded-[4px] bg-[#07080B]"
      >
        <img
          src={songArtwork(song, 120)}
          alt={song.title}
          className="h-full w-full object-cover"
        />
        <span className="absolute inset-0 flex items-center justify-center bg-black/55 opacity-0 transition-opacity group-hover:opacity-100">
          <Play className="h-4 w-4 fill-[#F1F2F5] text-[#F1F2F5]" />
        </span>
      </button>

      <button type="button" onClick={onPlay} className="min-w-0 flex-1 text-left">
        <div className="truncate text-[13.5px] font-medium text-[#F1F2F5]">
          {song.title}
        </div>
        <div className="truncate text-xs text-[#9299A6]">{song.artist}</div>
      </button>

      <span className="hidden text-xs tabular-nums text-[#626B79] sm:inline">
        {song.duration > 0 ? formatTime(song.duration) : ""}
      </span>

      <div className="flex items-center gap-0.5">
        <button
          type="button"
          onClick={onToggleLike}
          aria-label="Toggle like"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
        >
          <Heart
            className={`h-3.5 w-3.5 ${
              liked ? "fill-[#FF3D87] text-[#FF3D87]" : ""
            }`}
          />
        </button>
        <button
          type="button"
          onClick={onAddToPlaylist}
          aria-label="Add to playlist"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
        >
          <Plus className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={onDownloadOffline}
          aria-label="Download offline"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
        >
          <Download className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={onDislike}
          aria-label="Not interested"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
        >
          <ThumbsDown className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}

function SongList({
  songs,
  likedIds,
  onPlay,
  onToggleLike,
  onDownloadOffline,
  onDislike,
  onAddToPlaylist,
}: {
  songs: Song[];
  likedIds: Set<string>;
  onPlay: (index: number) => void;
  onToggleLike: (song: Song) => void;
  onDownloadOffline: (song: Song) => void;
  onDislike: (song: Song) => void;
  onAddToPlaylist: (song: Song) => void;
}) {
  if (songs.length === 0) {
    return (
      <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 text-sm text-[#626B79]">
        Nothing here yet.
      </div>
    );
  }
  return (
    <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
      {songs.map((s, idx) => (
        <TrackRow
          key={`${s.id}-${idx}`}
          song={s}
          liked={likedIds.has(s.id)}
          flat
          onPlay={() => onPlay(idx)}
          onToggleLike={() => onToggleLike(s)}
          onDownloadOffline={() => onDownloadOffline(s)}
          onDislike={() => onDislike(s)}
          onAddToPlaylist={() => onAddToPlaylist(s)}
        />
      ))}
    </div>
  );
}
