import {
  Activity,
  AlertTriangle,
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  Check,
  ChevronRight,
  Clock,
  Disc,
  Download,
  FileSpreadsheet,
  GripVertical,
  HardDrive,
  Heart,
  Infinity as InfinityIcon,
  ListEnd,
  ListMusic,
  ListPlus,
  Loader2,
  Mic2,
  MoreHorizontal,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Search as SearchIcon,
  Sparkles,
  ThumbsDown,
  Trash2,
  TrendingUp,
  X,
} from "lucide-react";
import {
  createContext,
  memo,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";

const QueueActionsContext = createContext<{
  onPlayNext: (song: Song) => void;
  onAddToQueue: (song: Song) => void;
}>({
  onPlayNext: () => {},
  onAddToQueue: () => {},
});
import {
  formatBytes,
  useDownloadEntry,
  useDownloadStore,
} from "../lib/downloads-store";
import {
  formatTime,
  sanjeVibeApi,
  type AuthDiagnostics,
  type BrowseItem,
  type BrowsePage,
  type BrowseSection,
  type FeaturedSelection,
  type PageRef,
  type PlaylistRecord,
  type SearchFilter,
  type SearchPage,
  type Song,
  type TasteProfile,
  type TrackRecord,
} from "../lib/sanjevibe-api";
import {
  filterAndSortLibraryTracks,
  filterAndSortPlaylists,
  type LibraryFilter,
  type LibrarySort,
} from "../lib/v11-helpers";
import { ArtworkImage } from "./ArtworkImage";

// Module-level in-memory feed cache so Home <-> Explore tab switches render in 0ms.
const FEED_CACHE_TTL_MS = 5 * 60 * 1000;
const feedCache = new Map<
  string,
  {
    sections: BrowseSection[];
    categories?: PageRef[];
    globalSections?: BrowseSection[];
    hasPersonalization?: boolean;
    fetchedAt: number;
  }
>();

const RECENT_SEARCHES_KEY = "sanjevibe_recent_searches";
const QUICK_MOODS = [
  "Chill Indie",
  "Late Night Lo-Fi",
  "Tamil Hits",
  "Focus Instrumental",
  "Workout Bass",
  "Acoustic Unplugged",
];

function loadRecentSearches(): string[] {
  try {
    const raw = window.localStorage.getItem(RECENT_SEARCHES_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed)
      ? parsed.filter((x): x is string => typeof x === "string").slice(0, 8)
      : [];
  } catch {
    return [];
  }
}

function saveRecentSearches(items: string[]) {
  try {
    window.localStorage.setItem(RECENT_SEARCHES_KEY, JSON.stringify(items.slice(0, 8)));
  } catch {
    // Non-fatal
  }
}

function argbToHex(color: number | null | undefined, fallback: string): string {
  if (!color || !Number.isFinite(color)) return fallback;
  const rgb = (color >>> 0) & 0xffffff;
  return `#${rgb.toString(16).padStart(6, "0")}`;
}

function categoryIcon(title: string) {
  const lower = title.toLowerCase();
  if (lower.includes("chart") || lower.includes("trend")) return TrendingUp;
  if (lower.includes("mood") || lower.includes("genre")) return Sparkles;
  if (lower.includes("podcast") || lower.includes("episode")) return Mic2;
  return Disc;
}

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
  manualQueue: Song[];
  autoplayFinding: boolean;
  mixTitle?: string | null;
  mixSubtitle?: string | null;
  mixSourceLabel?: string | null;
  currentTrackId: string | null;
  autoplaySimilarSongs: boolean;
  onToggleAutoplaySimilarSongs: (enabled: boolean) => void;
  onPlayNext: (song: Song) => void;
  onAddToQueue: (song: Song) => void;
  onClearManualQueue: () => void;
  onRemoveManualQueueAt: (index: number) => void;
  onMoveManualQueue: (from: number, to: number) => void;
  onRemoveUpNextAt: (contextIndex: number) => void;
  tasteProfile: TasteProfile | null;
  playlistSongs: Song[];
  playlistTitle: string;
  selectedPlaylistId?: number | null;
  onPlaySongs: (songs: Song[], index: number) => void;
  onToggleLike: (song: Song) => void;
  onDownloadOffline: (song: Song) => void;
  onDownloadCollection: (songs: Song[]) => void;
  onRemoveDownload: (videoId: string) => void;
  onDislike: (song: Song) => void;
  onAddToPlaylistPrompt: (song: Song) => void;
  onSelectPlaylist: (id: number) => void;
  onCreatePlaylist: (name: string) => void;
  onRenamePlaylist?: (id: number, newName: string) => void;
  onRemoveFromPlaylist?: (playlistId: number, videoId: string) => void;
  onDeletePlaylist: (id: number) => void;
  onOpenCsvImport?: () => void;
  onNavigateSearch: () => void;
  onNavigateAutoMix: () => void;
  featuredSelection: FeaturedSelection | null;
  feedRevision: string;
  homeSectionsSynced: BrowseSection[] | null;
  authDiagnostics: AuthDiagnostics | null;
  homeSyncing: boolean;
  hasYtCookie: boolean;
  onSyncTasteNow: () => void;
  onReconnectYtMusic: () => void;
  onAutoMixQueue: (songs: Song[]) => void;
}

const FILTERS: { id: SearchFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "songs", label: "Songs" },
  { id: "albums", label: "Albums" },
  { id: "artists", label: "Artists" },
  { id: "videos", label: "Videos" },
  { id: "playlists", label: "Playlists" },
];

export const SearchBrowseView = memo(function SearchBrowseView({
  mode,
  externalSearchQuery,
  externalSearchSeq,
  likedIds,
  libraryTracks,
  downloads,
  playlists,
  queueSongs,
  queueIndex,
  manualQueue,
  autoplayFinding,
  mixTitle = null,
  mixSubtitle = null,
  mixSourceLabel = null,
  currentTrackId,
  autoplaySimilarSongs,
  onToggleAutoplaySimilarSongs,
  onPlayNext,
  onAddToQueue,
  onClearManualQueue,
  onRemoveManualQueueAt,
  onMoveManualQueue,
  onRemoveUpNextAt,
  tasteProfile,
  playlistSongs,
  playlistTitle,
  selectedPlaylistId = null,
  onPlaySongs,
  onToggleLike,
  onDownloadOffline,
  onDownloadCollection,
  onRemoveDownload,
  onDislike,
  onAddToPlaylistPrompt,
  onSelectPlaylist,
  onCreatePlaylist,
  onRenamePlaylist,
  onRemoveFromPlaylist,
  onDeletePlaylist,
  onOpenCsvImport,
  onNavigateSearch,
  onNavigateAutoMix,
  featuredSelection,
  feedRevision,
  homeSectionsSynced,
  authDiagnostics: _authDiagnostics,
  homeSyncing,
  hasYtCookie: _hasYtCookie,
  onSyncTasteNow,
  onReconnectYtMusic,
  onAutoMixQueue,
}: SearchBrowseViewProps) {
  const [query, setQuery] = useState("");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [filter, setFilter] = useState<SearchFilter>("all");
  const [searchResult, setSearchResult] = useState<SearchPage | null>(null);
  const [recentSearches, setRecentSearches] = useState<string[]>(() =>
    loadRecentSearches()
  );
  const [sections, setSections] = useState<BrowseSection[]>([]);
  const [exploreCategories, setExploreCategories] = useState<PageRef[]>([]);
  const [exploreGlobalSections, setExploreGlobalSections] = useState<
    BrowseSection[]
  >([]);
  const [exploreHasPersonalization, setExploreHasPersonalization] =
    useState<boolean>(true);
  const [showGlobalExplore, setShowGlobalExplore] = useState(false);
  const queueActionsValue = useMemo(
    () => ({ onPlayNext, onAddToQueue }),
    [onPlayNext, onAddToQueue]
  );
  const [openPage, setOpenPage] = useState<BrowsePage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [newPlaylistName, setNewPlaylistName] = useState("");
  const [renamingPlaylist, setRenamingPlaylist] = useState(false);
  const [renameDraft, setRenameDraft] = useState("");
  const [libraryQuery, setLibraryQuery] = useState("");
  const [libraryFilter, setLibraryFilter] = useState<LibraryFilter>("all");
  const [librarySort, setLibrarySort] = useState<LibrarySort>("recent");
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [dragOverIndex, setDragOverIndex] = useState<number | null>(null);
  const searchSeqRef = useRef(0);
  const suppressSuggestionsRef = useRef(false);
  const liveSearchTimerRef = useRef<number | null>(null);

  const cacheKey = `${feedRevision}:${mode}`;
  const syncedHome = mode === "home" ? homeSectionsSynced : null;

  useEffect(() => {
    // Retain only the current sync's Home and Explore entries.
    feedCache.clear();
  }, [feedRevision]);

  useEffect(() => {
    setOpenPage(null);
    setSections([]);
    setExploreCategories([]);
    setExploreGlobalSections([]);
    setExploreHasPersonalization(false);
    setShowGlobalExplore(false);
    setError(null);
    if (mode !== "home" && mode !== "explore") {
      setLoading(false);
      return;
    }

    if (syncedHome?.length) {
      setSections(syncedHome);
      setLoading(false);
      return;
    }

    let cancelled = false;
    const cached = feedCache.get(cacheKey);
    const isFresh = cached && Date.now() - cached.fetchedAt < FEED_CACHE_TTL_MS;
    if (cached) {
      setSections(cached.sections);
      if (mode === "explore") {
        if (cached.categories) setExploreCategories(cached.categories);
        if (cached.globalSections) setExploreGlobalSections(cached.globalSections);
        if (typeof cached.hasPersonalization === "boolean") {
          setExploreHasPersonalization(cached.hasPersonalization);
        }
      }
      setLoading(false);
      if (isFresh) return;
    } else {
      setLoading(true);
    }

    if (mode === "explore") {
      const minEpoch = Number(feedRevision.split(":")[1] ?? 0) || 0;
      sanjeVibeApi
        .explorePersonalized()
        .then((res) => {
          if (cancelled) return;
          if (typeof res.epoch === "number" && res.epoch < minEpoch) return;
          feedCache.set(cacheKey, {
            sections: res.sections,
            categories: res.categories,
            globalSections: res.globalSections,
            hasPersonalization: res.hasPersonalization,
            fetchedAt: Date.now(),
          });
          if (!cancelled) {
            setExploreCategories(res.categories);
            setExploreGlobalSections(res.globalSections ?? []);
            setExploreHasPersonalization(res.hasPersonalization ?? res.sections.length > 0);
            setSections(res.sections);
          }
        })
        .catch((e: unknown) => {
          if (!cancelled && !cached) {
            setError(e instanceof Error ? e.message : String(e));
          }
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    } else {
      sanjeVibeApi
        .homeFeed()
        .then((res) => {
          if (cancelled) return;
          feedCache.set(cacheKey, { sections: res, fetchedAt: Date.now() });
          setSections(res);
        })
        .catch((e: unknown) => {
          if (!cancelled && !cached) {
            setError(e instanceof Error ? e.message : String(e));
          }
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }
    return () => {
      cancelled = true;
    };
  }, [mode, cacheKey, syncedHome]);

  const recordRecentSearch = (term: string) => {
    const clean = term.trim();
    if (!clean) return;
    setRecentSearches((prev) => {
      const next = [
        clean,
        ...prev.filter((x) => x.toLowerCase() !== clean.toLowerCase()),
      ].slice(0, 8);
      saveRecentSearches(next);
      return next;
    });
  };

  const runSearch = (
    q: string,
    f: SearchFilter,
    customParams?: string,
    saveHistory = true
  ) => {
    const trimmed = q.trim();
    if (!trimmed) return;
    if (liveSearchTimerRef.current) {
      window.clearTimeout(liveSearchTimerRef.current);
      liveSearchTimerRef.current = null;
    }
    const seq = ++searchSeqRef.current;
    suppressSuggestionsRef.current = true;
    if (saveHistory) recordRecentSearch(trimmed);
    setOpenPage(null);
    setSuggestions([]);
    setLoading(true);
    setError(null);
    sanjeVibeApi
      .search(trimmed, f, customParams)
      .then((res) => {
        if (seq === searchSeqRef.current) setSearchResult(res);
      })
      .catch((e: unknown) => {
        if (seq === searchSeqRef.current) {
          setError(e instanceof Error ? e.message : String(e));
        }
      })
      .finally(() => {
        if (seq === searchSeqRef.current) setLoading(false);
      });
  };

  // Debounced live search as user types on the Search tab
  useEffect(() => {
    if (mode !== "search") return;
    const trimmed = query.trim();
    if (!trimmed) {
      setSearchResult(null);
      setError(null);
      return;
    }
    if (suppressSuggestionsRef.current) return;
    const timer = window.setTimeout(() => {
      runSearch(trimmed, filter, undefined, false);
    }, 360);
    liveSearchTimerRef.current = timer;
    return () => {
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, mode]);

  // Trigger search whenever the top header quick-search bar submits
  useEffect(() => {
    if (mode === "search" && externalSearchSeq > 0 && externalSearchQuery.trim()) {
      setQuery(externalSearchQuery);
      runSearch(externalSearchQuery, filter);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [externalSearchSeq, mode]);

  useEffect(() => {
    if (mode !== "search" || !query.trim() || suppressSuggestionsRef.current) {
      setSuggestions([]);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      if (suppressSuggestionsRef.current) return;
      sanjeVibeApi
        .searchSuggestions(query)
        .then((res) => {
          if (!cancelled && !suppressSuggestionsRef.current) {
            setSuggestions(res);
          }
        })
        .catch(() => {
          if (!cancelled) setSuggestions([]);
        });
    }, 180);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, mode]);

  const resultSongs = useMemo(
    () =>
      (searchResult?.items ?? [])
        .filter((it): it is { type: "song"; song: Song } => it.type === "song")
        .slice(0, 8)
        .map((it) => it.song),
    [searchResult]
  );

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
        <div className="flex flex-wrap items-end justify-between gap-4 border-b border-[#272D38] pb-5">
          <div className="min-w-0 flex-1">
            {renamingPlaylist && selectedPlaylistId !== null && onRenamePlaylist ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const next = renameDraft.trim();
                  if (next) {
                    onRenamePlaylist(selectedPlaylistId, next);
                  }
                  setRenamingPlaylist(false);
                }}
                className="flex max-w-md items-center gap-2"
              >
                <input
                  type="text"
                  autoFocus
                  value={renameDraft}
                  onChange={(e) => setRenameDraft(e.target.value)}
                  className="w-full rounded-[6px] border border-[#269FD6] bg-[#12151C] px-3 py-1.5 font-editorial text-2xl text-[#F1F2F5] focus-visible:outline-none"
                />
                <button
                  type="submit"
                  aria-label="Save playlist name"
                  className="rounded-[5px] bg-[#269FD6] p-2 text-[#07080B] hover:opacity-90"
                >
                  <Check className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  onClick={() => setRenamingPlaylist(false)}
                  aria-label="Cancel rename"
                  className="rounded-[5px] border border-[#272D38] bg-[#191E28] p-2 text-[#9299A6] hover:text-[#F1F2F5]"
                >
                  <X className="h-4 w-4" />
                </button>
              </form>
            ) : (
              <div className="flex items-center gap-2.5">
                <h1 className="font-editorial truncate text-4xl text-[#F1F2F5]">
                  {playlistTitle}
                </h1>
                {selectedPlaylistId !== null && onRenamePlaylist && (
                  <button
                    type="button"
                    onClick={() => {
                      setRenameDraft(playlistTitle);
                      setRenamingPlaylist(true);
                    }}
                    title="Rename playlist"
                    aria-label="Rename playlist"
                    className="rounded-[5px] p-1.5 text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
                  >
                    <Pencil className="h-4 w-4" />
                  </button>
                )}
              </div>
            )}
            <p className="mt-1 text-sm tabular-nums text-[#9299A6]">
              {playlistSongs.length}{" "}
              {playlistSongs.length === 1 ? "track" : "tracks"}
            </p>
          </div>
          {playlistSongs.length > 0 && (
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => onDownloadCollection(playlistSongs)}
                className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-2 text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
              >
                <Download className="h-3.5 w-3.5 text-[#269FD6]" />
                Download All
              </button>
              <button
                type="button"
                onClick={() => onPlaySongs(playlistSongs, 0)}
                className="flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] transition-opacity hover:opacity-90"
              >
                <Play className="h-3.5 w-3.5 fill-current" />
                Play All
              </button>
            </div>
          )}
        </div>
        {selectedPlaylistId !== null && onRemoveFromPlaylist && playlistSongs.length > 0 ? (
          <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
            {playlistSongs.map((s, idx) => (
              <div key={`${s.id}-${idx}`} className="flex items-center gap-2 pr-2">
                <div className="min-w-0 flex-1">
                  <TrackRow
                    song={s}
                    liked={likedIds.has(s.id)}
                    onPlay={() => onPlaySongs(playlistSongs, idx)}
                    onToggleLike={() => onToggleLike(s)}
                    onDownloadOffline={() => onDownloadOffline(s)}
                    onDislike={() => onDislike(s)}
                    onAddToPlaylist={() => onAddToPlaylistPrompt(s)}
                  />
                </div>
                <button
                  type="button"
                  onClick={() => onRemoveFromPlaylist(selectedPlaylistId, s.id)}
                  title={`Remove ${s.title} from playlist`}
                  aria-label={`Remove ${s.title} from playlist`}
                  className="shrink-0 rounded p-1.5 text-[#626B79] hover:bg-[#191E28] hover:text-[#FCA5A5]"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>
        ) : (
          <SongList
            songs={playlistSongs}
            likedIds={likedIds}
            onPlay={(idx) => onPlaySongs(playlistSongs, idx)}
            onToggleLike={onToggleLike}
            onDownloadOffline={onDownloadOffline}
            onDislike={onDislike}
            onAddToPlaylist={onAddToPlaylistPrompt}
          />
        )}
      </div>
    );
  }

  if (mode === "liked") {
    const likedSongs = libraryTracks.filter((t) => t.liked).map((t) => t.song);
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex items-center justify-between border-b border-[#272D38] pb-4">
          <p className="text-sm tabular-nums text-[#9299A6]">
            {likedSongs.length} saved locally in SQLite
          </p>
          {likedSongs.length > 0 && (
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => onDownloadCollection(likedSongs)}
                className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-2 text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
              >
                <Download className="h-3.5 w-3.5 text-[#269FD6]" />
                Download All
              </button>
              <button
                type="button"
                onClick={() => onPlaySongs(likedSongs, 0)}
                className="flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] hover:opacity-90"
              >
                <Play className="h-3.5 w-3.5 fill-current" />
                Play All
              </button>
            </div>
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

  const likedSongs = useMemo(
    () => libraryTracks.filter((t) => t.liked).map((t) => t.song),
    [libraryTracks]
  );
  const downloadedIds = useMemo(
    () => new Set(downloads.map((d) => d.song.id)),
    [downloads]
  );
  const filteredTracks = useMemo(
    () =>
      mode === "library"
        ? filterAndSortLibraryTracks(
            libraryTracks,
            libraryQuery,
            libraryFilter === "playlists" ? "all" : libraryFilter,
            librarySort,
            downloadedIds
          )
        : [],
    [mode, libraryTracks, libraryQuery, libraryFilter, librarySort, downloadedIds]
  );
  const filteredPlaylists = useMemo(
    () =>
      mode === "library"
        ? filterAndSortPlaylists(playlists, libraryQuery, librarySort)
        : [],
    [mode, playlists, libraryQuery, librarySort]
  );
  const filteredSongs = useMemo(
    () => filteredTracks.map((t) => t.song),
    [filteredTracks]
  );

  if (mode === "downloads") {
    return (
      <DownloadsModeView
        downloads={downloads}
        likedIds={likedIds}
        onPlaySongs={onPlaySongs}
        onPlayNext={onPlayNext}
        onAddToQueue={onAddToQueue}
        onToggleLike={onToggleLike}
        onDownloadOffline={onDownloadOffline}
        onDislike={onDislike}
        onAddToPlaylistPrompt={onAddToPlaylistPrompt}
        onRemoveDownload={onRemoveDownload}
      />
    );
  }

  if (mode === "playlists") {
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-4 border-b border-[#272D38] pb-4">
          <p className="text-sm tabular-nums text-[#9299A6]">
            {playlists.length} local playlists
          </p>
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
    const current =
      queueSongs.find((s) => s.id === currentTrackId) ??
      manualQueue[0] ??
      queueSongs[queueIndex] ??
      null;
    const upNext = queueSongs.slice(queueIndex + 1);
    return (
      <QueueActionsContext.Provider value={queueActionsValue}>
        <div className="mx-auto max-w-[1200px] space-y-6">
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#272D38] pb-4">
            <div className="flex items-center gap-3">
              <p className="text-sm tabular-nums text-[#9299A6]">
                {manualQueue.length} next in queue · {upNext.length} up next
              </p>
              {autoplayFinding && (
                <span className="inline-flex items-center gap-1.5 rounded-full bg-[#269FD6]/15 px-2.5 py-0.5 text-[11px] font-medium text-[#269FD6]">
                  <Loader2 className="h-3 w-3 animate-spin" />
                  Finding similar track…
                </span>
              )}
            </div>
            <button
              type="button"
              onClick={() => onToggleAutoplaySimilarSongs(!autoplaySimilarSongs)}
              aria-pressed={autoplaySimilarSongs}
              className={`inline-flex items-center gap-2 rounded-full border px-3.5 py-1.5 text-xs font-medium transition-colors ${
                autoplaySimilarSongs
                  ? "border-[#269FD6]/50 bg-[#269FD6]/15 text-[#269FD6]"
                  : "border-[#272D38] bg-[#12151C] text-[#9299A6] hover:text-[#F1F2F5]"
              }`}
            >
              <InfinityIcon className="h-3.5 w-3.5" />
              AutoPlay: {autoplaySimilarSongs ? "On" : "Off"}
            </button>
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
                onPlay={() => onPlaySongs([current], 0)}
                onToggleLike={() => onToggleLike(current)}
                onDownloadOffline={() => onDownloadOffline(current)}
                onDislike={() => onDislike(current)}
                onAddToPlaylist={() => onAddToPlaylistPrompt(current)}
              />
            </section>
          )}

          {/* Tier 1: Manual Priority Queue (`Next in queue`) */}
          <section className="space-y-2">
            <div className="flex items-center justify-between">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-[#269FD6]">
                Next in queue ({manualQueue.length})
              </h2>
              {manualQueue.length > 0 && (
                <button
                  type="button"
                  onClick={onClearManualQueue}
                  className="rounded-[5px] border border-[#272D38] bg-[#12151C] px-2.5 py-1 text-[11px] font-medium text-[#9299A6] hover:border-[#EF4444]/40 hover:text-[#FCA5A5]"
                >
                  Clear queue
                </button>
              )}
            </div>
            {manualQueue.length === 0 ? (
              <div className="rounded-[10px] border border-dashed border-[#272D38] bg-[#12151C]/60 px-4 py-3 text-xs text-[#626B79]">
                Right-click any song or use the ⋯ menu to{" "}
                <strong className="text-[#9299A6]">Play Next</strong> or{" "}
                <strong className="text-[#9299A6]">Add to Queue</strong>.
              </div>
            ) : (
              <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                {manualQueue.map((song, idx) => (
                  <div
                    key={`${song.id}-m-${idx}`}
                    draggable
                    onDragStart={(e) => {
                      setDragIndex(idx);
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData("text/plain", String(idx));
                    }}
                    onDragOver={(e) => {
                      e.preventDefault();
                      e.dataTransfer.dropEffect = "move";
                      if (dragOverIndex !== idx) setDragOverIndex(idx);
                    }}
                    onDragLeave={() => {
                      if (dragOverIndex === idx) setDragOverIndex(null);
                    }}
                    onDrop={(e) => {
                      e.preventDefault();
                      const from = dragIndex;
                      setDragIndex(null);
                      setDragOverIndex(null);
                      if (from !== null && from !== idx) {
                        onMoveManualQueue(from, idx);
                      }
                    }}
                    onDragEnd={() => {
                      setDragIndex(null);
                      setDragOverIndex(null);
                    }}
                    className={`flex items-center gap-3 px-4 py-2 transition-colors hover:bg-[#191E28] ${
                      dragOverIndex === idx && dragIndex !== idx
                        ? "border-t-2 border-t-[#269FD6] bg-[#191E28]"
                        : ""
                    } ${dragIndex === idx ? "opacity-50" : ""}`}
                  >
                    <span
                      title="Drag to reorder"
                      className="cursor-grab text-[#626B79] active:cursor-grabbing"
                    >
                      <GripVertical className="h-4 w-4" />
                    </span>
                    <ArtworkImage
                      src={song.thumbnail}
                      videoId={song.id}
                      size={160}
                      alt={song.title}
                      className="h-9 w-9 shrink-0 rounded-[4px] object-cover"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[13px] font-medium text-[#F1F2F5]">
                        {song.title}
                      </div>
                      <div className="truncate text-xs text-[#9299A6]">
                        {song.artist}
                      </div>
                    </div>
                    <div className="flex items-center gap-0.5">
                      <button
                        type="button"
                        disabled={idx === 0}
                        onClick={() => onMoveManualQueue(idx, idx - 1)}
                        aria-label="Move up"
                        className="rounded p-1 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5] disabled:opacity-30"
                      >
                        <ArrowUp className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={idx === manualQueue.length - 1}
                        onClick={() => onMoveManualQueue(idx, idx + 1)}
                        aria-label="Move down"
                        className="rounded p-1 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5] disabled:opacity-30"
                      >
                        <ArrowDown className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() => onRemoveManualQueueAt(idx)}
                        aria-label={`Remove ${song.title} from queue`}
                        className="rounded p-1 text-[#9299A6] hover:bg-[#202633] hover:text-[#FCA5A5]"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </section>

          {/* Tier 2: Context Queue (`Mix - <Seed>` / `Up Next / AutoPlay`) */}
          <section className="space-y-2">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <div className="min-w-0">
                <h2 className="truncate text-xs font-semibold uppercase tracking-wider text-[#F1F2F5]">
                  {mixTitle ?? `Up Next / AutoPlay (${upNext.length})`}
                </h2>
                {mixSubtitle && (
                  <p className="truncate text-[11px] text-[#9299A6]">
                    {mixSubtitle}
                    {mixSourceLabel ? ` · ${mixSourceLabel}` : ""}
                  </p>
                )}
              </div>
              {mixTitle && (
                <span className="shrink-0 text-[11px] tabular-nums text-[#626B79]">
                  {upNext.length} tracks
                </span>
              )}
            </div>
            {upNext.length === 0 ? (
              <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 text-sm text-[#626B79]">
                {autoplaySimilarSongs
                  ? "AutoPlay is on — similar songs will be queued automatically before this track ends."
                  : "Queue is empty. Play a song or turn AutoPlay on to keep listening."}
              </div>
            ) : (
              <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                {upNext.map((s, idx) => (
                  <div
                    key={`${s.id}-u-${idx}`}
                    className="flex items-center gap-3 pr-2 hover:bg-[#191E28]"
                  >
                    <div className="min-w-0 flex-1">
                      <TrackRow
                        song={s}
                        liked={likedIds.has(s.id)}
                        flat
                        onPlay={() => onPlaySongs(queueSongs, queueIndex + 1 + idx)}
                        onToggleLike={() => onToggleLike(s)}
                        onDownloadOffline={() => onDownloadOffline(s)}
                        onDislike={() => onDislike(s)}
                        onAddToPlaylist={() => onAddToPlaylistPrompt(s)}
                      />
                    </div>
                    <button
                      type="button"
                      onClick={() => onRemoveUpNextAt(queueIndex + 1 + idx)}
                      aria-label={`Remove ${s.title} from Up Next`}
                      className="rounded p-1.5 text-[#626B79] hover:bg-[#202633] hover:text-[#FCA5A5]"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      </QueueActionsContext.Provider>
    );
  }

  if (mode === "library") {
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[#272D38] pb-4">
          <p className="text-sm tabular-nums text-[#9299A6]">
            {likedSongs.length} liked · {downloads.length} offline ·{" "}
            {playlists.length} playlists
          </p>
          {onOpenCsvImport && (
            <button
              type="button"
              onClick={onOpenCsvImport}
              className="inline-flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#269FD6] hover:border-[#269FD6]/50 hover:bg-[#191E28]"
            >
              <FileSpreadsheet className="h-3.5 w-3.5" />
              Import Spotify / CSV
            </button>
          )}
        </div>

        {/* Inline Search in Your Library + filter chips + sort */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-1.5">
            {(
              [
                { id: "all", label: "All" },
                { id: "liked", label: "Liked" },
                { id: "playlists", label: "Playlists" },
                { id: "downloads", label: "Downloads" },
              ] as const
            ).map((chip) => (
              <button
                key={chip.id}
                type="button"
                onClick={() => setLibraryFilter(chip.id)}
                className={`rounded-full px-3 py-1 text-xs font-medium transition-colors ${
                  libraryFilter === chip.id
                    ? "bg-[#269FD6] text-[#07080B]"
                    : "border border-[#272D38] bg-[#12151C] text-[#9299A6] hover:text-[#F1F2F5]"
                }`}
              >
                {chip.label}
              </button>
            ))}
          </div>

          <div className="flex items-center gap-2">
            <div className="relative">
              <SearchIcon className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#626B79]" />
              <input
                type="search"
                value={libraryQuery}
                onChange={(e) => setLibraryQuery(e.target.value)}
                placeholder="Search in Your Library..."
                className="w-48 rounded-[5px] border border-[#272D38] bg-[#12151C] py-1.5 pr-3 pl-8 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6] sm:w-56"
              />
            </div>
            <select
              aria-label="Sort library"
              value={librarySort}
              onChange={(e) => setLibrarySort(e.target.value as LibrarySort)}
              className="rounded-[5px] border border-[#272D38] bg-[#12151C] px-2.5 py-1.5 text-xs text-[#F1F2F5] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            >
              <option value="recent">Recent</option>
              <option value="az">A–Z</option>
              <option value="artist">Artist</option>
            </select>
          </div>
        </div>

        {(libraryFilter === "all" || libraryFilter === "playlists") &&
          filteredPlaylists.length > 0 && (
            <section className="space-y-3">
              <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                Playlists ({filteredPlaylists.length})
              </h2>
              <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
                {filteredPlaylists.map((pl) => (
                  <button
                    key={pl.id}
                    type="button"
                    onClick={() => onSelectPlaylist(pl.id)}
                    className="flex flex-col rounded-[8px] border border-[#272D38] bg-[#12151C] p-3.5 text-left transition-colors hover:bg-[#191E28]"
                  >
                    <div className="flex h-10 w-10 items-center justify-center rounded-[4px] border border-[#272D38] bg-[#191E28] text-[#269FD6]">
                      <ListMusic className="h-4 w-4" />
                    </div>
                    <span className="mt-2.5 truncate text-sm font-semibold text-[#F1F2F5]">
                      {pl.name}
                    </span>
                    <span className="mt-0.5 text-xs tabular-nums text-[#626B79]">
                      {pl.trackIds.length}{" "}
                      {pl.trackIds.length === 1 ? "track" : "tracks"}
                    </span>
                  </button>
                ))}
              </div>
            </section>
          )}

        {libraryFilter !== "playlists" && (
          <section className="space-y-3">
            <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
              {libraryFilter === "liked"
                ? `Liked Tracks (${filteredSongs.length})`
                : libraryFilter === "downloads"
                ? `Offline Downloads (${filteredSongs.length})`
                : `Tracks (${filteredSongs.length})`}
            </h2>
            {filteredSongs.length === 0 ? (
              <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 text-sm text-[#626B79]">
                {libraryQuery.trim()
                  ? `No tracks matching "${libraryQuery.trim()}".`
                  : "Tracks you play, like, or download appear here."}
              </div>
            ) : (
              <SongList
                songs={filteredSongs}
                likedIds={likedIds}
                onPlay={(idx) => onPlaySongs(filteredSongs, idx)}
                onToggleLike={onToggleLike}
                onDownloadOffline={onDownloadOffline}
                onDislike={onDislike}
                onAddToPlaylist={onAddToPlaylistPrompt}
              />
            )}
          </section>
        )}
      </div>
    );
  }

  if (openPage) {
    const pageSongs = openPage.sections
      .flatMap((sec) => sec.items)
      .filter((it): it is { type: "song"; song: Song } => it.type === "song")
      .map((it) => it.song);
    return (
      <div className="mx-auto max-w-[1200px] space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <button
            type="button"
            onClick={() => setOpenPage(null)}
            className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            Back
          </button>
          {pageSongs.length > 0 && (
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => onDownloadCollection(pageSongs)}
                className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-1.5 text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
              >
                <Download className="h-3.5 w-3.5 text-[#269FD6]" />
                Download All ({pageSongs.length})
              </button>
              <button
                type="button"
                onClick={() => onPlaySongs(pageSongs, 0)}
                className="flex items-center gap-1.5 rounded-[5px] bg-[#269FD6] px-4 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
              >
                <Play className="h-3.5 w-3.5 fill-current" />
                Play All
              </button>
            </div>
          )}
        </div>
        {openPage.header && (
          <div className="flex items-center gap-6 border-b border-[#272D38] pb-6">
            {openPage.header.thumbnail && (
              <ArtworkImage
                src={openPage.header.thumbnail}
                size={320}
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
            playAsCollection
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
    <QueueActionsContext.Provider value={queueActionsValue}>
    <div className="mx-auto max-w-[1200px] space-y-9">
      {mode === "home" && (
        <>
          {/* Home-level Taste Sync bar */}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="text-xs text-[#626B79]">
              {featuredSelection?.source === "homePersonalized"
                ? "Personalized from your YouTube Music & listening taste"
                : featuredSelection?.source === "tasteMix"
                ? "Built from your local listening history & taste profile"
                : "Discover music · Sign in or play songs to personalize Home"}
            </span>
            <button
              type="button"
              disabled={homeSyncing}
              onClick={onSyncTasteNow}
              className="inline-flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5] disabled:opacity-60"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 text-[#269FD6] ${homeSyncing ? "animate-spin" : ""}`}
              />
              {homeSyncing ? "Syncing Home..." : "Refresh / Sync Taste"}
            </button>
          </div>

          {/* Compact 4-column horizontal Recently Played tiles matching sanjevibe_desktop_home */}
          {recentTiles.length > 0 && (
            <section className="space-y-4">
              <div className="flex items-center justify-between">
                <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                  Recently Played
                </h2>
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
                {recentTiles.map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    onClick={() => onPlaySongs([s], 0)}
                    className="group flex items-center gap-3 rounded-[8px] border border-[#272D38]/70 bg-[#12151C] p-2.5 text-left transition-colors hover:bg-[#191E28]"
                  >
                    <ArtworkImage
                      src={s.thumbnail}
                      videoId={s.id}
                      size={160}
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

          {/* Featured Editorial Hero Banner Card (taste-synced from Rust engine) */}
          {!loading &&
            (featuredSelection?.title || heroItem) && (() => {
              const useTaste = Boolean(featuredSelection?.title);
              const badge = useTaste
                ? featuredSelection!.badge
                : "Featured Selection";
              const title = useTaste
                ? featuredSelection!.title
                : heroItem!.type === "song"
                ? heroItem!.song.title
                : heroItem!.page.title;
              const subtitle = useTaste
                ? featuredSelection!.subtitle ||
                  "Curated live from your listening taste."
                : heroItem!.type === "song"
                ? heroItem!.song.artist
                : heroItem!.page.subtitle ||
                  "Curated selection fetched live from InnerTube.";
              const thumb = useTaste
                ? featuredSelection!.thumbnail
                : heroItem!.type === "song"
                ? heroItem!.song.thumbnail
                : heroItem!.page.thumbnail;
              const videoId = useTaste
                ? featuredSelection!.seedSong?.id ?? null
                : heroItem!.type === "song"
                ? heroItem!.song.id
                : null;

              const handleOpenFeatured = () => {
                if (useTaste && featuredSelection!.tracks.length > 0) {
                  setOpenPage({
                    header: {
                      title: featuredSelection!.title,
                      subtitle: featuredSelection!.subtitle,
                      thumbnail: featuredSelection!.thumbnail,
                    },
                    sections: [
                      {
                        title: featuredSelection!.badge,
                        items: featuredSelection!.tracks.map((song) => ({
                          type: "song" as const,
                          song,
                        })),
                      },
                    ],
                  });
                } else if (useTaste && featuredSelection!.pageRef) {
                  handleOpenRef(featuredSelection!.pageRef);
                } else if (heroItem) {
                  if (heroItem.type === "song") {
                    onPlaySongs([heroItem.song], 0);
                  } else {
                    handleOpenRef(heroItem.page);
                  }
                }
              };

              const handleAutoMixFeatured = () => {
                if (useTaste && featuredSelection!.tracks.length > 0) {
                  onAutoMixQueue(featuredSelection!.tracks);
                  return;
                }
                const targetRef = useTaste
                  ? featuredSelection!.pageRef
                  : heroItem?.type === "page"
                  ? heroItem.page
                  : null;
                if (targetRef) {
                  setLoading(true);
                  sanjeVibeApi
                    .browsePage(
                      targetRef.kind,
                      targetRef.id,
                      targetRef.params ?? undefined
                    )
                    .then((page) => {
                      const songs = page.sections
                        .flatMap((sec) => sec.items)
                        .filter(
                          (it): it is { type: "song"; song: Song } =>
                            it.type === "song"
                        )
                        .map((it) => it.song);
                      if (songs.length > 0) {
                        onAutoMixQueue(songs);
                      } else {
                        onNavigateAutoMix();
                      }
                    })
                    .catch(() => onNavigateAutoMix())
                    .finally(() => setLoading(false));
                  return;
                }
                if (heroItem?.type === "song") {
                  onAutoMixQueue([heroItem.song]);
                  return;
                }
                onNavigateAutoMix();
              };

              return (
                <section>
                  <article className="grid grid-cols-1 overflow-hidden rounded-[10px] border border-[#272D38] bg-[#12151C] md:grid-cols-12">
                    <div className="flex flex-col justify-between gap-6 p-7 md:col-span-6 lg:p-8">
                      <div className="space-y-2.5">
                        <span className="block text-[11px] font-semibold uppercase tracking-wider text-[#269FD6]">
                          {badge}
                        </span>
                        <h2 className="font-editorial text-4xl leading-tight text-[#F1F2F5]">
                          {title}
                        </h2>
                        <p className="max-w-md text-sm leading-relaxed text-[#9299A6]">
                          {subtitle}
                        </p>
                      </div>
                      <div className="flex flex-wrap items-center gap-3">
                        <button
                          type="button"
                          onClick={handleOpenFeatured}
                          className="inline-flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2.5 text-sm font-semibold text-[#07080B] transition-opacity hover:opacity-90"
                        >
                          <Play className="h-4 w-4 fill-current" />
                          Open
                        </button>
                        <button
                          type="button"
                          onClick={handleAutoMixFeatured}
                          className="inline-flex items-center gap-2 rounded-[5px] border border-[#272D38] bg-[#202633] px-5 py-2.5 text-sm font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
                        >
                          <Activity className="h-4 w-4 text-[#269FD6]" />
                          AutoMix
                        </button>
                        <button
                          type="button"
                          onClick={onSyncTasteNow}
                          title="Refresh taste-synced selection"
                          aria-label="Sync taste now"
                          className="inline-flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-2.5 text-xs font-medium text-[#9299A6] transition-colors hover:text-[#F1F2F5]"
                        >
                          <RefreshCw className="h-3.5 w-3.5" />
                          Sync
                        </button>
                      </div>
                    </div>
                    <div className="relative min-h-[220px] bg-[#07080B] md:col-span-6">
                      <ArtworkImage
                        src={thumb}
                        videoId={videoId}
                        size={600}
                        alt={title}
                        className="h-full w-full object-cover"
                      />
                    </div>
                  </article>
                </section>
              );
            })()}
        </>
      )}

      {mode === "explore" && (
        <section className="space-y-4">
          {exploreCategories.length > 0 && (
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
              {exploreCategories.slice(0, 4).map((cat, idx) => {
                const Icon = categoryIcon(cat.title);
                const fallbackColors = ["#269FD6", "#22C55E", "#FF3D87", "#F59E0B"];
                const accent = argbToHex(
                  cat.color,
                  fallbackColors[idx % fallbackColors.length]
                );
                return (
                  <button
                    key={`${cat.id}-${cat.title}`}
                    type="button"
                    onClick={() => handleOpenRef(cat)}
                    className="group relative flex items-center gap-3 overflow-hidden rounded-[8px] border border-[#272D38] bg-[#12151C] px-4 py-3 text-left transition-colors hover:border-[#3A4354] hover:bg-[#191E28]"
                  >
                    <span
                      className="absolute top-0 bottom-0 left-0 w-1"
                      style={{ backgroundColor: accent }}
                    />
                    <Icon
                      className="h-4 w-4 shrink-0"
                      style={{ color: accent }}
                    />
                    <span className="min-w-0 flex-1 truncate text-[13.5px] font-medium text-[#F1F2F5]">
                      {cat.title}
                    </span>
                    <ChevronRight className="h-4 w-4 shrink-0 text-[#626B79] transition-transform group-hover:translate-x-0.5 group-hover:text-[#F1F2F5]" />
                  </button>
                );
              })}
            </div>
          )}
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#272D38] pb-3">
            <p className="text-xs text-[#9299A6]">
              {tasteProfile && tasteProfile.topArtists.length > 0
                ? "Releases & trending picks ranked for your listening taste."
                : "New releases, charts, and curated listening rooms fetched live from InnerTube."}
            </p>
          </div>
        </section>
      )}

      {mode === "search" && (
        <section className="space-y-4">
          {/* Single wide rounded Stitch search bar with inline clear button */}
          <form
            onSubmit={(e) => {
              e.preventDefault();
              runSearch(query, filter);
            }}
            className="relative w-full"
          >
            <SearchIcon className="pointer-events-none absolute top-1/2 left-4 h-4 w-4 -translate-y-1/2 text-[#9299A6]" />
            <input
              type="text"
              value={query}
              onChange={(e) => {
                suppressSuggestionsRef.current = false;
                setQuery(e.target.value);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  runSearch(query, filter);
                } else if (e.key === "Escape") {
                  setSuggestions([]);
                }
              }}
              onBlur={() => {
                setTimeout(() => setSuggestions([]), 150);
              }}
              placeholder="Search songs, albums, artists, videos, playlists..."
              className="w-full rounded-[10px] border border-[#272D38] bg-[#12151C] py-3 pr-11 pl-11 text-[14px] text-[#F1F2F5] placeholder-[#626B79] transition-colors focus-visible:border-[#269FD6]/70 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]/50"
            />
            {query && (
              <button
                type="button"
                aria-label="Clear search"
                onClick={() => {
                  setQuery("");
                  setSearchResult(null);
                  setSuggestions([]);
                  setError(null);
                }}
                className="absolute top-1/2 right-3 -translate-y-1/2 rounded-full p-1 text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
              >
                <X className="h-4 w-4" />
              </button>
            )}
            {suggestions.length > 0 && (
              <ul className="absolute z-20 mt-1.5 w-full divide-y divide-[#272D38]/70 overflow-hidden rounded-[10px] border border-[#272D38] bg-[#12151C] shadow-2xl">
                {suggestions.slice(0, 6).map((s) => (
                  <li key={s}>
                    <button
                      type="button"
                      onMouseDown={(e) => {
                        e.preventDefault();
                        setQuery(s);
                        runSearch(s, filter);
                      }}
                      className="flex w-full items-center gap-2.5 px-4 py-2.5 text-left text-sm text-[#F1F2F5] hover:bg-[#191E28]"
                    >
                      <SearchIcon className="h-3.5 w-3.5 shrink-0 text-[#626B79]" />
                      <span className="truncate">{s}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </form>

          {/* Filter pills directly underneath search bar */}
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
                  className={`rounded-full border px-4 py-1.5 text-xs font-medium transition-colors ${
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

      {/* Search loading skeleton matching exact Stitch results layout */}
      {loading && mode === "search" && (
        <div className="space-y-8">
          <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
            <div className="h-64 animate-pulse rounded-[12px] border border-[#272D38] bg-[#12151C] lg:col-span-5" />
            <div className="h-64 animate-pulse rounded-[12px] border border-[#272D38] bg-[#12151C] lg:col-span-7" />
          </div>
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-4">
            {[0, 1, 2, 3].map((i) => (
              <div
                key={i}
                className="h-56 animate-pulse rounded-[10px] border border-[#272D38] bg-[#12151C]"
              />
            ))}
          </div>
        </div>
      )}

      {loading && mode !== "search" && (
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
        <div className="flex flex-col items-center justify-center rounded-[12px] border border-[#EF4444]/40 bg-[#1A1014] px-6 py-8 text-center">
          <AlertTriangle className="h-6 w-6 text-[#FCA5A5]" />
          <p className="mt-2 text-sm font-medium text-[#FCA5A5]">{error}</p>
          {mode === "search" && query.trim() && (
            <button
              type="button"
              onClick={() => runSearch(query, filter)}
              className="mt-4 rounded-[5px] bg-[#269FD6] px-4 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
            >
              Retry Search
            </button>
          )}
        </div>
      )}

      {/* Search Initial Empty State: Recent Searches + Quick Taste Picks + Browse Moods */}
      {mode === "search" && !searchResult && !loading && !error && (
        <div className="space-y-8 pt-2">
          {recentSearches.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between">
                <h2 className="flex items-center gap-2 font-display text-sm font-semibold text-[#F1F2F5]">
                  <Clock className="h-4 w-4 text-[#626B79]" />
                  Recent Searches
                </h2>
                <button
                  type="button"
                  onClick={() => {
                    setRecentSearches([]);
                    saveRecentSearches([]);
                  }}
                  className="text-xs text-[#626B79] hover:text-[#F1F2F5]"
                >
                  Clear all
                </button>
              </div>
              <div className="flex flex-wrap gap-2">
                {recentSearches.map((term) => (
                  <button
                    key={term}
                    type="button"
                    onClick={() => {
                      setQuery(term);
                      runSearch(term, filter);
                    }}
                    className="rounded-full border border-[#272D38] bg-[#12151C] px-3.5 py-1.5 text-xs text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50 hover:bg-[#191E28]"
                  >
                    {term}
                  </button>
                ))}
              </div>
            </section>
          )}

          {tasteProfile && tasteProfile.topArtists.length > 0 && (
            <section className="space-y-3">
              <h2 className="font-display text-sm font-semibold text-[#F1F2F5]">
                Quick Taste Picks
              </h2>
              <div className="flex flex-wrap gap-2">
                {tasteProfile.topArtists.slice(0, 8).map((a) => (
                  <button
                    key={a.name}
                    type="button"
                    onClick={() => {
                      setQuery(a.name);
                      runSearch(a.name, filter);
                    }}
                    className="rounded-full border border-[#269FD6]/30 bg-[#269FD6]/10 px-3.5 py-1.5 text-xs font-medium text-[#269FD6] transition-colors hover:bg-[#269FD6]/20"
                  >
                    {a.name}
                  </button>
                ))}
              </div>
              {tasteProfile.recentTracks.length > 0 && (
                <div className="grid grid-cols-1 gap-3 pt-1 sm:grid-cols-2 lg:grid-cols-4">
                  {tasteProfile.recentTracks.slice(0, 4).map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() =>
                        onPlaySongs([s], 0)
                      }
                      className="group flex items-center gap-3 rounded-[8px] border border-[#272D38]/70 bg-[#12151C] p-2.5 text-left transition-colors hover:bg-[#191E28]"
                    >
                      <ArtworkImage
                        src={s.thumbnail}
                        videoId={s.id}
                        size={160}
                        alt={s.title}
                        className="h-11 w-11 shrink-0 rounded-[4px] object-cover"
                      />
                      <div className="min-w-0">
                        <p className="truncate text-[13px] font-medium text-[#F1F2F5] group-hover:text-[#269FD6]">
                          {s.title}
                        </p>
                        <p className="truncate text-xs text-[#9299A6]">
                          {s.artist}
                        </p>
                      </div>
                    </button>
                  ))}
                </div>
              )}
            </section>
          )}

          <section className="space-y-3">
            <h2 className="font-display text-sm font-semibold text-[#F1F2F5]">
              Browse Moods
            </h2>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
              {QUICK_MOODS.map((mood) => (
                <button
                  key={mood}
                  type="button"
                  onClick={() => {
                    setQuery(mood);
                    runSearch(mood, "all");
                  }}
                  className="rounded-[8px] border border-[#272D38] bg-[#12151C] px-3.5 py-3 text-left text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50 hover:bg-[#191E28]"
                >
                  {mood}
                </button>
              ))}
            </div>
          </section>
        </div>
      )}

      {/* Search No Results recovery card */}
      {mode === "search" &&
        searchResult &&
        !loading &&
        !searchResult.top &&
        searchResult.items.length === 0 && (
          <div className="flex flex-col items-center justify-center rounded-[12px] border border-[#272D38] bg-[#12151C] px-6 py-12 text-center">
            <SearchIcon className="h-7 w-7 text-[#626B79]" />
            <h3 className="mt-3 text-sm font-semibold text-[#F1F2F5]">
              No matches for &ldquo;{query}&rdquo;
            </h3>
            <p className="mt-1 text-xs text-[#9299A6]">
              Try a broader keyword or switch the filter chip back to All.
            </p>
            <button
              type="button"
              onClick={() => {
                setQuery("");
                setFilter("all");
                setSearchResult(null);
              }}
              className="mt-4 rounded-[5px] border border-[#272D38] bg-[#191E28] px-4 py-1.5 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50"
            >
              Clear Search
            </button>
          </div>
        )}

      {/* Search results: Exact Stitch 12-col split + Albums 4-col grid + Videos/Playlists 2-col row */}
      {mode === "search" &&
        searchResult &&
        !loading &&
        (searchResult.top || searchResult.items.length > 0) && (() => {
          const pages = searchResult.items.filter(
            (x): x is { type: "page"; page: PageRef } => x.type === "page"
          );
          const albums = pages
            .filter((x) => x.page.kind === "album" || x.page.kind === "artist")
            .slice(0, 4);
          const playlistsOnly = pages
            .filter((x) => x.page.kind === "playlist")
            .slice(0, 4);
          const extraVideos = searchResult.items
            .filter((it): it is { type: "song"; song: Song } => it.type === "song")
            .slice(filter === "videos" ? 0 : 8, filter === "videos" ? 8 : 12)
            .map((it) => it.song);

          return (
            <div className="space-y-8">
              <section className="grid grid-cols-1 items-start gap-6 lg:grid-cols-12">
                {searchResult.top && (
                  <div className="space-y-3 lg:col-span-5">
                    <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                      Top Result
                    </h2>
                    <TopResultCard
                      item={searchResult.top}
                      onPlaySong={(s) => onPlaySongs([s], 0)}
                      onAutoMixSong={(s) => onAutoMixQueue([s])}
                      onOpenRef={handleOpenRef}
                    />
                  </div>
                )}

                <div
                  className={`space-y-3 ${
                    searchResult.top ? "lg:col-span-7" : "lg:col-span-12"
                  }`}
                >
                  <div className="flex items-center justify-between">
                    <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                      Songs
                    </h2>
                    {filter === "all" && resultSongs.length > 0 && (
                      <button
                        type="button"
                        onClick={() => {
                          setFilter("songs");
                          runSearch(query, "songs");
                        }}
                        className="text-xs font-medium text-[#269FD6] hover:underline"
                      >
                        View all songs
                      </button>
                    )}
                  </div>
                  <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                    {resultSongs.map((song, idx) => (
                      <TrackRow
                        key={`${song.id}-${idx}`}
                        song={song}
                        liked={likedIds.has(song.id)}
                        highlight={currentTrackId === song.id}
                        onPlay={() => onPlaySongs([song], 0)}
                        onToggleLike={() => onToggleLike(song)}
                        onDownloadOffline={() => onDownloadOffline(song)}
                        onDislike={() => onDislike(song)}
                        onAddToPlaylist={() => onAddToPlaylistPrompt(song)}
                        flat
                      />
                    ))}
                  </div>
                </div>
              </section>

              {/* Middle row: Albums 4-column grid (no purple mockup border) */}
              {albums.length > 0 && (
                <section className="space-y-4">
                  <div className="border-b border-[#272D38] pb-2.5">
                    <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                      Albums
                    </h2>
                  </div>
                  <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4">
                    {albums.map((x, idx) => (
                      <MediaCard
                        key={`${x.page.id}-${idx}`}
                        title={x.page.title}
                        subtitle={
                          x.page.subtitle || x.page.kind.toUpperCase()
                        }
                        thumbnail={x.page.thumbnail}
                        onClick={() => handleOpenRef(x.page)}
                      />
                    ))}
                  </div>
                </section>
              )}

              {/* Bottom 2-column row: Videos (16:9) + Playlists */}
              {(extraVideos.length > 0 || playlistsOnly.length > 0) && (
                <section className="grid grid-cols-1 gap-6 lg:grid-cols-12">
                  {extraVideos.length > 0 && (
                    <div
                      className={`space-y-3 ${
                        playlistsOnly.length > 0 ? "lg:col-span-6" : "lg:col-span-12"
                      }`}
                    >
                      <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                        Videos
                      </h2>
                      <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                        {extraVideos.map((v, idx) => (
                          <button
                            key={`${v.id}-${idx}`}
                            type="button"
                            onClick={() => onPlaySongs([v], 0)}
                            className="flex w-full items-center gap-3.5 px-4 py-2.5 text-left transition-colors hover:bg-[#191E28]"
                          >
                            <ArtworkImage
                              src={v.thumbnail}
                              videoId={v.id}
                              size={320}
                              alt={v.title}
                              className="aspect-video w-20 shrink-0 rounded-[4px] bg-[#07080B] object-cover"
                            />
                            <div className="min-w-0 flex-1">
                              <div className="truncate text-[13.5px] font-medium text-[#F1F2F5]">
                                {v.title}
                              </div>
                              <div className="truncate text-xs text-[#9299A6]">
                                {v.artist}
                              </div>
                            </div>
                            {v.duration > 0 && (
                              <span className="text-xs tabular-nums text-[#626B79]">
                                {formatTime(v.duration)}
                              </span>
                            )}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {playlistsOnly.length > 0 && (
                    <div
                      className={`space-y-3 ${
                        extraVideos.length > 0 ? "lg:col-span-6" : "lg:col-span-12"
                      }`}
                    >
                      <h2 className="font-display text-lg font-semibold text-[#F1F2F5]">
                        Playlists
                      </h2>
                      <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
                        {playlistsOnly.map((pl, idx) => (
                          <button
                            key={`${pl.page.id}-${idx}`}
                            type="button"
                            onClick={() => handleOpenRef(pl.page)}
                            className="flex w-full items-center gap-3.5 px-4 py-2.5 text-left transition-colors hover:bg-[#191E28]"
                          >
                            {pl.page.thumbnail ? (
                              <ArtworkImage
                                src={pl.page.thumbnail}
                                size={160}
                                alt={pl.page.title}
                                className="h-11 w-11 shrink-0 rounded-[4px] object-cover"
                              />
                            ) : (
                              <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-[4px] bg-[#191E28] text-[#269FD6]">
                                <ListMusic className="h-5 w-5" />
                              </span>
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="truncate text-[13.5px] font-medium text-[#F1F2F5]">
                                {pl.page.title}
                              </div>
                              <div className="truncate text-xs text-[#9299A6]">
                                {pl.page.subtitle || "Playlist"}
                              </div>
                            </div>
                            <MoreHorizontal className="h-4 w-4 shrink-0 text-[#626B79]" />
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </section>
              )}
            </div>
          );
        })()}

      {mode === "explore" &&
        !loading &&
        !exploreHasPersonalization &&
        sections.length === 0 &&
        !error && (
          <div className="flex flex-col items-center justify-center rounded-[12px] border border-[#272D38] bg-[#12151C] px-6 py-12 text-center">
            <Sparkles className="h-7 w-7 text-[#269FD6]" />
            <h3 className="mt-3 text-base font-semibold text-[#F1F2F5]">
              Connect YouTube Music to Personalize Explore
            </h3>
            <p className="mt-1.5 max-w-md text-xs leading-relaxed text-[#9299A6]">
              Explore hides unrelated regional charts until you import your
              YouTube Music session or play a few songs locally.
            </p>
            <div className="mt-5 flex flex-wrap justify-center gap-2.5">
              <button
                type="button"
                onClick={onReconnectYtMusic}
                className="rounded-[5px] bg-[#269FD6] px-4 py-2 text-xs font-semibold text-[#07080B] hover:opacity-90"
              >
                Connect YouTube Music
              </button>
              <button
                type="button"
                onClick={onNavigateSearch}
                className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-4 py-2 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50"
              >
                Search Songs
              </button>
            </div>
          </div>
        )}

      {mode === "home" &&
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
            ranked={false}
            likedIds={likedIds}
            onPlaySongs={onPlaySongs}
            onOpenRef={handleOpenRef}
            onToggleLike={onToggleLike}
            onDownloadOffline={onDownloadOffline}
            onDislike={onDislike}
            onAddToPlaylist={onAddToPlaylistPrompt}
          />
        ))}

      {/* Collapsed secondary toggle for unfiltered Global / Regional releases on Explore */}
      {mode === "explore" && !loading && exploreGlobalSections.length > 0 && (
        <section className="space-y-4 border-t border-[#272D38] pt-5">
          <button
            type="button"
            onClick={() => setShowGlobalExplore((v) => !v)}
            className="inline-flex items-center gap-2 rounded-[6px] border border-[#272D38] bg-[#12151C] px-4 py-2 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
          >
            <ChevronRight
              className={`h-3.5 w-3.5 transition-transform ${
                showGlobalExplore ? "rotate-90" : ""
              }`}
            />
            {showGlobalExplore
              ? "Hide Global / Regional Releases"
              : "Browse Global / Regional"}
          </button>
          {showGlobalExplore &&
            exploreGlobalSections.map((sec, idx) => (
              <StitchSection
                key={`global-${sec.title}-${idx}`}
                section={sec}
                variant="grid"
                ranked={false}
                likedIds={likedIds}
                onPlaySongs={onPlaySongs}
                onOpenRef={handleOpenRef}
                onToggleLike={onToggleLike}
                onDownloadOffline={onDownloadOffline}
                onDislike={onDislike}
                onAddToPlaylist={onAddToPlaylistPrompt}
              />
            ))}
        </section>
      )}
    </div>
    </QueueActionsContext.Provider>
  );
});

function StitchSection({
  playAsCollection = false,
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
  playAsCollection?: boolean;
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

  // Album and playlist pages retain their track order. Discovery cards seed a Mix.
  const playItem = (song: Song) => {
    const index = playAsCollection ? sectionSongs.indexOf(song) : -1;
    if (index >= 0) onPlaySongs(sectionSongs, index);
    else onPlaySongs([song], 0);
  };

  if (variant === "grid") {
    return (
      <section className="sv-offscreen-shelf space-y-4">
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
                  thumbnail={item.page.thumbnail}
                  badge={ranked ? `#0${idx + 1}` : undefined}
                  onClick={() => onOpenRef(item.page)}
                />
              );
            }
            const s = item.song;
            return (
              <MediaCard
                key={`${s.id}-${idx}`}
                title={s.title}
                subtitle={s.artist}
                thumbnail={s.thumbnail}
                videoId={s.id}
                queueSong={s}
                badge={ranked ? `#0${idx + 1}` : undefined}
                onClick={() => playItem(s)}
              />
            );
          })}
        </div>
      </section>
    );
  }

  return (
    <section className="sv-offscreen-shelf space-y-3">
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
                  <ArtworkImage
                    src={item.page.thumbnail}
                    size={160}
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
          return (
            <TrackRow
              key={`${s.id}-${idx}`}
              song={s}
              liked={likedIds.has(s.id)}
              flat
              onPlay={() => playItem(s)}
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
  videoId,
  queueSong,
  badge,
  onClick,
}: {
  title: string;
  subtitle: string;
  thumbnail: string | null | undefined;
  videoId?: string | null;
  queueSong?: Song;
  badge?: string;
  onClick: () => void;
}) {
  const { onPlayNext, onAddToQueue } = useContext(QueueActionsContext);
  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onClick}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onClick();
        }
      }}
      onContextMenu={(e) => {
        if (!queueSong) return;
        e.preventDefault();
        onAddToQueue(queueSong);
      }}
      className="group flex cursor-pointer flex-col gap-3 rounded-[8px] border border-[#272D38]/70 bg-[#12151C] p-3 text-left transition-colors hover:border-[#272D38] hover:bg-[#191E28]"
    >
      <div className="relative aspect-square w-full overflow-hidden rounded-[4px] bg-[#07080B]">
        {thumbnail || videoId ? (
          <ArtworkImage
            src={thumbnail}
            videoId={videoId}
            size={544}
            alt={title}
            className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center bg-[#141923] p-4 text-center">
            <span className="font-editorial line-clamp-2 text-lg leading-tight text-[#F1F2F5]/85">
              {title}
            </span>
            {subtitle && (
              <span className="mt-1 line-clamp-1 text-[10px] uppercase tracking-wider text-[#626B79]">
                {subtitle}
              </span>
            )}
          </div>
        )}
        {badge && (
          <span className="absolute top-2 left-2 rounded-[4px] bg-[#07080B]/85 px-2 py-0.5 text-[11px] font-semibold tabular-nums text-[#269FD6]">
            {badge}
          </span>
        )}
        {queueSong && (
          <div className="absolute right-2.5 top-2.5 flex gap-1 opacity-0 transition-opacity group-hover:opacity-100">
            <button
              type="button"
              title="Play Next"
              aria-label={`Play ${title} next`}
              onClick={(e) => {
                e.stopPropagation();
                onPlayNext(queueSong);
              }}
              className="flex h-7 w-7 items-center justify-center rounded-full bg-[#07080B]/85 text-[#F1F2F5] hover:text-[#269FD6]"
            >
              <ListEnd className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              title="Add to Queue"
              aria-label={`Add ${title} to queue`}
              onClick={(e) => {
                e.stopPropagation();
                onAddToQueue(queueSong);
              }}
              className="flex h-7 w-7 items-center justify-center rounded-full bg-[#07080B]/85 text-[#F1F2F5] hover:text-[#269FD6]"
            >
              <ListPlus className="h-3.5 w-3.5" />
            </button>
          </div>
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
    </div>
  );
}

function TopResultCard({
  item,
  onPlaySong,
  onAutoMixSong,
  onOpenRef,
}: {
  item: BrowseItem;
  onPlaySong: (s: Song) => void;
  onAutoMixSong: (s: Song) => void;
  onOpenRef: (p: PageRef) => void;
}) {
  const { onPlayNext, onAddToQueue } = useContext(QueueActionsContext);
  const [menuOpen, setMenuOpen] = useState(false);
  const isSong = item.type === "song";
  const isArtist = !isSong && item.page.kind === "artist";
  const title = isSong ? item.song.title : item.page.title;
  const subtitle = isSong
    ? item.song.artist
    : item.page.subtitle || item.page.kind.toUpperCase();
  const thumb = isSong ? item.song.thumbnail : item.page.thumbnail;
  const videoId = isSong ? item.song.id : null;

  return (
    <article className="relative flex flex-col justify-between gap-6 rounded-[10px] border border-[#272D38] bg-[#12151C] p-6">
      <div className="flex items-center gap-4">
        {(thumb || videoId) && (
          <ArtworkImage
            src={thumb}
            videoId={videoId}
            size={240}
            alt={title}
            className={`h-24 w-24 shrink-0 border border-[#272D38] object-cover ${
              isArtist ? "rounded-full" : "rounded-[6px]"
            }`}
          />
        )}
        <div className="min-w-0">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-[#269FD6]">
            {isSong
              ? "Song · Best Match"
              : `${item.page.kind} · Best Match`}
          </span>
          <h3 className="font-editorial mt-1 truncate text-3xl leading-tight text-[#F1F2F5]">
            {title}
          </h3>
          <p className="mt-1 truncate text-sm text-[#9299A6]">{subtitle}</p>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2.5">
        <button
          type="button"
          onClick={() =>
            isSong ? onPlaySong(item.song) : onOpenRef(item.page)
          }
          className="inline-flex items-center gap-2 rounded-full bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] transition-opacity hover:opacity-90"
        >
          <Play className="h-3.5 w-3.5 fill-current" />
          {isSong ? "Play Radio" : "Open"}
        </button>
        {isSong && (
          <button
            type="button"
            onClick={() => onAutoMixSong(item.song)}
            className="inline-flex items-center gap-1.5 rounded-full border border-[#272D38] bg-[#191E28] px-4 py-2 text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50"
          >
            <Activity className="h-3.5 w-3.5 text-[#269FD6]" />
            AutoMix
          </button>
        )}
        {isSong && (
          <div className="relative ml-auto">
            <button
              type="button"
              aria-label="More options"
              onClick={() => setMenuOpen((v) => !v)}
              className="rounded-full p-2 text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
            >
              <MoreHorizontal className="h-4 w-4" />
            </button>
            {menuOpen && (
              <div
                onMouseLeave={() => setMenuOpen(false)}
                className="absolute right-0 z-30 mt-1 w-44 rounded-[8px] border border-[#272D38] bg-[#12151C] p-1 shadow-2xl"
              >
                <button
                  type="button"
                  onClick={() => {
                    onPlayNext(item.song);
                    setMenuOpen(false);
                  }}
                  className="flex w-full items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-left text-xs text-[#F1F2F5] hover:bg-[#191E28]"
                >
                  <ListEnd className="h-3.5 w-3.5 text-[#269FD6]" />
                  Play Next
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onAddToQueue(item.song);
                    setMenuOpen(false);
                  }}
                  className="flex w-full items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-left text-xs text-[#F1F2F5] hover:bg-[#191E28]"
                >
                  <ListPlus className="h-3.5 w-3.5 text-[#269FD6]" />
                  Add to Queue
                </button>
              </div>
            )}
          </div>
        )}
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
  const { onPlayNext, onAddToQueue } = useContext(QueueActionsContext);
  const [menuOpen, setMenuOpen] = useState(false);
  const dl = useDownloadEntry(song.id);
  const dlStatus = dl?.status ?? null;
  const dlPct =
    dl && dl.totalBytes > 0
      ? Math.round((dl.bytesDownloaded / dl.totalBytes) * 100)
      : null;
  return (
    <div
      onContextMenu={(e) => {
        e.preventDefault();
        setMenuOpen(true);
      }}
      className={`sv-offscreen-row group relative flex items-center gap-3.5 px-4 py-2.5 transition-colors ${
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
        <ArtworkImage
          src={song.thumbnail}
          videoId={song.id}
          size={160}
          alt={song.title}
          className="h-full w-full object-cover"
        />
        <span className="absolute inset-0 flex items-center justify-center bg-black/55 opacity-0 transition-opacity group-hover:opacity-100">
          <Play className="h-4 w-4 fill-[#F1F2F5] text-[#F1F2F5]" />
        </span>
      </button>

      <button type="button" onClick={onPlay} className="min-w-0 flex-1 text-left">
        <div
          className={`truncate text-[13.5px] font-medium ${
            highlight ? "text-[#269FD6]" : "text-[#F1F2F5]"
          }`}
        >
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
          title={
            dlStatus === "completed"
              ? "Offline Ready (click to remove)"
              : dlStatus === "downloading"
              ? `Downloading${dlPct !== null ? ` ${dlPct}%` : "..."}`
              : dlStatus === "queued"
              ? "Queued for download"
              : dlStatus === "failed"
              ? dl?.error ?? "Download failed (click to retry)"
              : "Download offline"
          }
          aria-label={
            dlStatus === "completed"
              ? `Remove offline copy of ${song.title}`
              : `Download ${song.title} offline`
          }
          className={`flex items-center gap-1 rounded-[5px] p-1.5 hover:bg-[#202633] ${
            dlStatus === "completed"
              ? "text-[#22C55E]"
              : dlStatus === "downloading" || dlStatus === "queued"
              ? "text-[#269FD6]"
              : dlStatus === "failed"
              ? "text-[#EF4444]"
              : "text-[#9299A6] hover:text-[#F1F2F5]"
          }`}
        >
          {dlStatus === "completed" ? (
            <Check className="h-3.5 w-3.5" />
          ) : dlStatus === "downloading" || dlStatus === "queued" ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Download className="h-3.5 w-3.5" />
          )}
          {dlStatus === "downloading" && dlPct !== null && (
            <span className="text-[10px] tabular-nums">{dlPct}%</span>
          )}
        </button>
        <button
          type="button"
          onClick={() => void sanjeVibeApi.moreLikeThis(song).catch(() => {})}
          title="More like this"
          aria-label="More like this"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#22C55E]"
        >
          <Sparkles className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={onDislike}
          aria-label="Not interested"
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
        >
          <ThumbsDown className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => onAddToQueue(song)}
          title="Add to Queue"
          aria-label={`Add ${song.title} to queue`}
          className="rounded-[5px] p-1.5 text-[#9299A6] opacity-75 transition-opacity hover:bg-[#202633] hover:text-[#269FD6] group-hover:opacity-100"
        >
          <ListPlus className="h-3.5 w-3.5" />
        </button>
        <div className="relative">
          <button
            type="button"
            onClick={() => setMenuOpen((v) => !v)}
            aria-label={`More actions for ${song.title}`}
            className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
          >
            <MoreHorizontal className="h-3.5 w-3.5" />
          </button>
          {menuOpen && (
            <div
              onMouseLeave={() => setMenuOpen(false)}
              className="absolute right-0 z-30 mt-1 w-44 rounded-[8px] border border-[#272D38] bg-[#12151C] p-1 shadow-2xl"
            >
              <button
                type="button"
                onClick={() => {
                  onPlayNext(song);
                  setMenuOpen(false);
                }}
                className="flex w-full items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-left text-xs text-[#F1F2F5] hover:bg-[#191E28]"
              >
                <ListEnd className="h-3.5 w-3.5 text-[#269FD6]" />
                Play Next
              </button>
              <button
                type="button"
                onClick={() => {
                  onAddToQueue(song);
                  setMenuOpen(false);
                }}
                className="flex w-full items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-left text-xs text-[#F1F2F5] hover:bg-[#191E28]"
              >
                <ListPlus className="h-3.5 w-3.5 text-[#269FD6]" />
                Add to Queue
              </button>
              <button
                type="button"
                onClick={() => {
                  onAddToPlaylist();
                  setMenuOpen(false);
                }}
                className="flex w-full items-center gap-2 rounded-[5px] px-2.5 py-1.5 text-left text-xs text-[#F1F2F5] hover:bg-[#191E28]"
              >
                <Plus className="h-3.5 w-3.5 text-[#9299A6]" />
                Add to Playlist
              </button>
            </div>
          )}
        </div>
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

const DownloadsModeView = memo(function DownloadsModeView({
  downloads,
  likedIds,
  onPlaySongs,
  onPlayNext,
  onAddToQueue,
  onToggleLike,
  onDownloadOffline,
  onDislike,
  onAddToPlaylistPrompt,
  onRemoveDownload,
}: {
  downloads: TrackRecord[];
  likedIds: Set<string>;
  onPlaySongs: (songs: Song[], index: number) => void;
  onPlayNext: (song: Song) => void;
  onAddToQueue: (song: Song) => void;
  onToggleLike: (song: Song) => void;
  onDownloadOffline: (song: Song) => void;
  onDislike: (song: Song) => void;
  onAddToPlaylistPrompt: (song: Song) => void;
  onRemoveDownload: (videoId: string) => void;
}) {
  const downloadStore = useDownloadStore();
  const records = downloadStore.records;
  const offlineSongs =
    records.length > 0 ? records.map((r) => r.song) : downloads.map((d) => d.song);
  const totalBytes = downloadStore.totalBytes;

  return (
    <div className="mx-auto max-w-[1200px] space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-[#272D38] pb-4">
        <div className="flex items-center gap-3">
          <span className="flex h-9 w-9 items-center justify-center rounded-[6px] border border-[#272D38] bg-[#12151C] text-[#22C55E]">
            <HardDrive className="h-4 w-4" />
          </span>
          <div>
            <div className="flex items-center gap-2">
              <p className="text-sm font-medium text-[#F1F2F5]">
                {offlineSongs.length}{" "}
                {offlineSongs.length === 1 ? "track" : "tracks"} available offline
              </p>
              {offlineSongs.length > 0 && (
                <span className="rounded-full border border-[#22C55E]/35 bg-[#22C55E]/10 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-[#22C55E]">
                  Offline Ready
                </span>
              )}
            </div>
            <p className="text-xs tabular-nums text-[#9299A6]">
              Total local storage used: {formatBytes(totalBytes)} · Atomic local
              files play before streaming
            </p>
          </div>
        </div>
        {offlineSongs.length > 0 && (
          <button
            type="button"
            onClick={() => onPlaySongs(offlineSongs, 0)}
            className="flex items-center gap-2 rounded-[5px] bg-[#269FD6] px-5 py-2 text-xs font-semibold text-[#07080B] hover:opacity-90"
          >
            <Play className="h-3.5 w-3.5 fill-current" />
            Play Offline
          </button>
        )}
      </div>

      {records.length > 0 ? (
        <div className="divide-y divide-[#272D38] rounded-[10px] border border-[#272D38] bg-[#12151C]">
          {records.map((rec, idx) => (
            <div
              key={rec.song.id}
              className="group flex items-center gap-3.5 px-4 py-2.5 transition-colors hover:bg-[#191E28]"
            >
              <button
                type="button"
                onClick={() => onPlaySongs(offlineSongs, idx)}
                aria-label={`Play ${rec.song.title} offline`}
                className="relative h-10 w-10 shrink-0 overflow-hidden rounded-[4px] bg-[#07080B]"
              >
                <ArtworkImage
                  src={rec.song.thumbnail}
                  videoId={rec.song.id}
                  size={160}
                  alt={rec.song.title}
                  className="h-full w-full object-cover"
                />
                <span className="absolute inset-0 flex items-center justify-center bg-black/55 opacity-0 transition-opacity group-hover:opacity-100">
                  <Play className="h-4 w-4 fill-[#F1F2F5] text-[#F1F2F5]" />
                </span>
              </button>
              <button
                type="button"
                onClick={() => onPlaySongs(offlineSongs, idx)}
                className="min-w-0 flex-1 text-left"
              >
                <div className="flex items-center gap-2">
                  <span className="truncate text-[13.5px] font-medium text-[#F1F2F5]">
                    {rec.song.title}
                  </span>
                  <span className="shrink-0 rounded bg-[#22C55E]/15 px-1.5 py-0.5 text-[10px] font-medium text-[#22C55E]">
                    Offline Ready
                  </span>
                </div>
                <div className="truncate text-xs text-[#9299A6]">
                  {rec.song.artist}
                </div>
              </button>
              <div className="hidden items-center gap-2 text-[11px] tabular-nums text-[#626B79] md:flex">
                <span className="uppercase">{rec.codec}</span>
                {rec.bitrateKbps > 0 && <span>{rec.bitrateKbps} kbps</span>}
                <span>{formatBytes(rec.byteSize)}</span>
              </div>
              <div className="flex items-center gap-0.5">
                <button
                  type="button"
                  onClick={() => onPlayNext(rec.song)}
                  title="Play Next"
                  aria-label={`Play ${rec.song.title} next`}
                  className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#269FD6]"
                >
                  <ListEnd className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => onAddToQueue(rec.song)}
                  title="Add to Queue"
                  aria-label={`Add ${rec.song.title} to queue`}
                  className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#269FD6]"
                >
                  <ListPlus className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => onToggleLike(rec.song)}
                  aria-label="Toggle like"
                  className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#F1F2F5]"
                >
                  <Heart
                    className={`h-3.5 w-3.5 ${
                      likedIds.has(rec.song.id)
                        ? "fill-[#FF3D87] text-[#FF3D87]"
                        : ""
                    }`}
                  />
                </button>
                <button
                  type="button"
                  onClick={() => onRemoveDownload(rec.song.id)}
                  title="Delete offline file"
                  aria-label={`Delete offline file for ${rec.song.title}`}
                  className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#202633] hover:text-[#EF4444]"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <SongList
          songs={offlineSongs}
          likedIds={likedIds}
          onPlay={(idx) => onPlaySongs(offlineSongs, idx)}
          onToggleLike={onToggleLike}
          onDownloadOffline={onDownloadOffline}
          onDislike={onDislike}
          onAddToPlaylist={onAddToPlaylistPrompt}
        />
      )}
    </div>
  );
});
