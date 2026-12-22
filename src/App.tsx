// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  CheckCircle2,
  ChevronDown,
  LogOut,
  RefreshCw,
  Search,
  Shield,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CsvImportModal } from "./components/CsvImportModal";
import { EngineerModeView } from "./components/EngineerModeView";
import { LyricsDrawer } from "./components/LyricsDrawer";
import { MixerPanel } from "./components/MixerPanel";
import { PlayerBar } from "./components/PlayerBar";
import {
  SearchBrowseView,
  type BrowseMode,
} from "./components/SearchBrowseView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { VinylDisplay } from "./components/VinylDisplay";
import { WhatsNewPopover } from "./components/WhatsNewPopover";
import { MobileShell } from "./components/mobile/MobileShell";
import {
  createDefaultDjControls,
  createDefaultEngineerParams,
  createDefaultMixerConfig,
  DEFAULT_VOLUME,
  INITIAL_DJ,
  INITIAL_ENGINEER,
  INITIAL_MIXER,
} from "./lib/defaults";
import {
  completeFirebaseRedirect,
  deleteCloudTaste,
  pullTasteFromCloud,
  pushTasteToCloud,
  signInWithGoogleFirebase,
  signOutFirebase,
  subscribeFirebaseAuth,
  type FirebaseTasteUser,
} from "./lib/firebase";
import {
  getLatestTelemetry,
  publishPlaybackTelemetry,
} from "./lib/playback-store";
import {
  publishDownloadProgress,
  removeDownloadFromStore,
  setDownloadRecords,
  upsertDownloadRecord,
  useDownloadStore,
} from "./lib/downloads-store";
import {
  isTauriRuntime,
  sanjeVibeApi,
  upgradeArtworkUrl,
  type AuthDiagnostics,
  type BrowseSection,
  type DjDeckControls,
  type EngineerParams,
  type FeaturedSelection,
  type LocalAuthState,
  type MixerConfig,
  type PlaybackStateEvent,
  type PlaylistRecord,
  type RepeatMode,
  type Song,
  type StudioPreset,
  type TasteProfile,
  type TrackRecord,
} from "./lib/sanjevibe-api";

function isCoarsePlaybackChanged(
  prev: PlaybackStateEvent,
  next: PlaybackStateEvent
): boolean {
  return (
    prev.track?.id !== next.track?.id ||
    prev.artworkUrl !== next.artworkUrl ||
    prev.isPlaying !== next.isPlaying ||
    prev.isLoading !== next.isLoading ||
    prev.isMixing !== next.isMixing ||
    Math.round(prev.durationSec * 10) !== Math.round(next.durationSec * 10) ||
    (prev.bpm === null) !== (next.bpm === null) ||
    Math.round((prev.bpm ?? 0) * 10) !== Math.round((next.bpm ?? 0) * 10) ||
    Math.round(prev.beatConfidence * 100) !== Math.round(next.beatConfidence * 100) ||
    Math.round(prev.volume * 100) !== Math.round(next.volume * 100) ||
    prev.audioMode !== next.audioMode ||
    prev.automixEnabled !== next.automixEnabled ||
    prev.repeatMode !== next.repeatMode ||
    prev.shuffleEnabled !== next.shuffleEnabled ||
    prev.autoplaySimilarSongs !== next.autoplaySimilarSongs ||
    prev.activePresetId !== next.activePresetId ||
    prev.hasPreviousNormalProfile !== next.hasPreviousNormalProfile ||
    prev.queue.length !== next.queue.length ||
    prev.queueIndex !== next.queueIndex ||
    prev.queue[prev.queueIndex]?.id !== next.queue[next.queueIndex]?.id ||
    prev.manualQueue.length !== next.manualQueue.length ||
    prev.manualQueue[0]?.id !== next.manualQueue[0]?.id ||
    prev.autoplayFinding !== next.autoplayFinding ||
    prev.error !== next.error
  );
}

const INITIAL_PLAYBACK: PlaybackStateEvent = {
  track: null,
  artworkUrl: null,
  isPlaying: false,
  isLoading: false,
  isMixing: false,
  positionSec: 0,
  durationSec: 0,
  bpm: null,
  beatConfidence: 0,
  rmsAmplitude: 0,
  beatPulse: 0,
  volume: 1,
  audioMode: "standard",
  automixEnabled: true,
  repeatMode: "off",
  shuffleEnabled: false,
  autoplaySimilarSongs: true,
  activePresetId: null,
  hasPreviousNormalProfile: false,
  queue: [],
  queueIndex: 0,
  manualQueue: [],
  autoplayFinding: false,
  error: null,
};

export default function App() {
  const isVinylMode =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("mode") === "vinyl";

  const [playback, setPlayback] =
    useState<PlaybackStateEvent>(INITIAL_PLAYBACK);
  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [isMobile, setIsMobile] = useState<boolean>(() =>
    typeof window !== "undefined"
      ? window.matchMedia("(max-width: 767px)").matches
      : false
  );

  useEffect(() => {
    const mq = window.matchMedia("(max-width: 767px)");
    const onChange = (e: MediaQueryListEvent) => setIsMobile(e.matches);
    setIsMobile(mq.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);
  const [prevTab, setPrevTab] = useState<NavTab>("home");
  const [headerSearch, setHeaderSearch] = useState("");
  const [externalSearchQuery, setExternalSearchQuery] = useState("");
  const [externalSearchSeq, setExternalSearchSeq] = useState(0);
  const [selectedPlaylistId, setSelectedPlaylistId] = useState<number | null>(
    null
  );
  const [lyricsOpen, setLyricsOpen] = useState<boolean>(() => {
    try {
      return localStorage.getItem("sv_right_panel_open") === "1";
    } catch {
      return false;
    }
  });
  const [csvImportOpen, setCsvImportOpen] = useState(false);
  const headerSearchRef = useRef<HTMLInputElement | null>(null);

  const [mixerConfig, setMixerConfig] = useState<MixerConfig>(INITIAL_MIXER);
  const [engineerParams, setEngineerParams] =
    useState<EngineerParams>(INITIAL_ENGINEER);
  const [djControls, setDjControls] = useState<DjDeckControls>(INITIAL_DJ);
  const [presets, setPresets] = useState<MixerConfig[]>([INITIAL_MIXER]);
  const [studioPresets, setStudioPresets] = useState<StudioPreset[]>([]);

  const [libraryTracks, setLibraryTracks] = useState<TrackRecord[]>([]);
  const [downloads, setDownloads] = useState<TrackRecord[]>([]);
  const [playlists, setPlaylists] = useState<PlaylistRecord[]>([]);
  const [authState, setAuthState] = useState<LocalAuthState>({
    cookie: null,
    visitorData: null,
    dataSyncId: null,
    accountName: null,
  });
  const [authModalOpen, setAuthModalOpen] = useState(false);
  const [firebaseUser, setFirebaseUser] = useState<FirebaseTasteUser | null>(
    null
  );
  const [firebaseSigningIn, setFirebaseSigningIn] = useState(false);
  const [tasteSyncing, setTasteSyncing] = useState(false);
  const [lastTasteSyncAt, setLastTasteSyncAt] = useState<string | null>(null);
  const [authSigningIn, setAuthSigningIn] = useState(false);
  const [ytImporting, setYtImporting] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [showAdvancedAuth, setShowAdvancedAuth] = useState(false);
  const [cookieDraft, setCookieDraft] = useState("");
  const authCancelRef = useRef(0);
  const [featuredSelection, setFeaturedSelection] =
    useState<FeaturedSelection | null>(null);
  const [tasteProfile, setTasteProfile] = useState<TasteProfile | null>(null);
  const [homeSectionsSynced, setHomeSectionsSynced] = useState<
    BrowseSection[] | null
  >(null);
  const [homeSyncing, setHomeSyncing] = useState(false);
  const [authDiagnostics, setAuthDiagnostics] =
    useState<AuthDiagnostics | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const downloadStore = useDownloadStore();

  // Auto-dismiss floating toast after 3 seconds
  useEffect(() => {
    if (!statusMessage) return;
    const timer = window.setTimeout(() => setStatusMessage(null), 3000);
    return () => window.clearTimeout(timer);
  }, [statusMessage]);

  const openEngineerMode = useCallback(() => {
    setSelectedPlaylistId(null);
    setActiveTab((cur) => {
      if (cur === "engineer") return prevTab;
      setPrevTab(cur);
      return "engineer";
    });
  }, [prevTab]);

  // Global keyboard shortcuts:
  // - Cmd/Ctrl + Shift + E toggles Sound Engineer Studio
  // - Space toggles Play/Pause (when no input/textarea/select is focused)
  // - Left/Right seeks ±5s; Cmd/Ctrl + Left/Right skips Previous/Next track
  useEffect(() => {
    if (isVinylMode) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        openEngineerMode();
        return;
      }
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (
        tag === "input" ||
        tag === "textarea" ||
        tag === "select" ||
        target?.isContentEditable
      ) {
        return;
      }
      if (
        (e.metaKey || e.ctrlKey) &&
        ((!e.shiftKey && e.key.toLowerCase() === "k") ||
          (e.shiftKey && e.key.toLowerCase() === "l"))
      ) {
        e.preventDefault();
        headerSearchRef.current?.focus();
        headerSearchRef.current?.select();
        return;
      }
      if (!isTauriRuntime()) return;
      if (e.code === "Space" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        void sanjeVibeApi.togglePlayPause().then((snap) => {
          publishPlaybackTelemetry(snap);
          setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
        });
      } else if (e.key === "ArrowLeft" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void sanjeVibeApi.previousTrack().then((snap) => {
          publishPlaybackTelemetry(snap);
          setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
        });
      } else if (e.key === "ArrowRight" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void sanjeVibeApi.nextTrack().then((snap) => {
          publishPlaybackTelemetry(snap);
          setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
        });
      } else if (e.key === "ArrowLeft" && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        const cur = getLatestTelemetry().positionSec;
        void sanjeVibeApi.seekTo(Math.max(0, cur - 5)).then((snap) => {
          publishPlaybackTelemetry(snap);
          setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
        });
      } else if (e.key === "ArrowRight" && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        const t = getLatestTelemetry();
        const targetSec =
          t.durationSec > 0
            ? Math.min(t.durationSec, t.positionSec + 5)
            : t.positionSec + 5;
        void sanjeVibeApi.seekTo(targetSec).then((snap) => {
          publishPlaybackTelemetry(snap);
          setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
        });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isVinylMode, openEngineerMode]);

  const refreshAudioState = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [cfg, eng, dj, sPresets] = await Promise.all([
        sanjeVibeApi.getMixerConfig(),
        sanjeVibeApi.getEngineerParams(),
        sanjeVibeApi.getDjDeckControls(),
        sanjeVibeApi.listStudioPresets(),
      ]);
      setMixerConfig(cfg);
      setEngineerParams(eng);
      setDjControls(dj);
      setStudioPresets(sPresets);
    } catch {
      // Non-fatal
    }
  }, []);

  const refreshOfflineDownloads = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const recs = await sanjeVibeApi.listOfflineDownloads();
      setDownloadRecords(recs);
    } catch {
      // Non-fatal
    }
  }, []);

  const refreshLibrary = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [tracks, dls, offlineRecs, pls, pList, auth, diag] = await Promise.all([
        sanjeVibeApi.listTracks(),
        sanjeVibeApi.listDownloads(),
        sanjeVibeApi.listOfflineDownloads(),
        sanjeVibeApi.listPlaylists(),
        sanjeVibeApi.listMixerPresets(),
        sanjeVibeApi.getAuthState(),
        sanjeVibeApi.getAuthDiagnostics(),
      ]);
      setLibraryTracks(tracks);
      setDownloads(dls);
      setDownloadRecords(offlineRecs);
      setPlaylists(pls);
      if (pList.length > 0) setPresets(pList);
      setAuthState(auth);
      setAuthDiagnostics(diag);
      setCookieDraft(auth.cookie ?? "");
      await refreshAudioState();
    } catch {
      // Non-fatal during initial mount
    }
  }, [refreshAudioState]);

  const refreshTasteSelection = useCallback(async (forceSync = false) => {
    if (!isTauriRuntime()) return;
    if (forceSync) setHomeSyncing(true);
    try {
      if (forceSync) {
        const [payload, prof] = await Promise.all([
          sanjeVibeApi.syncHomeTaste(),
          sanjeVibeApi.getTasteProfile().catch(() => null),
        ]);
        setFeaturedSelection(payload.featured);
        setHomeSectionsSynced(payload.sections);
        setAuthDiagnostics(payload.diagnostics);
        if (prof) setTasteProfile(prof);
      } else {
        const [sel, diag, prof] = await Promise.all([
          sanjeVibeApi.getFeaturedSelection(),
          sanjeVibeApi.getAuthDiagnostics(),
          sanjeVibeApi.getTasteProfile().catch(() => null),
        ]);
        setFeaturedSelection(sel);
        setAuthDiagnostics(diag);
        if (prof) setTasteProfile(prof);
      }
    } catch {
      // Non-fatal
    } finally {
      if (forceSync) setHomeSyncing(false);
    }
  }, []);

  const syncMusicTasteWithCloud = useCallback(
    async (user: FirebaseTasteUser) => {
      if (!isTauriRuntime()) {
        setStatusMessage(
          `Signed in as ${user.email ?? "Google Account"}. Open the desktop app to merge your local SQLite music taste.`
        );
        return;
      }
      setTasteSyncing(true);
      setAuthError(null);
      try {
        // 1. Pull remote taste (if any) and merge non-destructively into local SQLite
        const remote = await pullTasteFromCloud(user.uid);
        let importedMsg = "";
        if (remote) {
          const summary = await sanjeVibeApi.importBackupJson(remote.backupJson);
          importedMsg = `Merged ${summary.songsImported} tracks & ${summary.playlistsImported} playlists. `;
        }
        // 2. Push combined local taste snapshot back to Firestore (music taste only)
        const localJson = await sanjeVibeApi.exportBackupJson();
        const saved = await pushTasteToCloud(user.uid, localJson);
        setLastTasteSyncAt(saved.updatedAt);
        setStatusMessage(
          `${importedMsg}Synced ${saved.likedCount} liked songs, ${saved.trackCount} tracks, and ${saved.playlistCount} playlists for ${user.email ?? "your Gmail"}.`
        );
        await refreshLibrary();
      } catch (e: unknown) {
        const msg = e instanceof Error ? e.message : String(e);
        setAuthError(msg);
      } finally {
        setTasteSyncing(false);
      }
    },
    [refreshLibrary]
  );

  useEffect(() => {
    if (isVinylMode) return;
    let active = true;
    const unsub = subscribeFirebaseAuth((user) => {
      if (active) setFirebaseUser(user);
    });
    void completeFirebaseRedirect().then((redirectUser) => {
      if (active && redirectUser) {
        setFirebaseUser(redirectUser);
        setAuthModalOpen(false);
        void syncMusicTasteWithCloud(redirectUser);
      }
    });
    return () => {
      active = false;
      unsub();
    };
  }, [isVinylMode, syncMusicTasteWithCloud]);

  const applyPlaybackSnapshot = useCallback((next: PlaybackStateEvent) => {
    publishPlaybackTelemetry(next);
    setPlayback((prev) => (isCoarsePlaybackChanged(prev, next) ? next : prev));
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let unlistenAuth: (() => void) | undefined;
    let unlistenDownload: (() => void) | undefined;
    if (isTauriRuntime()) {
      void sanjeVibeApi
        .getPlaybackState()
        .then(applyPlaybackSnapshot)
        .catch(() => {});
      void sanjeVibeApi.onPlaybackState(applyPlaybackSnapshot).then((fn) => {
        unlisten = fn;
      });
      void sanjeVibeApi
        .onAuthUpdated((nextAuth) => {
          setAuthState(nextAuth);
          setAuthSigningIn(false);
          setAuthError(null);
          setAuthModalOpen(false);
          setStatusMessage("Connected YouTube Music session locally — syncing your Home feed...");
          void refreshLibrary();
          void refreshTasteSelection(true);
        })
        .then((fn) => {
          unlistenAuth = fn;
        });
      void sanjeVibeApi
        .onDownloadProgress((ev) => {
          publishDownloadProgress(ev);
          if (ev.status === "completed") {
            void refreshOfflineDownloads();
          }
        })
        .then((fn) => {
          unlistenDownload = fn;
        });
      if (!isVinylMode) {
        void refreshLibrary();
        // Fast local hero preview first, then live InnerTube full-Home taste sync in background
        void refreshTasteSelection(false).then(() => refreshTasteSelection(true));
      }
    }
    return () => {
      if (unlisten) unlisten();
      if (unlistenAuth) unlistenAuth();
      if (unlistenDownload) unlistenDownload();
    };
  }, [
    isVinylMode,
    refreshLibrary,
    refreshOfflineDownloads,
    applyPlaybackSnapshot,
    refreshTasteSelection,
  ]);

  const likedIds = useMemo(
    () => new Set(libraryTracks.filter((t) => t.liked).map((t) => t.song.id)),
    [libraryTracks]
  );

  const selectedPlaylist =
    playlists.find((p) => p.id === selectedPlaylistId) ?? null;
  const playlistSongs: Song[] = useMemo(
    () =>
      selectedPlaylist
        ? selectedPlaylist.trackIds
            .map((id) => libraryTracks.find((t) => t.song.id === id)?.song)
            .filter((s): s is Song => Boolean(s))
        : [],
    [selectedPlaylist, libraryTracks]
  );

  const handleSelectTab = useCallback((tab: NavTab) => {
    setSelectedPlaylistId(null);
    setActiveTab(tab);
  }, []);

  const handleSelectPlaylist = useCallback((id: number) => {
    setSelectedPlaylistId(id);
  }, []);

  const handleCreatePlaylist = useCallback(
    (name: string) => {
      void sanjeVibeApi.createPlaylist(name, []).then(() => refreshLibrary());
    },
    [refreshLibrary]
  );

  const handleDeletePlaylist = useCallback(
    (id: number) => {
      void sanjeVibeApi.deletePlaylist(id).then(() => {
        setSelectedPlaylistId((cur) => (cur === id ? null : cur));
        return refreshLibrary();
      });
    },
    [refreshLibrary]
  );

  const handleRenamePlaylist = useCallback(
    (id: number, newName: string) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .renamePlaylist(id, newName)
        .then(() => {
          setStatusMessage(`Renamed playlist to "${newName}".`);
          return refreshLibrary();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [refreshLibrary]
  );

  const handleRemoveFromPlaylist = useCallback(
    (playlistId: number, videoId: string) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .removeFromPlaylist(playlistId, videoId)
        .then(() => {
          setStatusMessage("Removed track from playlist.");
          return refreshLibrary();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [refreshLibrary]
  );

  const handleOpenExternalDisplay = useCallback(() => {
    void sanjeVibeApi.openExternalDisplay().catch((e: unknown) => {
      setStatusMessage(e instanceof Error ? e.message : String(e));
    });
  }, []);

  const handleOpenAuthModal = useCallback(() => {
    setAuthModalOpen(true);
  }, []);

  const handlePlaySongs = useCallback(
    (songs: Song[], index: number) => {
      const target = songs[index];
      if (!target) return;
      // Instant optimistic UI feedback while Rust aborts prior tasks & prepares audio asynchronously
      setPlayback((prev) => ({
        ...prev,
        track: target,
        artworkUrl: upgradeArtworkUrl(target.thumbnail, target.id, 1200),
        isLoading: true,
        isPlaying: false,
        isMixing: false,
        durationSec: target.duration,
        queue: songs,
        queueIndex: index,
        error: null,
      }));
      const call =
        songs.length === 1 && index === 0
          ? sanjeVibeApi.playSong(target)
          : sanjeVibeApi.playQueue(songs, index);
      void call.then(applyPlaybackSnapshot).catch((e: unknown) => {
        const msg = e instanceof Error ? e.message : String(e);
        setPlayback((prev) => ({ ...prev, isLoading: false, error: msg }));
      });
    },
    [applyPlaybackSnapshot]
  );

  const handleToggleLike = useCallback(
    (song: Song) => {
      void sanjeVibeApi.toggleLike(song).then(() => refreshLibrary());
    },
    [refreshLibrary]
  );

  const handleRemoveDownload = useCallback(
    (videoId: string) => {
      void sanjeVibeApi
        .removeDownload(videoId)
        .then(() => {
          removeDownloadFromStore(videoId);
          setStatusMessage("Removed offline download.");
          return refreshLibrary();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [refreshLibrary]
  );

  const handleDownloadOffline = useCallback(
    (song: Song) => {
      if (downloadStore.downloadedIds.has(song.id)) {
        handleRemoveDownload(song.id);
        return;
      }
      setStatusMessage(`Downloading "${song.title}" for offline playback...`);
      void sanjeVibeApi
        .downloadTrack(song)
        .then((rec) => {
          upsertDownloadRecord(rec);
          setStatusMessage(`Saved "${song.title}" offline.`);
          return refreshLibrary();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [downloadStore.downloadedIds, handleRemoveDownload, refreshLibrary]
  );

  const handleDownloadCollection = useCallback(
    (songs: Song[]) => {
      const pending = songs.filter((s) => !downloadStore.downloadedIds.has(s.id));
      if (pending.length === 0) {
        setStatusMessage("All tracks in this collection are already available offline.");
        return;
      }
      setStatusMessage(`Downloading ${pending.length} tracks for offline playback...`);
      void sanjeVibeApi
        .downloadCollection(pending)
        .then((completed) => {
          for (const rec of completed) upsertDownloadRecord(rec);
          setStatusMessage(
            `Saved ${completed.length} of ${pending.length} tracks offline.`
          );
          return refreshLibrary();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [downloadStore.downloadedIds, refreshLibrary]
  );

  const handleDislike = useCallback(
    (song: Song) => {
      void sanjeVibeApi.setDisliked(song, true).then(() => {
        setStatusMessage(`Excluded "${song.title}" from recommendations.`);
        void refreshTasteSelection(true);
        return refreshLibrary();
      });
    },
    [refreshLibrary, refreshTasteSelection]
  );

  const handleAutoMixQueue = useCallback(
    (songs: Song[]) => {
      if (songs.length === 0) {
        setSelectedPlaylistId(null);
        setActiveTab("automix");
        return;
      }
      const nextCfg: MixerConfig = { ...mixerConfig, automixEnabled: true };
      setMixerConfig(nextCfg);
      if (isTauriRuntime()) {
        void sanjeVibeApi.setMixerConfig(nextCfg).catch(() => {});
      }
      handlePlaySongs(songs, 0);
      setStatusMessage(
        `Queued ${songs.length} taste-synced tracks into AutoMix.`
      );
    },
    [mixerConfig, handlePlaySongs]
  );

  const handleAddToPlaylistPrompt = useCallback(
    (song: Song) => {
      if (playlists.length === 0) {
        const name = window.prompt("Create playlist for song:", "Favorites");
        if (name && name.trim()) {
          void sanjeVibeApi
            .createPlaylist(name.trim(), [song])
            .then(() => refreshLibrary());
        }
        return;
      }
      const listText = playlists.map((p) => `${p.id}: ${p.name}`).join("\n");
      const chosen = window.prompt(
        `Enter playlist ID to add "${song.title}":\n${listText}`,
        String(playlists[0].id)
      );
      const id = chosen ? Number(chosen) : NaN;
      if (!Number.isNaN(id)) {
        void sanjeVibeApi
          .addToPlaylist(id, song)
          .then(() => refreshLibrary());
      }
    },
    [playlists, refreshLibrary]
  );

  const handleNavigateSearch = useCallback(() => {
    setSelectedPlaylistId(null);
    setActiveTab("search");
  }, []);

  const handleNavigateAutoMix = useCallback(() => {
    setSelectedPlaylistId(null);
    setActiveTab("automix");
  }, []);

  const handleSeek = useCallback(
    (sec: number) => void sanjeVibeApi.seekTo(sec).then(applyPlaybackSnapshot),
    [applyPlaybackSnapshot]
  );

  const handleTogglePlay = useCallback(
    () => void sanjeVibeApi.togglePlayPause().then(applyPlaybackSnapshot),
    [applyPlaybackSnapshot]
  );

  const handleNext = useCallback(
    () => void sanjeVibeApi.nextTrack().then(applyPlaybackSnapshot),
    [applyPlaybackSnapshot]
  );

  const handlePrevious = useCallback(
    () => void sanjeVibeApi.previousTrack().then(applyPlaybackSnapshot),
    [applyPlaybackSnapshot]
  );

  const handleVolumeChange = useCallback(
    (vol: number) =>
      void sanjeVibeApi.setVolume(vol).then(applyPlaybackSnapshot),
    [applyPlaybackSnapshot]
  );

  const handleToggleCurrentLike = useCallback(() => {
    if (!playback.track) return;
    void sanjeVibeApi.toggleLike(playback.track).then(() => refreshLibrary());
  }, [playback.track, refreshLibrary]);

  const handleToggleShuffle = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi.toggleShuffle().then(applyPlaybackSnapshot);
  }, [applyPlaybackSnapshot]);

  const handleCycleRepeat = useCallback(
    (next: RepeatMode) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.setRepeatMode(next).then(applyPlaybackSnapshot);
    },
    [applyPlaybackSnapshot]
  );

  const handleToggleAutoplaySimilarSongs = useCallback(
    (enabled: boolean) => {
      if (!isTauriRuntime()) {
        setPlayback((prev) => ({ ...prev, autoplaySimilarSongs: enabled }));
        return;
      }
      void sanjeVibeApi
        .setAutoplaySimilarSongs(enabled)
        .then(applyPlaybackSnapshot);
    },
    [applyPlaybackSnapshot]
  );

  const handleSaveBrandPageId = useCallback(
    (pageId: string | null) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .setBrandAccountPageId(pageId)
        .then((diag) => {
          setAuthDiagnostics(diag);
          setStatusMessage(
            pageId
              ? "Saved Brand Account channel ID — syncing Home & Explore..."
              : "Cleared Brand Account channel ID."
          );
          return refreshTasteSelection(true);
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [refreshTasteSelection]
  );

  useEffect(() => {
    try {
      localStorage.setItem("sv_right_panel_open", lyricsOpen ? "1" : "0");
    } catch {
      // ignore storage errors
    }
  }, [lyricsOpen]);

  const handlePlayNext = useCallback(
    (song: Song) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.playNext(song).then((snap) => {
        applyPlaybackSnapshot(snap);
        setStatusMessage(`Playing "${song.title}" next.`);
      });
    },
    [applyPlaybackSnapshot]
  );

  const handleAddToQueue = useCallback(
    (song: Song) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.addToQueue(song).then((snap) => {
        applyPlaybackSnapshot(snap);
        setStatusMessage(`Added "${song.title}" to queue.`);
      });
    },
    [applyPlaybackSnapshot]
  );

  const handleClearManualQueue = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi.clearManualQueue().then((snap) => {
      applyPlaybackSnapshot(snap);
      setStatusMessage("Cleared manual queue.");
    });
  }, [applyPlaybackSnapshot]);

  const handleRemoveManualQueueAt = useCallback(
    (index: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.removeManualQueueAt(index).then(applyPlaybackSnapshot);
    },
    [applyPlaybackSnapshot]
  );

  const handleMoveManualQueue = useCallback(
    (from: number, to: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.moveManualQueue(from, to).then(applyPlaybackSnapshot);
    },
    [applyPlaybackSnapshot]
  );

  const handleRemoveUpNextAt = useCallback(
    (contextIndex: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.removeUpNextAt(contextIndex).then(applyPlaybackSnapshot);
    },
    [applyPlaybackSnapshot]
  );

  const handleToggleLyrics = useCallback(() => setLyricsOpen((v) => !v), []);

  const handleToggleQueue = useCallback(() => {
    setSelectedPlaylistId(null);
    setActiveTab((cur) => (cur === "queue" ? "search" : "queue"));
  }, []);

  const handleCloseLyrics = useCallback(() => setLyricsOpen(false), []);

  const handleMixerChange = useCallback(
    (cfg: MixerConfig) => {
      setMixerConfig(cfg);
      setEngineerParams((prev) => ({
        ...prev,
        eqBands: cfg.bands.map((b) => b.gainDb),
        eqQ: cfg.bands.map((b) => b.q),
        preampDb: cfg.preampDb,
        gainDb: cfg.gainDb,
        stereoWidth: cfg.stereoWidth,
        balance: cfg.balance,
        mode: cfg.audioMode,
        automixEnabled: cfg.automixEnabled,
      }));
      if (isTauriRuntime()) {
        void sanjeVibeApi.setMixerConfig(cfg).then(applyPlaybackSnapshot);
      }
    },
    [applyPlaybackSnapshot]
  );

  const handleEngineerParamsChange = useCallback(
    (next: EngineerParams) => {
      setEngineerParams(next);
      setMixerConfig((prev) => ({
        ...prev,
        preampDb: next.preampDb,
        gainDb: next.gainDb,
        stereoWidth: next.stereoWidth,
        balance: next.balance,
        audioMode: next.mode,
        automixEnabled: next.automixEnabled,
        bands: prev.bands.map((b, i) => ({
          ...b,
          gainDb: next.eqBands[i] ?? b.gainDb,
          q: next.eqQ[i] ?? b.q,
        })),
      }));
      if (isTauriRuntime()) {
        void sanjeVibeApi.setEngineerParams(next).then(applyPlaybackSnapshot);
      }
    },
    [applyPlaybackSnapshot]
  );

  const handleDjChange = useCallback(
    (next: DjDeckControls) => {
      setDjControls(next);
      if (isTauriRuntime()) {
        void sanjeVibeApi
          .setDjDeckControls(
            next.deckAGain,
            next.deckBGain,
            next.crossfade,
            next.bassSwapHz,
            next.tempoNudge,
            next.bassSwapEnabled,
            next.manualActive
          )
          .then(applyPlaybackSnapshot);
      }
    },
    [applyPlaybackSnapshot]
  );

  const handleApplyStudioPreset = useCallback(
    (id: string) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .applyStudioPreset(id)
        .then(async (snap) => {
          applyPlaybackSnapshot(snap);
          await refreshAudioState();
        })
        .catch((e: unknown) =>
          setStatusMessage(e instanceof Error ? e.message : String(e))
        );
    },
    [applyPlaybackSnapshot, refreshAudioState]
  );

  const handleRevertToNormal = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .revertToNormalProfile()
      .then(async (snap) => {
        applyPlaybackSnapshot(snap);
        await refreshAudioState();
        setStatusMessage("Restored your normal listening profile.");
      })
      .catch((e: unknown) =>
        setStatusMessage(e instanceof Error ? e.message : String(e))
      );
  }, [applyPlaybackSnapshot, refreshAudioState]);

  const handleExportBackup = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi.exportBackupJson().then((json) => {
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `sanjevibe-library-${new Date().toISOString().slice(0, 10)}.json`;
      a.click();
      URL.revokeObjectURL(url);
      setStatusMessage("Exported library backup JSON.");
    });
  }, []);

  const handleImportBackup = useCallback(
    (json: string) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi.importBackupJson(json).then((summary) => {
        setStatusMessage(
          `Imported ${summary.songsImported} songs, ${summary.playlistsImported} playlists, ${summary.presetsImported} presets.`
        );
        void refreshLibrary();
      });
    },
    [refreshLibrary]
  );

  const handleResetAllSettings = useCallback(() => {
    const defMixer = createDefaultMixerConfig();
    const defEng = createDefaultEngineerParams();
    const defDj = createDefaultDjControls();
    setMixerConfig(defMixer);
    setEngineerParams(defEng);
    setDjControls(defDj);
    if (!isTauriRuntime()) {
      setPlayback((prev) => ({
        ...prev,
        volume: DEFAULT_VOLUME,
        audioMode: "standard",
        automixEnabled: true,
        activePresetId: null,
        hasPreviousNormalProfile: false,
      }));
      setStatusMessage(
        "Reset all app settings to defaults. Music taste & account data preserved."
      );
      return;
    }
    void sanjeVibeApi
      .resetAllSettings()
      .then(async (snap) => {
        applyPlaybackSnapshot(snap);
        await refreshAudioState();
        setStatusMessage(
          "Reset all app settings to defaults. Music taste & account data preserved."
        );
      })
      .catch((e: unknown) =>
        setStatusMessage(e instanceof Error ? e.message : String(e))
      );
  }, [applyPlaybackSnapshot, refreshAudioState]);

  if (isVinylMode) {
    return (
      <VinylDisplay
        track={playback.track}
        artworkUrl={playback.artworkUrl}
        bpm={playback.bpm}
      />
    );
  }

  const browseMode: BrowseMode = selectedPlaylist
    ? "playlist"
    : activeTab === "home" ||
      activeTab === "explore" ||
      activeTab === "search" ||
      activeTab === "library" ||
      activeTab === "liked" ||
      activeTab === "playlists" ||
      activeTab === "downloads" ||
      activeTab === "queue"
    ? activeTab
    : "home";

  const headerTitle = (() => {
    if (selectedPlaylist) return selectedPlaylist.name;
    switch (activeTab) {
      case "home": {
        const h = new Date().getHours();
        return h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
      }
      case "explore":
        return "Explore";
      case "search":
        return "Search";
      case "library":
        return "Your Library";
      case "liked":
        return "Liked Songs";
      case "playlists":
        return "Playlists";
      case "downloads":
        return "Downloads & Storage";
      case "queue":
        return "Queue";
      case "mixer":
        return "Custom Mixer";
      case "modes":
        return "Audio Modes";
      case "automix":
        return "AutoMix";
      case "settings":
        return "Settings";
      case "engineer":
        return "Sound Engineer Studio";
    }
  })();

  if (isMobile) {
    return (
      <>
        <MobileShell
          playback={playback}
          tracks={libraryTracks}
          playlists={playlists}
          featuredSelection={featuredSelection}
          tasteProfile={tasteProfile}
          homeSections={homeSectionsSynced ?? []}
          homeLoading={homeSyncing}
          onRefreshHomeTaste={() => void refreshTasteSelection(true)}
          mixerConfig={mixerConfig}
          engineerParams={engineerParams}
          djControls={djControls}
          studioPresets={studioPresets}
          authState={authState}
          authDiagnostics={authDiagnostics}
          firebaseUser={firebaseUser}
          statusMessage={statusMessage}
          onClearStatus={() => setStatusMessage(null)}
          onPlaySong={(song, queue, index) => {
            if (queue && queue.length > 0) {
              handlePlaySongs(queue, index ?? Math.max(0, queue.indexOf(song)));
            } else {
              handlePlaySongs([song], 0);
            }
          }}
          onTogglePlay={handleTogglePlay}
          onNext={handleNext}
          onPrevious={handlePrevious}
          onSeek={handleSeek}
          onVolumeChange={handleVolumeChange}
          onToggleLike={handleToggleLike}
          onToggleShuffle={handleToggleShuffle}
          onCycleRepeat={() => {
            const next: RepeatMode =
              playback.repeatMode === "off"
                ? "all"
                : playback.repeatMode === "all"
                  ? "one"
                  : "off";
            handleCycleRepeat(next);
          }}
          onSetRepeatMode={(mode: RepeatMode) => {
            if (!isTauriRuntime()) return;
            void sanjeVibeApi.setRepeatMode(mode).then(applyPlaybackSnapshot);
          }}
          onToggleAutoplaySimilar={() =>
            handleToggleAutoplaySimilarSongs(!playback.autoplaySimilarSongs)
          }
          onPlayNext={handlePlayNext}
          onAddToQueue={handleAddToQueue}
          onClearManualQueue={handleClearManualQueue}
          onRemoveManualQueueAt={handleRemoveManualQueueAt}
          onMoveManualQueue={handleMoveManualQueue}
          onRemoveUpNextAt={handleRemoveUpNextAt}
          onPlayQueueIndex={(idx) => {
            if (!isTauriRuntime()) return;
            void sanjeVibeApi
              .playQueue(playback.queue, idx)
              .then(applyPlaybackSnapshot);
          }}
          onCreatePlaylist={(name) => handleCreatePlaylist(name)}
          onDeletePlaylist={handleDeletePlaylist}
          onRefreshLibrary={() => void refreshLibrary()}
          onChangeMixer={handleMixerChange}
          onChangeEngineer={handleEngineerParamsChange}
          onChangeDj={handleDjChange}
          onApplyStudioPreset={handleApplyStudioPreset}
          onSaveStudioPreset={(preset) => {
            if (!isTauriRuntime()) return;
            void sanjeVibeApi
              .saveStudioPreset(preset)
              .then(() => refreshAudioState());
          }}
          onDeleteStudioPreset={(id) => {
            if (!isTauriRuntime()) return;
            void sanjeVibeApi
              .deleteStudioPreset(id)
              .then(() => refreshAudioState());
          }}
          onRevertToNormal={handleRevertToNormal}
          onOpenAuthModal={handleOpenAuthModal}
          onOpenCsvImport={() => setCsvImportOpen(true)}
          onExportBackup={handleExportBackup}
          onImportBackup={(file) => {
            void file.text().then((json) => handleImportBackup(json));
          }}
          onResetAllSettings={handleResetAllSettings}
        />
        {csvImportOpen && (
          <CsvImportModal
            open={csvImportOpen}
            onClose={() => setCsvImportOpen(false)}
            onImported={() => {
              void refreshLibrary();
            }}
          />
        )}
      </>
    );
  }

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[#07080B] text-[#F1F2F5]">
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <Sidebar
          activeTab={activeTab}
          onSelectTab={handleSelectTab}
          playlists={playlists}
          selectedPlaylistId={selectedPlaylistId}
          onSelectPlaylist={handleSelectPlaylist}
          onCreatePlaylist={handleCreatePlaylist}
          onOpenExternalDisplay={handleOpenExternalDisplay}
          onExportBackup={handleExportBackup}
          onImportBackup={handleImportBackup}
          onOpenCsvImport={() => setCsvImportOpen(true)}
          authState={authState}
          authDiagnostics={authDiagnostics}
          firebaseUser={firebaseUser}
          onOpenAuthModal={handleOpenAuthModal}
          hasActivePreset={playback.activePresetId !== null}
        />

        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          {/* Persistent 64px top header matching sanjevibe_desktop_home.html */}
          <header className="flex h-16 shrink-0 items-center justify-between gap-4 border-b border-[#272D38] bg-[#07080B] px-6 lg:px-8">
            <div className="flex min-w-0 items-baseline gap-4">
              <h1 className="font-display truncate text-xl font-semibold tracking-tight text-[#F1F2F5]">
                {headerTitle}
              </h1>
              <span className="hidden shrink-0 font-mono text-[11px] tabular-nums text-[#626B79] lg:inline">
                InnerTube Direct · 48 kHz / f64
              </span>
            </div>

            <div className="flex items-center gap-2">
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const q = headerSearch.trim();
                  if (!q) return;
                  setSelectedPlaylistId(null);
                  setActiveTab("search");
                  setExternalSearchQuery(q);
                  setExternalSearchSeq((n) => n + 1);
                }}
                role="search"
                className="relative flex w-56 shrink-0 items-center sm:w-72 lg:w-80"
              >
                <Search className="pointer-events-none absolute left-3 h-4 w-4 text-[#9299A6]" />
                <input
                  ref={headerSearchRef}
                  type="search"
                  value={headerSearch}
                  onChange={(e) => setHeaderSearch(e.target.value)}
                  placeholder="Search songs, artists... (⌘K)"
                  className="w-full rounded-[5px] border border-[#272D38] bg-[#12151C] py-1.5 pr-3 pl-9 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
                />
              </form>
              <WhatsNewPopover currentVersion="1.3.0" />
            </div>
          </header>

          <main className="min-w-0 flex-1 overflow-y-auto px-6 py-6 lg:px-8">
          {!isTauriRuntime() && (
            <div className="mx-auto mb-5 max-w-[1200px] rounded-[8px] border border-[#272D38] bg-[#12151C] px-4 py-2.5 text-xs text-[#9299A6]">
              Browser preview active. Run{" "}
              <code className="text-[#269FD6]">npm run tauri dev</code> to attach
              the native Rust Core audio, SQLite, and InnerTube engine.
            </div>
          )}

          {playback.error && (
            <div className="mx-auto mb-5 max-w-[1200px] rounded-[8px] border border-[#EF4444]/40 bg-[#1A1014] px-4 py-2 text-xs text-[#FCA5A5]">
              Playback error: {playback.error}
            </div>
          )}

          {activeTab === "engineer" && selectedPlaylistId === null ? (
            <EngineerModeView
              params={engineerParams}
              djControls={djControls}
              studioPresets={studioPresets}
              activePresetId={playback.activePresetId}
              hasPreviousNormalProfile={playback.hasPreviousNormalProfile}
              playback={playback}
              onChangeParams={handleEngineerParamsChange}
              onChangeDj={handleDjChange}
              onApplyPreset={handleApplyStudioPreset}
              onSavePreset={(preset) => {
                if (!isTauriRuntime()) return;
                void sanjeVibeApi
                  .saveStudioPreset(preset)
                  .then(() => {
                    setStatusMessage(`Saved Studio Preset "${preset.name}".`);
                    return refreshAudioState();
                  })
                  .catch((e: unknown) =>
                    setStatusMessage(e instanceof Error ? e.message : String(e))
                  );
              }}
              onDeletePreset={(id) => {
                if (!isTauriRuntime()) return;
                void sanjeVibeApi
                  .deleteStudioPreset(id)
                  .then(() => refreshAudioState())
                  .catch((e: unknown) =>
                    setStatusMessage(e instanceof Error ? e.message : String(e))
                  );
              }}
              onRevertToNormal={handleRevertToNormal}
              onClose={() => setActiveTab(prevTab)}
            />
          ) : (activeTab === "mixer" ||
              activeTab === "modes" ||
              activeTab === "automix") &&
            selectedPlaylistId === null ? (
            <MixerPanel
              section={activeTab}
              config={mixerConfig}
              engineerParams={engineerParams}
              presets={presets}
              studioPresets={studioPresets}
              activePresetId={playback.activePresetId}
              hasPreviousNormalProfile={playback.hasPreviousNormalProfile}
              playback={playback}
              onChangeConfig={handleMixerChange}
              onChangeEngineerParams={handleEngineerParamsChange}
              onSavePreset={(cfg) => {
                setMixerConfig(cfg);
                if (isTauriRuntime()) {
                  void sanjeVibeApi
                    .saveMixerPreset(cfg)
                    .then(() => refreshLibrary());
                }
              }}
              onDeletePreset={(name) => {
                if (isTauriRuntime()) {
                  void sanjeVibeApi
                    .deleteMixerPreset(name)
                    .then(() => refreshLibrary());
                }
              }}
              onApplyStudioPreset={handleApplyStudioPreset}
              onRevertToNormal={handleRevertToNormal}
              onOpenEngineerMode={openEngineerMode}
            />
          ) : activeTab === "settings" && selectedPlaylistId === null ? (
            <SettingsView
              authState={authState}
              authDiagnostics={authDiagnostics}
              firebaseUser={firebaseUser}
              lastTasteSyncAt={lastTasteSyncAt}
              autoplaySimilarSongs={playback.autoplaySimilarSongs ?? true}
              trackCount={libraryTracks.length}
              downloadCount={downloadStore.records.length || downloads.length}
              playlistCount={playlists.length}
              onToggleAutoplaySimilarSongs={handleToggleAutoplaySimilarSongs}
              onSaveBrandPageId={handleSaveBrandPageId}
              onOpenAuthModal={handleOpenAuthModal}
              onExportBackup={handleExportBackup}
              onOpenEngineerMode={openEngineerMode}
              onOpenExternalDisplay={handleOpenExternalDisplay}
              onResetAllSettings={handleResetAllSettings}
            />
          ) : (
            <SearchBrowseView
              mode={browseMode}
              externalSearchQuery={externalSearchQuery}
              externalSearchSeq={externalSearchSeq}
              likedIds={likedIds}
              libraryTracks={libraryTracks}
              downloads={downloads}
              playlists={playlists}
              queueSongs={playback.queue}
              queueIndex={playback.queueIndex}
              manualQueue={playback.manualQueue}
              autoplayFinding={playback.autoplayFinding}
              currentTrackId={playback.track?.id ?? null}
              autoplaySimilarSongs={playback.autoplaySimilarSongs ?? true}
              onToggleAutoplaySimilarSongs={handleToggleAutoplaySimilarSongs}
              onPlayNext={handlePlayNext}
              onAddToQueue={handleAddToQueue}
              onClearManualQueue={handleClearManualQueue}
              onRemoveManualQueueAt={handleRemoveManualQueueAt}
              onMoveManualQueue={handleMoveManualQueue}
              onRemoveUpNextAt={handleRemoveUpNextAt}
              tasteProfile={tasteProfile}
              playlistSongs={playlistSongs}
              playlistTitle={selectedPlaylist?.name ?? "Playlist"}
              selectedPlaylistId={selectedPlaylistId}
              onPlaySongs={handlePlaySongs}
              onToggleLike={handleToggleLike}
              onDownloadOffline={handleDownloadOffline}
              onDownloadCollection={handleDownloadCollection}
              onRemoveDownload={handleRemoveDownload}
              onDislike={handleDislike}
              onAddToPlaylistPrompt={handleAddToPlaylistPrompt}
              onSelectPlaylist={handleSelectPlaylist}
              onCreatePlaylist={handleCreatePlaylist}
              onRenamePlaylist={handleRenamePlaylist}
              onRemoveFromPlaylist={handleRemoveFromPlaylist}
              onDeletePlaylist={handleDeletePlaylist}
              onOpenCsvImport={() => setCsvImportOpen(true)}
              onNavigateSearch={handleNavigateSearch}
              onNavigateAutoMix={handleNavigateAutoMix}
              featuredSelection={featuredSelection}
              homeSectionsSynced={homeSectionsSynced}
              authDiagnostics={authDiagnostics}
              homeSyncing={homeSyncing}
              hasYtCookie={Boolean(authState.cookie)}
              onSyncTasteNow={() => void refreshTasteSelection(true)}
              onReconnectYtMusic={handleOpenAuthModal}
              onAutoMixQueue={handleAutoMixQueue}
            />
          )}
          </main>
        </div>

        {lyricsOpen && (
          <LyricsDrawer
            song={playback.track}
            upNextSong={
              playback.manualQueue[0] ??
              playback.queue[playback.queueIndex + 1] ??
              null
            }
            audioMode={playback.audioMode}
            bpm={playback.bpm}
            onSeek={handleSeek}
            onToggleDownload={handleDownloadOffline}
            onOpenQueue={() => {
              setSelectedPlaylistId(null);
              setActiveTab("queue");
            }}
            onClose={handleCloseLyrics}
          />
        )}
      </div>

      <CsvImportModal
        open={csvImportOpen}
        onClose={() => setCsvImportOpen(false)}
        onImported={(playlistId, summary) => {
          setStatusMessage(summary);
          setSelectedPlaylistId(playlistId);
          void refreshLibrary();
        }}
      />

      <PlayerBar
        playback={playback}
        isLiked={playback.track ? likedIds.has(playback.track.id) : false}
        lyricsOpen={lyricsOpen}
        queueOpen={activeTab === "queue" && selectedPlaylistId === null}
        onTogglePlay={handleTogglePlay}
        onNext={handleNext}
        onPrevious={handlePrevious}
        onSeek={handleSeek}
        onVolumeChange={handleVolumeChange}
        onToggleLike={handleToggleCurrentLike}
        onToggleDownload={handleDownloadOffline}
        onToggleShuffle={handleToggleShuffle}
        onCycleRepeat={handleCycleRepeat}
        onToggleAutoplay={() =>
          handleToggleAutoplaySimilarSongs(!(playback.autoplaySimilarSongs ?? true))
        }
        onToggleLyrics={handleToggleLyrics}
        onToggleQueue={handleToggleQueue}
        onOpenExternalDisplay={handleOpenExternalDisplay}
      />

      {/* Auto-dismissing floating toast (bottom-right above PlayerBar, zero layout shift) */}
      {statusMessage && (
        <div
          role="status"
          aria-live="polite"
          className="fixed right-6 bottom-24 z-40 flex max-w-sm items-center gap-3 rounded-[8px] border border-[#272D38] bg-[#191E28]/95 px-4 py-2.5 text-xs text-[#F1F2F5] shadow-2xl backdrop-blur-sm transition-opacity"
        >
          <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#269FD6]" />
          <span className="min-w-0 flex-1">{statusMessage}</span>
          <button
            type="button"
            onClick={() => setStatusMessage(null)}
            aria-label="Dismiss notification"
            className="shrink-0 text-[#9299A6] hover:text-[#F1F2F5]"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {authModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
          role="dialog"
          aria-modal="true"
          aria-labelledby="auth-dialog-title"
        >
          <div className="max-h-[90vh] w-full max-w-lg overflow-y-auto rounded-[12px] border border-[#272D38] bg-[#12151C] p-6 shadow-2xl">
            <div className="flex items-start justify-between gap-3 border-b border-[#272D38] pb-4">
              <div className="flex items-center gap-3">
                <img
                  src="/logo.png"
                  alt="SanjeVibe"
                  className="h-10 w-10 rounded-full object-cover ring-1 ring-[#272D38]"
                />
                <div>
                  <h2
                    id="auth-dialog-title"
                    className="font-display text-base font-semibold text-[#F1F2F5]"
                  >
                    YouTube Music Account Sync
                  </h2>
                  <p className="text-xs text-[#9299A6]">
                    {authDiagnostics?.isSignedIn && authDiagnostics.sessionValid
                      ? "YT Music Connected — pulling your real account data"
                      : "Guest Mode — Not Synced"}
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  authCancelRef.current += 1;
                  setAuthModalOpen(false);
                  setAuthError(null);
                  setAuthSigningIn(false);
                  setFirebaseSigningIn(false);
                }}
                aria-label="Close sign-in dialog"
                className="rounded p-1 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {/* Honest privacy disclosure */}
            <div className="mt-4 flex items-start gap-2.5 rounded-[8px] border border-[#22C55E]/25 bg-[#22C55E]/5 px-3.5 py-2.5 text-[11.5px] leading-relaxed text-[#D1D5DB]">
              <Shield className="mt-0.5 h-4 w-4 shrink-0 text-[#22C55E]" />
              <div>
                <div className="font-semibold text-[#F1F2F5]">
                  Stored Strictly in OS Keychain — Zero Tracking
                </div>
                <p className="mt-0.5 text-[#9299A6]">
                  Cookies stay strictly inside your macOS Keychain (never logged,
                  never stored in plaintext SQLite). Only your YouTube Music
                  history, likes, and playlists are fetched directly from
                  InnerTube.
                </p>
              </div>
            </div>

            {/* PRIMARY: YouTube Music Session Import + Live Validation */}
            <div className="mt-4 space-y-3">
              {authDiagnostics?.isSignedIn && authDiagnostics.sessionValid ? (
                <div className="space-y-3 rounded-[8px] border border-[#22C55E]/35 bg-[#22C55E]/10 p-3.5">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <CheckCircle2 className="h-4 w-4 text-[#22C55E]" />
                      <span className="text-sm font-semibold text-[#F1F2F5]">
                        YT Music Connected
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        void sanjeVibeApi.clearAuthState().then(() => {
                          setCookieDraft("");
                          setStatusMessage("Disconnected YouTube Music session.");
                          return refreshLibrary();
                        });
                      }}
                      className="text-xs font-medium text-[#FCA5A5] hover:underline"
                    >
                      Disconnect
                    </button>
                  </div>
                  <p className="text-xs tabular-nums text-[#D1D5DB]">
                    {authDiagnostics.historyCount} history ·{" "}
                    {authDiagnostics.likedSongsCount} liked songs ·{" "}
                    {authDiagnostics.likedPlaylistsCount} playlist items pulled
                  </p>
                  <button
                    type="button"
                    onClick={() => void refreshTasteSelection(true)}
                    className="inline-flex items-center gap-1.5 rounded-[5px] bg-[#269FD6] px-3 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    Re-Sync Home &amp; Explore Now
                  </button>
                </div>
              ) : (
                <div className="space-y-3 rounded-[8px] border border-[#272D38] bg-[#0C0E13] p-3.5">
                  <div>
                    <h3 className="text-xs font-semibold text-[#F1F2F5]">
                      Import YouTube Music Session (Recommended)
                    </h3>
                    <p className="mt-1 text-[11px] leading-relaxed text-[#9299A6]">
                      Google often blocks OAuth inside embedded app windows. Open{" "}
                      <code className="text-[#269FD6]">music.youtube.com</code>{" "}
                      in Chrome/Safari → DevTools → Network → copy a{" "}
                      <code className="text-[#269FD6]">Cookie</code> header (or
                      Netscape <code className="text-[#269FD6]">cookies.txt</code>
                      ) and paste below:
                    </p>
                  </div>
                  <textarea
                    rows={3}
                    value={cookieDraft}
                    onChange={(e) => setCookieDraft(e.target.value)}
                    placeholder="Paste Cookie header (SID=...; SAPISID=...; __Secure-3PAPISID=...) OR Netscape cookies.txt"
                    className="w-full rounded-[6px] border border-[#272D38] bg-[#07080B] p-2.5 text-[11px] text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
                  />
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={ytImporting || !isTauriRuntime() || !cookieDraft.trim()}
                      onClick={() => {
                        setAuthError(null);
                        setYtImporting(true);
                        void sanjeVibeApi
                          .importYtmusicSession(cookieDraft)
                          .then(async (payload) => {
                            setFeaturedSelection(payload.featured);
                            setHomeSectionsSynced(payload.sections);
                            setAuthDiagnostics(payload.diagnostics);
                            if (payload.diagnostics.sessionValid) {
                              setCookieDraft("");
                              setAuthModalOpen(false);
                              setStatusMessage(
                                `YT Music Connected — ${payload.diagnostics.historyCount} history, ${payload.diagnostics.likedSongsCount} likes synced.`
                              );
                            } else {
                              setAuthError(
                                payload.diagnostics.lastError ??
                                  "Imported session returned a logged-out response. Export fresh cookies from music.youtube.com."
                              );
                            }
                            await refreshLibrary();
                          })
                          .catch((e: unknown) => {
                            setAuthError(e instanceof Error ? e.message : String(e));
                          })
                          .finally(() => {
                            setYtImporting(false);
                          });
                      }}
                      className="flex-1 rounded-[6px] bg-[#269FD6] px-4 py-2 text-xs font-semibold text-[#07080B] transition-opacity hover:opacity-90 disabled:opacity-50"
                    >
                      {ytImporting
                        ? "Validating in OS Keychain…"
                        : "Import YouTube Music Session"}
                    </button>
                    <button
                      type="button"
                      disabled={!isTauriRuntime()}
                      onClick={() => {
                        setAuthError(null);
                        setAuthSigningIn(true);
                        const token = ++authCancelRef.current;
                        const timer = window.setTimeout(() => {
                          if (authCancelRef.current === token) {
                            setAuthSigningIn(false);
                            setAuthError(
                              "Login window timed out after 60s. Google may block embedded WebView OAuth — use Import YouTube Music Session above."
                            );
                          }
                        }, 60_000);
                        void sanjeVibeApi
                          .openGoogleSignIn()
                          .catch((e: unknown) => {
                            window.clearTimeout(timer);
                            if (authCancelRef.current === token) {
                              setAuthSigningIn(false);
                              setAuthError(e instanceof Error ? e.message : String(e));
                            }
                          });
                      }}
                      className="rounded-[6px] border border-[#272D38] bg-[#191E28] px-3 py-2 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50 disabled:opacity-50"
                    >
                      {authSigningIn ? "Waiting…" : "Browser Window"}
                    </button>
                  </div>
                  {authSigningIn && (
                    <div className="flex gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          setAuthError(null);
                          void sanjeVibeApi
                            .completeGoogleSignIn()
                            .then((next) => {
                              setAuthState(next);
                              setAuthSigningIn(false);
                              return refreshLibrary();
                            })
                            .catch((e: unknown) =>
                              setAuthError(e instanceof Error ? e.message : String(e))
                            );
                        }}
                        className="flex-1 rounded-[5px] border border-[#269FD6]/50 bg-[#202633] py-1.5 text-xs font-medium text-[#269FD6]"
                      >
                        I&apos;ve signed in — Sync Now
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          authCancelRef.current += 1;
                          setAuthSigningIn(false);
                        }}
                        className="rounded-[5px] border border-[#272D38] px-3 py-1.5 text-xs text-[#9299A6] hover:text-[#F1F2F5]"
                      >
                        Cancel
                      </button>
                    </div>
                  )}
                </div>
              )}

              {authError && (
                <div className="rounded-[6px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-xs text-[#FCA5A5]">
                  {authError}
                </div>
              )}

              {/* SECONDARY: Optional Firebase Gmail Cloud Backup (with 60s timeout + Cancel) */}
              <div className="border-t border-[#272D38] pt-3">
                <button
                  type="button"
                  onClick={() => setShowAdvancedAuth((v) => !v)}
                  className="flex w-full items-center justify-between text-xs text-[#626B79] hover:text-[#9299A6]"
                >
                  <span>
                    Optional: Gmail Cloud Taste Backup (
                    {firebaseUser ? firebaseUser.email ?? "Connected" : "Off"})
                  </span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 transition-transform ${
                      showAdvancedAuth ? "rotate-180" : ""
                    }`}
                  />
                </button>
                {showAdvancedAuth && (
                  <div className="mt-3 space-y-2.5">
                    {firebaseUser ? (
                      <div className="space-y-2.5">
                        <div className="flex items-center gap-3 rounded-[8px] border border-[#272D38] bg-[#0C0E13] p-3">
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-xs font-medium text-[#F1F2F5]">
                              {firebaseUser.displayName ?? "Google Account"}
                            </div>
                            <div className="truncate text-[11px] text-[#9299A6]">
                              {firebaseUser.email}
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={() => {
                              void signOutFirebase().then(() => {
                                setLastTasteSyncAt(null);
                                setStatusMessage("Signed out of Gmail cloud backup.");
                              });
                            }}
                            className="inline-flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2.5 py-1 text-[11px] text-[#F1F2F5] hover:border-[#EF4444]/50"
                          >
                            <LogOut className="h-3 w-3" />
                            Sign Out
                          </button>
                        </div>
                        <div className="flex gap-2">
                          <button
                            type="button"
                            disabled={tasteSyncing || !isTauriRuntime()}
                            onClick={() => void syncMusicTasteWithCloud(firebaseUser)}
                            className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50 disabled:opacity-50"
                          >
                            <RefreshCw
                              className={`h-3.5 w-3.5 ${tasteSyncing ? "animate-spin" : ""}`}
                            />
                            {tasteSyncing ? "Syncing…" : "Sync Cloud Backup"}
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setAuthError(null);
                              void deleteCloudTaste(firebaseUser.uid)
                                .then(() => {
                                  setLastTasteSyncAt(null);
                                  setStatusMessage(
                                    "Deleted your synced music taste copy from the cloud."
                                  );
                                })
                                .catch((e: unknown) =>
                                  setAuthError(
                                    e instanceof Error ? e.message : String(e)
                                  )
                                );
                            }}
                            className="inline-flex items-center gap-1 rounded-[5px] border border-[#272D38] px-2.5 py-1.5 text-xs text-[#9299A6] hover:text-[#FCA5A5]"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                            Delete
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          disabled={firebaseSigningIn}
                          onClick={() => {
                            setAuthError(null);
                            setFirebaseSigningIn(true);
                            const token = ++authCancelRef.current;
                            const timeout = new Promise<never>((_, reject) => {
                              window.setTimeout(
                                () =>
                                  reject(
                                    new Error(
                                      "Google sign-in timed out after 60s. Use Import YouTube Music Session above instead."
                                    )
                                  ),
                                60_000
                              );
                            });
                            void Promise.race([signInWithGoogleFirebase(), timeout])
                              .then(async (user) => {
                                if (authCancelRef.current !== token) return;
                                if (!user) {
                                  setAuthError(
                                    "Embedded WebView redirected instead of returning a session. Use Import YouTube Music Session above."
                                  );
                                  return;
                                }
                                setFirebaseUser(user);
                                await syncMusicTasteWithCloud(user);
                              })
                              .catch((e: unknown) => {
                                if (authCancelRef.current === token) {
                                  setAuthError(
                                    e instanceof Error ? e.message : String(e)
                                  );
                                }
                              })
                              .finally(() => {
                                if (authCancelRef.current === token) {
                                  setFirebaseSigningIn(false);
                                }
                              });
                          }}
                          className="flex flex-1 items-center justify-center gap-2 rounded-[6px] border border-[#272D38] bg-[#191E28] px-4 py-2 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50 disabled:opacity-50"
                        >
                          {firebaseSigningIn
                            ? "Signing in with Google… (60s max)"
                            : "Continue with Google (Cloud Backup)"}
                        </button>
                        {firebaseSigningIn && (
                          <button
                            type="button"
                            onClick={() => {
                              authCancelRef.current += 1;
                              setFirebaseSigningIn(false);
                              setAuthError("Sign-in cancelled.");
                            }}
                            className="rounded-[6px] border border-[#272D38] px-3 py-2 text-xs text-[#9299A6] hover:text-[#F1F2F5]"
                          >
                            Cancel
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
