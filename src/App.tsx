// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  Search,
  X,
} from "lucide-react";
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AuthModal } from "./components/AuthModal";
import { PlayerBar } from "./components/PlayerBar";
import {
  SearchBrowseView,
  type BrowseMode,
} from "./components/SearchBrowseView";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { WhatsNewPopover } from "./components/WhatsNewPopover";
import { MobileShell } from "./components/mobile/MobileShell";

const CsvImportModal = lazy(() =>
  import("./components/CsvImportModal").then((m) => ({ default: m.CsvImportModal }))
);
const EngineerModeView = lazy(() =>
  import("./components/EngineerModeView").then((m) => ({ default: m.EngineerModeView }))
);
const LyricsDrawer = lazy(() =>
  import("./components/LyricsDrawer").then((m) => ({ default: m.LyricsDrawer }))
);
const MixerPanel = lazy(() =>
  import("./components/MixerPanel").then((m) => ({ default: m.MixerPanel }))
);
const SettingsView = lazy(() =>
  import("./components/SettingsView").then((m) => ({ default: m.SettingsView }))
);
const VinylDisplay = lazy(() =>
  import("./components/VinylDisplay").then((m) => ({ default: m.VinylDisplay }))
);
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
  resetPlaybackTelemetry,
  subscribeTelemetry,
} from "./lib/playback-store";
import { mergeTastePreferences } from "./lib/taste-sync";
import {
  getDownloadSnapshot,
  publishDownloadProgress,
  removeDownloadFromStore,
  setDownloadRecords,
  upsertDownloadRecord,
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
  type HomeSyncPayload,
  type AuthViewState,
  type MixerConfig,
  type PlaybackStateEvent,
  type PlaylistRecord,
  type RepeatMode,
  type Song,
  type StudioPreset,
  type TasteProfile,
  type TrackRecord,
} from "./lib/sanjevibe-api";

import { isCoarsePlaybackChanged } from "./lib/playback-change";

const EMPTY_SECTIONS: BrowseSection[] = [];

function formatErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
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
  const [authState, setAuthState] = useState<AuthViewState>({
    hasCookie: false,
    accountName: null,
  });
  const [authModalOpen, setAuthModalOpen] = useState(false);
  const [firebaseUser, setFirebaseUser] = useState<FirebaseTasteUser | null>(
    null
  );
  const [firebaseSigningIn, setFirebaseSigningIn] = useState(false);
  const [ytMusicSigningIn, setYtMusicSigningIn] = useState(false);
  const [tasteSyncing, setTasteSyncing] = useState(false);
  const [lastTasteSyncAt, setLastTasteSyncAt] = useState<string | null>(null);
  const [authError, setAuthError] = useState<string | null>(null);
  const authCancelRef = useRef(0);
  const playbackGenRef = useRef(0);
  const playbackSeqRef = useRef(0);
  const playbackEpochRef = useRef("");
  const playbackRef = useRef<PlaybackStateEvent>(playback);
  playbackRef.current = playback;
  const preDuckVolumeRef = useRef<number | null>(null);
  const lastAndroidMediaSigRef = useRef("");
  const playReqIdRef = useRef(0);
  const homeEpochRef = useRef(0);
  const lastResumeSyncMsRef = useRef(0);
  const lastResumeSessionValidRef = useRef<boolean | null>(null);
  const [feedRevision, setFeedRevision] = useState("guest:0");
  const applyHomePayload = useCallback(
    (payload: HomeSyncPayload) => {
      const incomingEpoch = payload.epoch ?? 0;
      if (incomingEpoch < homeEpochRef.current) {
        return false;
      }
      if (incomingEpoch > homeEpochRef.current) {
        homeEpochRef.current = incomingEpoch;
      }
      setFeedRevision(`${payload.accountScope ?? "guest"}:${incomingEpoch}`);
      setFeaturedSelection(payload.featured);
      setHomeSectionsSynced(payload.sections);
      setAuthDiagnostics(payload.diagnostics);
      return true;
    },
    []
  );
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
      const reportShortcutError = (action: string) => (err: unknown) => {
        setStatusMessage(`Could not ${action}: ${formatErrorMessage(err)}`);
      };
      if (e.code === "Space" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        void sanjeVibeApi
          .togglePlayPause()
          .then((snap) => {
            publishPlaybackTelemetry(snap);
            setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
          })
          .catch(reportShortcutError("toggle playback"));
      } else if (e.key === "ArrowLeft" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void sanjeVibeApi
          .previousTrack()
          .then((snap) => {
            publishPlaybackTelemetry(snap);
            setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
          })
          .catch(reportShortcutError("skip to previous track"));
      } else if (e.key === "ArrowRight" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        void sanjeVibeApi
          .nextTrack()
          .then((snap) => {
            publishPlaybackTelemetry(snap);
            setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
          })
          .catch(reportShortcutError("skip to next track"));
      } else if (e.key === "ArrowLeft" && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        const cur = getLatestTelemetry().positionSec;
        void sanjeVibeApi
          .seekTo(Math.max(0, cur - 5))
          .then((snap) => {
            publishPlaybackTelemetry(snap);
            setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
          })
          .catch(reportShortcutError("seek"));
      } else if (e.key === "ArrowRight" && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        const t = getLatestTelemetry();
        const targetSec =
          t.durationSec > 0
            ? Math.min(t.durationSec, t.positionSec + 5)
            : t.positionSec + 5;
        void sanjeVibeApi
          .seekTo(targetSec)
          .then((snap) => {
            publishPlaybackTelemetry(snap);
            setPlayback((prev) => (isCoarsePlaybackChanged(prev, snap) ? snap : prev));
          })
          .catch(reportShortcutError("seek"));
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
    } catch {
      // Non-fatal during initial mount
    }
  }, []);

  const refreshTasteSelection = useCallback(async (forceSync = false) => {
    if (!isTauriRuntime()) return;
    if (forceSync) setHomeSyncing(true);
    try {
      if (forceSync) {
        const payload = await sanjeVibeApi.syncHomeTaste();
        if (!applyHomePayload(payload)) return;
        const prof = await sanjeVibeApi.getTasteProfile().catch(() => null);
        if (prof && payload.epoch === homeEpochRef.current) setTasteProfile(prof);
        // Remote likes/history are persisted into SQLite during sync — reload the library so
        // Favorites and Recently played reflect the signed-in YouTube Music account.
        void refreshLibrary();
      } else {
        const epoch = homeEpochRef.current;
        const [sel, diag, prof] = await Promise.all([
          sanjeVibeApi.getFeaturedSelection(),
          sanjeVibeApi.getAuthDiagnostics(),
          sanjeVibeApi.getTasteProfile().catch(() => null),
        ]);
        if (epoch !== homeEpochRef.current) return;
        setFeaturedSelection(sel);
        setAuthDiagnostics(diag);
        if (prof) setTasteProfile(prof);
      }
    } catch {
      // Non-fatal
    } finally {
      if (forceSync) setHomeSyncing(false);
    }
  }, [refreshLibrary, applyHomePayload]);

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
        // 2. Bidirectional merge of TastePreferences (languages, era, lockAutoplayLanguage)
        const localPrefs = await sanjeVibeApi.getTastePreferences();
        let remotePrefs = null;
        if (remote?.tastePreferencesJson) {
          try {
            remotePrefs = JSON.parse(remote.tastePreferencesJson);
          } catch {
            remotePrefs = null;
          }
        }
        let localPrefsUpdatedAt = lastTasteSyncAt;
        try {
          const savedTs = localStorage.getItem("sanjevibe.tastePrefsUpdatedAt.v1");
          if (savedTs) localPrefsUpdatedAt = savedTs;
        } catch {
          // ignore storage errors
        }
        const mergedPrefs = mergeTastePreferences(
          localPrefs,
          remotePrefs,
          localPrefsUpdatedAt,
          remote?.updatedAt ?? null
        );
        await sanjeVibeApi.setTastePreferences(mergedPrefs);
        // 3. Push combined local taste snapshot + merged preferences back to Firestore
        const localJson = await sanjeVibeApi.exportBackupJson();
        const saved = await pushTasteToCloud(
          user.uid,
          localJson,
          JSON.stringify(mergedPrefs)
        );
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
    [lastTasteSyncAt, refreshLibrary]
  );

  useEffect(() => {
    if (isVinylMode) return;
    let active = true;
    const unsub = subscribeFirebaseAuth((user) => {
      if (active) setFirebaseUser(user);
    });
    if (!isTauriRuntime()) {
      void completeFirebaseRedirect().then((redirectUser) => {
        if (active && redirectUser) {
          setFirebaseUser(redirectUser);
          setAuthModalOpen(false);
          void syncMusicTasteWithCloud(redirectUser);
        }
      });
    }
    return () => {
      active = false;
      unsub();
    };
  }, [isVinylMode, syncMusicTasteWithCloud]);

  const applyPlaybackSnapshot = useCallback((next: PlaybackStateEvent) => {
    const incomingEpoch = next.coreEpoch ?? "";
    const incomingGen = next.generation ?? 0;
    const incomingSeq = next.seq ?? 0;
    const epochChanged =
      Boolean(incomingEpoch) &&
      Boolean(playbackEpochRef.current) &&
      incomingEpoch !== playbackEpochRef.current;

    if (epochChanged) {
      playbackEpochRef.current = incomingEpoch;
      playbackGenRef.current = incomingGen;
      playbackSeqRef.current = incomingSeq;
    } else {
      if (incomingEpoch && !playbackEpochRef.current) {
        playbackEpochRef.current = incomingEpoch;
      }
      // Once a positive generation is seen, reject any lower generation (including 0).
      if (playbackGenRef.current > 0 && incomingGen < playbackGenRef.current) {
        return;
      }
      // Within the same generation, reject out-of-order sequence updates.
      if (
        incomingGen === playbackGenRef.current &&
        incomingSeq > 0 &&
        playbackSeqRef.current > 0 &&
        incomingSeq < playbackSeqRef.current
      ) {
        return;
      }
      if (incomingGen > playbackGenRef.current) {
        playbackGenRef.current = incomingGen;
        playbackSeqRef.current = incomingSeq;
      } else if (incomingSeq > playbackSeqRef.current) {
        playbackSeqRef.current = incomingSeq;
      }
    }

    publishPlaybackTelemetry(next);
    setPlayback((prev) => (isCoarsePlaybackChanged(prev, next) ? next : prev));
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let unlistenTelemetry: (() => void) | undefined;
    let unlistenAuth: (() => void) | undefined;
    let unlistenHome: (() => void) | undefined;
    let unlistenDownload: (() => void) | undefined;
    if (isTauriRuntime()) {
      void sanjeVibeApi
        .getPlaybackState()
        .then((snap) => {
          if (!cancelled) applyPlaybackSnapshot(snap);
        })
        .catch(() => {});
      void sanjeVibeApi.onPlaybackState(applyPlaybackSnapshot).then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      });
      void sanjeVibeApi
        .onPlaybackTelemetry((tel) => {
          publishPlaybackTelemetry(tel);
        })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenTelemetry = fn;
        });
      void sanjeVibeApi
        .onAuthUpdated((nextAuth) => {
          setAuthState(nextAuth);
          setAuthError(null);
          setAuthModalOpen(false);
          // The native login bridge emits the completed Home payload separately.
          setStatusMessage("YouTube Music session received.");
        })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenAuth = fn;
        });
      void sanjeVibeApi
        .onHomeUpdated((payload) => {
          if (applyHomePayload(payload)) {
            if (payload.diagnostics.sessionValid) setStatusMessage("YouTube Music connected.");
            void sanjeVibeApi.getTasteProfile().then((profile) => {
              if (payload.epoch === homeEpochRef.current) setTasteProfile(profile);
            }).catch(() => {});
            void refreshLibrary();
          }
        })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenHome = fn;
        });
      void sanjeVibeApi
        .onDownloadProgress((ev) => {
          publishDownloadProgress(ev);
          if (ev.status === "completed") {
            void refreshOfflineDownloads();
          }
        })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenDownload = fn;
        });

      // Android: restore encrypted session once from Android Keystore into Rust memory
      // (never stored in React state or localStorage; cleared from JS scope immediately).
      if (typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent)) {
        const win = window as unknown as {
          __SANJEVIBE_NATIVE_AUTH__?: {
            loadSecureSession?: () => Promise<{ cookie: string; authUser?: string | null } | null>;
          };
          SanjeVibeAndroidAuth?: {
            loadSecureSession?: () => void;
          };
          __svLoadResolve?: (v: { cookie: string; authUser?: string | null } | null) => void;
        };
        const loadSession = (): Promise<{ cookie: string; authUser?: string | null } | null> | null => {
          if (win.__SANJEVIBE_NATIVE_AUTH__?.loadSecureSession) {
            return win.__SANJEVIBE_NATIVE_AUTH__.loadSecureSession();
          }
          if (win.SanjeVibeAndroidAuth?.loadSecureSession) {
            return new Promise((resolve) => {
              win.__svLoadResolve = resolve;
              win.SanjeVibeAndroidAuth!.loadSecureSession!();
            });
          }
          return null;
        };
        const sessionPromise = loadSession();
        if (sessionPromise) {
          void sessionPromise
            .then(async (session) => {
              if (cancelled || !session?.cookie) return;
              const payload = await sanjeVibeApi.importYtmusicSession(
                session.cookie,
                undefined,
                session.authUser ?? undefined
              );
              if (!cancelled && applyHomePayload(payload)) {
                void refreshLibrary();
              }
            })
            .catch(() => {
              // Keystore empty or unavailable — remain cleanly in Guest mode
            });
        }
      }
      if (!isVinylMode) {
        void refreshLibrary();
        void refreshAudioState();
        // Fast local hero preview first, then live InnerTube full-Home taste sync in background
        void refreshTasteSelection(false).then(() => refreshTasteSelection(true));
      }
    }
    // A suspended WebView may miss events. Reconcile from real Rust position
    // on resume and when playback advances without fresh telemetry.
    let reconciling = false;
    let lastPosition = -1;
    let lastMotion = performance.now();
    const observeMotion = subscribeTelemetry((event) => {
      if (event.positionSec !== lastPosition) {
        lastPosition = event.positionSec;
        lastMotion = performance.now();
      }
    });
    const reconcilePlayer = () => {
      if (cancelled || reconciling || !isTauriRuntime() || isVinylMode) return;
      reconciling = true;
      void sanjeVibeApi.getPlaybackState()
        .then((snap) => { if (!cancelled) applyPlaybackSnapshot(snap); })
        .catch(() => {})
        .finally(() => { reconciling = false; });
    };
    const positionWatch = window.setInterval(() => {
      const pb = playbackRef.current;
      if (!document.hidden && (pb.isPlaying || pb.isLoading || getLatestTelemetry().isPlaying)
          && performance.now() - lastMotion > 1100) reconcilePlayer();
    }, 750);
    const handleResumeReconcile = () => {
      reconcilePlayer();
      if (!isTauriRuntime() || isVinylMode) return;
      const epoch = homeEpochRef.current;
      void refreshLibrary();
      void sanjeVibeApi
        .getAuthDiagnostics()
        .then((diag) => {
          if (epoch !== homeEpochRef.current) return;
          setAuthDiagnostics(diag);
          const now = Date.now();
          const authChanged =
            lastResumeSessionValidRef.current !== null &&
            lastResumeSessionValidRef.current !== diag.sessionValid;
          lastResumeSessionValidRef.current = diag.sessionValid;
          if (!authChanged && now - lastResumeSyncMsRef.current < 15_000) {
            return;
          }
          lastResumeSyncMsRef.current = now;
          if (diag.sessionValid || homeEpochRef.current === 0) {
            void refreshTasteSelection(true);
          } else {
            void refreshTasteSelection(false);
          }
        })
        .catch(() => {});
    };
    (window as unknown as { __SANJEVIBE_ON_RESUME__?: () => void }).__SANJEVIBE_ON_RESUME__ =
      handleResumeReconcile;
    const onVisibility = () => {
      if (document.visibilityState === "visible") handleResumeReconcile();
    };
    document.addEventListener("visibilitychange", onVisibility);

    // Android native background playback bridge (MediaSession, notification, audio focus, WakeLock).
    const isAndroidUa =
      typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);
    type AndroidMediaBridge = { updateState?: (json: string) => void };
    type AndroidMediaAction =
      | { type: "play" | "pause" | "toggle" | "next" | "previous" | "stop" | "unduck" }
      | { type: "seek"; positionSec: number }
      | { type: "duck"; factor: number };

    const pushAndroidMediaState = () => {
      if (!isAndroidUa || isVinylMode) return;
      const bridge = (window as unknown as { SanjeVibeAndroidMedia?: AndroidMediaBridge })
        .SanjeVibeAndroidMedia;
      if (!bridge?.updateState) return;
      const pb = playbackRef.current;
      const tel = getLatestTelemetry();
      const phase = tel.generation >= (pb.generation ?? 0) ? tel.phase : pb.phase ?? "idle";
      const track = pb.track;
      const hasTrack = Boolean(track);
      const isBusy =
        pb.isLoading ||
        phase === "resolving" ||
        phase === "connecting" ||
        phase === "buffering" ||
        phase === "recovering";
      const isPlaying = !isBusy && (tel.generation >= (pb.generation ?? 0) ? tel.isPlaying : pb.isPlaying);
      const posSec = Math.max(0, tel.generation >= (pb.generation ?? 0) ? tel.positionSec : pb.positionSec);
      const durSec = Math.max(
        0,
        tel.durationSec > 0 ? tel.durationSec : pb.durationSec > 0 ? pb.durationSec : track?.duration ?? 0
      );
      const candidateArt =
        pb.artworkUrl && pb.artworkUrl.startsWith("https://")
          ? pb.artworkUrl
          : track?.thumbnail && track.thumbnail.startsWith("https://")
            ? track.thumbnail
            : track?.id
              ? `https://i.ytimg.com/vi/${track.id}/hqdefault.jpg`
              : "";
      const sig = `${track?.id ?? ""}|${track?.title ?? ""}|${track?.artist ?? ""}|${candidateArt}|${isPlaying}|${isBusy}|${Math.floor(posSec)}|${Math.round(durSec)}|${pb.generation ?? 0}`;
      if (sig === lastAndroidMediaSigRef.current) return;
      lastAndroidMediaSigRef.current = sig;
      try {
        bridge.updateState(
          JSON.stringify({
            trackId: track?.id ?? "",
            title: track?.title ?? "",
            artist: track?.artist ?? "",
            artworkUrl: candidateArt,
            isPlaying,
            isLoading: isBusy,
            hasTrack,
            positionMs: Math.round(posSec * 1000),
            durationMs: Math.round(durSec * 1000),
            generation: pb.generation ?? 0,
          })
        );
      } catch {
        // Ignore bridge serialization/lifecycle race
      }
    };

    const unsubAndroidTel = isAndroidUa ? subscribeTelemetry(pushAndroidMediaState) : undefined;
    if (isAndroidUa) {
      pushAndroidMediaState();
      (window as unknown as { __SANJEVIBE_MEDIA_ACTION__?: (a: AndroidMediaAction) => void })
        .__SANJEVIBE_MEDIA_ACTION__ = (action: AndroidMediaAction) => {
        if (!action || typeof action.type !== "string") return;
        switch (action.type) {
          case "play":
            preDuckVolumeRef.current = null;
            void sanjeVibeApi.setPlaying(true).then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "pause":
            void sanjeVibeApi.setPlaying(false).then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "toggle":
            void sanjeVibeApi.togglePlayPause().then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "next":
            void sanjeVibeApi.nextTrack().then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "previous":
            void sanjeVibeApi.previousTrack().then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "stop":
            preDuckVolumeRef.current = null;
            void sanjeVibeApi.stopPlayback().then(applyPlaybackSnapshot).catch(() => {});
            break;
          case "seek":
            if (Number.isFinite(action.positionSec)) {
              void sanjeVibeApi
                .seekTo(Math.max(0, action.positionSec))
                .then(applyPlaybackSnapshot)
                .catch(() => {});
            }
            break;
          case "duck": {
            const factor = Number.isFinite(action.factor) ? Math.min(1, Math.max(0.05, action.factor)) : 0.25;
            if (preDuckVolumeRef.current === null) {
              preDuckVolumeRef.current = playbackRef.current.volume;
            }
            const target = Math.max(0.05, preDuckVolumeRef.current * factor);
            void sanjeVibeApi.setVolume(target).then(applyPlaybackSnapshot).catch(() => {});
            break;
          }
          case "unduck": {
            if (preDuckVolumeRef.current !== null) {
              const restore = preDuckVolumeRef.current;
              preDuckVolumeRef.current = null;
              void sanjeVibeApi.setVolume(restore).then(applyPlaybackSnapshot).catch(() => {});
            }
            break;
          }
        }
      };
    }

    return () => {
      cancelled = true;
      window.clearInterval(positionWatch);
      observeMotion();
      document.removeEventListener("visibilitychange", onVisibility);
      delete (window as unknown as { __SANJEVIBE_ON_RESUME__?: () => void })
        .__SANJEVIBE_ON_RESUME__;
      if (unsubAndroidTel) unsubAndroidTel();
      if (isAndroidUa) {
        delete (window as unknown as { __SANJEVIBE_MEDIA_ACTION__?: unknown })
          .__SANJEVIBE_MEDIA_ACTION__;
      }
      if (unlisten) unlisten();
      if (unlistenTelemetry) unlistenTelemetry();
      if (unlistenAuth) unlistenAuth();
      if (unlistenHome) unlistenHome();
      if (unlistenDownload) unlistenDownload();
    };
  }, [
    isVinylMode,
    refreshLibrary,
    refreshOfflineDownloads,
    applyPlaybackSnapshot,
    applyHomePayload,
    refreshTasteSelection,
  ]);

  const likedIds = useMemo(
    () => new Set(libraryTracks.filter((t) => t.liked).map((t) => t.song.id)),
    [libraryTracks]
  );

  const librarySongById = useMemo(() => {
    const map = new Map<string, Song>();
    for (const item of libraryTracks) {
      map.set(item.song.id, item.song);
    }
    return map;
  }, [libraryTracks]);

  const selectedPlaylist = useMemo(
    () => playlists.find((p) => p.id === selectedPlaylistId) ?? null,
    [playlists, selectedPlaylistId]
  );
  const playlistSongs: Song[] = useMemo(
    () =>
      selectedPlaylist
        ? selectedPlaylist.trackIds
            .map((id) => librarySongById.get(id))
            .filter((s): s is Song => Boolean(s))
        : [],
    [selectedPlaylist, librarySongById]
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

  // Close top-level modals on Android hardware/gesture back press before delegating to MobileShell.
  useEffect(() => {
    if (!isMobile || (!authModalOpen && !csvImportOpen)) return;
    const win = window as unknown as { __SANJEVIBE_ON_BACK__?: () => boolean };
    const prev = win.__SANJEVIBE_ON_BACK__;
    win.__SANJEVIBE_ON_BACK__ = () => {
      if (authModalOpen) {
        authCancelRef.current += 1;
        setAuthModalOpen(false);
        setAuthError(null);
        setFirebaseSigningIn(false);
        return true;
      }
      if (csvImportOpen) {
        setCsvImportOpen(false);
        return true;
      }
      return prev ? prev() : false;
    };
    return () => {
      if (prev) {
        win.__SANJEVIBE_ON_BACK__ = prev;
      } else {
        delete win.__SANJEVIBE_ON_BACK__;
      }
    };
  }, [isMobile, authModalOpen, csvImportOpen]);

  const handlePlaySongs = useCallback(
    (songs: Song[], index: number) => {
      const target = songs[index];
      if (!target) return;
      const reqId = ++playReqIdRef.current;
      resetPlaybackTelemetry(target.duration ?? 0, "resolving");
      // Instant optimistic UI feedback while Rust aborts prior tasks & prepares audio asynchronously
      setPlayback((prev) => ({
        ...prev,
        track: target,
        artworkUrl: upgradeArtworkUrl(target.thumbnail, target.id, 1200),
        isLoading: true,
        isPlaying: false,
        isMixing: false,
        positionSec: 0,
        bufferRatio: 0,
        phase: "resolving",
        durationSec: target.duration ?? 0,
        queue: songs,
        queueIndex: index,
        error: null,
      }));
      const call =
        songs.length === 1 && index === 0
          ? sanjeVibeApi.playSong(target)
          : sanjeVibeApi.playQueue(songs, index);
      void call
        .then((snap) => {
          if (reqId !== playReqIdRef.current) return;
          applyPlaybackSnapshot(snap);
        })
        .catch((e: unknown) => {
          if (reqId !== playReqIdRef.current) return;
          const msg = formatErrorMessage(e);
          resetPlaybackTelemetry(target.duration ?? 0, "failed");
          setPlayback((prev) => ({
            ...prev,
            isLoading: false,
            isPlaying: false,
            phase: "failed",
            error: msg,
          }));
          setStatusMessage(`Playback failed: ${msg}`);
        });
    },
    [applyPlaybackSnapshot]
  );

  const handleRetryPlayback = useCallback(() => {
    const target = playback.track;
    if (!target) return;
    if (playback.queue.length > 0 && playback.queue[playback.queueIndex]?.id === target.id) {
      handlePlaySongs(playback.queue, playback.queueIndex);
    } else {
      handlePlaySongs([target], 0);
    }
  }, [playback.track, playback.queue, playback.queueIndex, handlePlaySongs]);

  const handleDismissPlaybackError = useCallback(() => {
    setPlayback((prev) => ({
      ...prev,
      error: null,
      phase: prev.phase === "failed" ? "idle" : prev.phase,
    }));
  }, []);

  const handleToggleLike = useCallback(
    (song: Song) => {
      void sanjeVibeApi
        .toggleLike(song)
        .then(() => refreshLibrary())
        .catch((err) =>
          setStatusMessage(`Could not update like: ${formatErrorMessage(err)}`)
        );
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
      if (getDownloadSnapshot().downloadedIds.has(song.id)) {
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
    [handleRemoveDownload, refreshLibrary]
  );

  const handleDownloadCollection = useCallback(
    (songs: Song[]) => {
      const { downloadedIds } = getDownloadSnapshot();
      const pending = songs.filter((s) => !downloadedIds.has(s.id));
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
    [refreshLibrary]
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
    (sec: number) =>
      void sanjeVibeApi
        .seekTo(sec)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Seek failed: ${formatErrorMessage(err)}`)
        ),
    [applyPlaybackSnapshot]
  );

  const handleTogglePlay = useCallback(
    () =>
      void sanjeVibeApi
        .togglePlayPause()
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Playback error: ${formatErrorMessage(err)}`)
        ),
    [applyPlaybackSnapshot]
  );

  const handleNext = useCallback(() => {
    const reqId = ++playReqIdRef.current;
    const pb = playbackRef.current;
    const nextTrack =
      pb.manualQueue[0] ??
      (!pb.shuffleEnabled && pb.repeatMode !== "one"
        ? pb.queue[pb.queueIndex + 1]
        : undefined);
    if (nextTrack) {
      resetPlaybackTelemetry(nextTrack.duration ?? 0, "resolving");
      setPlayback((prev) => ({
        ...prev,
        track: nextTrack,
        artworkUrl: upgradeArtworkUrl(nextTrack.thumbnail, nextTrack.id, 1200),
        isLoading: true,
        isPlaying: false,
        isMixing: false,
        positionSec: 0,
        bufferRatio: 0,
        phase: "resolving",
        durationSec: nextTrack.duration ?? 0,
        error: null,
      }));
    }
    void sanjeVibeApi
      .nextTrack()
      .then((snap) => {
        if (reqId !== playReqIdRef.current) return;
        applyPlaybackSnapshot(snap);
      })
      .catch((err) => {
        if (reqId !== playReqIdRef.current) return;
        const msg = formatErrorMessage(err);
        setStatusMessage(`Could not skip track: ${msg}`);
        void sanjeVibeApi
          .getPlaybackState()
          .then((snap) => {
            if (reqId === playReqIdRef.current) applyPlaybackSnapshot(snap);
          })
          .catch(() => {
            if (reqId === playReqIdRef.current) setPlayback(pb);
          });
      });
  }, [applyPlaybackSnapshot]);

  const handlePrevious = useCallback(() => {
    const reqId = ++playReqIdRef.current;
    const pb = playbackRef.current;
    const prevTrack =
      !pb.shuffleEnabled && pb.queueIndex > 0 && pb.positionSec <= 3
        ? pb.queue[pb.queueIndex - 1]
        : undefined;
    if (prevTrack) {
      resetPlaybackTelemetry(prevTrack.duration ?? 0, "resolving");
      setPlayback((prev) => ({
        ...prev,
        track: prevTrack,
        artworkUrl: upgradeArtworkUrl(prevTrack.thumbnail, prevTrack.id, 1200),
        isLoading: true,
        isPlaying: false,
        isMixing: false,
        positionSec: 0,
        bufferRatio: 0,
        phase: "resolving",
        durationSec: prevTrack.duration ?? 0,
        error: null,
      }));
    }
    void sanjeVibeApi
      .previousTrack()
      .then((snap) => {
        if (reqId !== playReqIdRef.current) return;
        applyPlaybackSnapshot(snap);
      })
      .catch((err) => {
        if (reqId !== playReqIdRef.current) return;
        const msg = formatErrorMessage(err);
        setStatusMessage(`Could not play previous track: ${msg}`);
        void sanjeVibeApi
          .getPlaybackState()
          .then((snap) => {
            if (reqId === playReqIdRef.current) applyPlaybackSnapshot(snap);
          })
          .catch(() => {
            if (reqId === playReqIdRef.current) setPlayback(pb);
          });
      });
  }, [applyPlaybackSnapshot]);

  const handleVolumeChange = useCallback(
    (vol: number) =>
      void sanjeVibeApi
        .setVolume(vol)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Volume update failed: ${formatErrorMessage(err)}`)
        ),
    [applyPlaybackSnapshot]
  );

  const handleToggleCurrentLike = useCallback(() => {
    if (!playback.track) return;
    void sanjeVibeApi
      .toggleLike(playback.track)
      .then(() => refreshLibrary())
      .catch((err) =>
        setStatusMessage(`Could not update like: ${formatErrorMessage(err)}`)
      );
  }, [playback.track, refreshLibrary]);

  const handleToggleShuffle = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .toggleShuffle()
      .then(applyPlaybackSnapshot)
      .catch((err) =>
        setStatusMessage(`Could not toggle shuffle: ${formatErrorMessage(err)}`)
      );
  }, [applyPlaybackSnapshot]);

  const handleCycleRepeat = useCallback(
    (next: RepeatMode) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .setRepeatMode(next)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not change repeat mode: ${formatErrorMessage(err)}`)
        );
    },
    [applyPlaybackSnapshot]
  );

  const handleSetRepeatMode = useCallback(
    (mode: RepeatMode) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .setRepeatMode(mode)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not change repeat mode: ${formatErrorMessage(err)}`)
        );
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
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not toggle AutoPlay: ${formatErrorMessage(err)}`)
        );
    },
    [applyPlaybackSnapshot]
  );

  const handleToggleAutoplayBar = useCallback(() => {
    handleToggleAutoplaySimilarSongs(!(playback.autoplaySimilarSongs ?? true));
  }, [handleToggleAutoplaySimilarSongs, playback.autoplaySimilarSongs]);

  const handlePlayQueueIndex = useCallback(
    (idx: number) => {
      if (!isTauriRuntime()) return;
      const target = playback.queue[idx];
      const reqId = ++playReqIdRef.current;
      resetPlaybackTelemetry(target?.duration ?? 0, "resolving");
      if (target) {
        setPlayback((prev) => ({
          ...prev,
          track: target,
          artworkUrl: upgradeArtworkUrl(target.thumbnail, target.id, 1200),
          isLoading: true,
          isPlaying: false,
          isMixing: false,
          positionSec: 0,
          bufferRatio: 0,
          phase: "resolving",
          durationSec: target.duration ?? 0,
          queueIndex: idx,
          error: null,
        }));
      }
      void sanjeVibeApi
        .playQueue(playback.queue, idx)
        .then((snap) => {
          if (reqId !== playReqIdRef.current) return;
          applyPlaybackSnapshot(snap);
        })
        .catch((err) => {
          if (reqId !== playReqIdRef.current) return;
          const msg = formatErrorMessage(err);
          resetPlaybackTelemetry(target?.duration ?? 0, "failed");
          setPlayback((prev) => ({
            ...prev,
            isLoading: false,
            isPlaying: false,
            phase: "failed",
            error: msg,
          }));
          setStatusMessage(`Playback failed: ${msg}`);
        });
    },
    [applyPlaybackSnapshot, playback.queue]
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
      void sanjeVibeApi
        .playNext(song)
        .then((snap) => {
          applyPlaybackSnapshot(snap);
          setStatusMessage(`Playing "${song.title}" next.`);
        })
        .catch((err) => {
          setStatusMessage(`Could not queue "${song.title}": ${String(err)}`);
        });
    },
    [applyPlaybackSnapshot]
  );

  const handleAddToQueue = useCallback(
    (song: Song) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .addToQueue(song)
        .then((snap) => {
          applyPlaybackSnapshot(snap);
          setStatusMessage(`Added "${song.title}" to queue.`);
        })
        .catch((err) => {
          setStatusMessage(`Could not queue "${song.title}": ${String(err)}`);
        });
    },
    [applyPlaybackSnapshot]
  );

  const handleSignInYouTubeMusic = useCallback(() => {
    if (!isTauriRuntime()) return;
    setAuthError(null);
    setYtMusicSigningIn(true);
    const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
    const isAndroid = /Android/i.test(ua);

    if (isAndroid) {
      const win = window as unknown as {
        __SANJEVIBE_NATIVE_AUTH__?: {
          signInYouTubeMusic?: () => Promise<{ cookie: string; authUser?: string | null }>;
        };
        SanjeVibeAndroidAuth?: {
          signInYouTubeMusic?: () => void;
        };
        __svYtResolve?: (v: { cookie: string; authUser?: string | null }) => void;
        __svYtReject?: (err: Error) => void;
      };

      const startYtMusicLogin = (): Promise<{ cookie: string; authUser?: string | null }> => {
        if (win.__SANJEVIBE_NATIVE_AUTH__?.signInYouTubeMusic) {
          return win.__SANJEVIBE_NATIVE_AUTH__.signInYouTubeMusic();
        }
        if (win.SanjeVibeAndroidAuth?.signInYouTubeMusic) {
          return new Promise<{ cookie: string; authUser?: string | null }>((resolve, reject) => {
            win.__svYtResolve = resolve;
            win.__svYtReject = reject;
            win.SanjeVibeAndroidAuth!.signInYouTubeMusic!();
          });
        }
        return Promise.reject(
          new Error(
            "YouTube Music in-app login bridge is missing in this Android build."
          )
        );
      };

      void startYtMusicLogin()
        .then(async ({ cookie, authUser }) => {
          const payload = await sanjeVibeApi.importYtmusicSession(
            cookie,
            undefined,
            authUser ?? undefined
          );
          if (!applyHomePayload(payload)) return;
          if (!payload.diagnostics.sessionValid) {
            setAuthError("YouTube Music could not verify this session. Please reconnect.");
            return;
          }
          const refreshed = await sanjeVibeApi.getAuthState();
          setAuthState(refreshed);
          // The sync persisted remote likes/history into SQLite — reload Library/Favorites.
          void refreshLibrary();
          setStatusMessage("YouTube Music connected.");
          setAuthModalOpen(false);
        })
        .catch((err) => {
          setAuthError(
            err instanceof Error ? err.message : "YouTube Music sign-in failed."
          );
        })
        .finally(() => setYtMusicSigningIn(false));
      return;
    }

    // Desktop (macOS / Windows): open native WebviewWindow loading music.youtube.com sign-in
    void sanjeVibeApi
      .openGoogleSignIn()
      .then(() => {
        setStatusMessage(
          "Complete Google sign-in in the YouTube Music window…"
        );
      })
      .catch((err) => {
        setAuthError(
          err instanceof Error
            ? err.message
            : "Could not open YouTube Music sign-in window."
        );
      })
      .finally(() => setYtMusicSigningIn(false));
  }, [refreshLibrary, applyHomePayload]);

  const handleSignOutYouTubeMusic = useCallback(() => {
    if (!isTauriRuntime()) return;
    if (typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent)) {
      const win = window as unknown as {
        __SANJEVIBE_NATIVE_AUTH__?: {
          clearSecureSession?: () => void;
        };
        SanjeVibeAndroidAuth?: {
          clearSecureSession?: () => void;
        };
      };
      try {
        if (win.__SANJEVIBE_NATIVE_AUTH__?.clearSecureSession) {
          win.__SANJEVIBE_NATIVE_AUTH__.clearSecureSession();
        } else {
          win.SanjeVibeAndroidAuth?.clearSecureSession?.();
        }
      } catch {
        // Non-fatal; Rust clear_auth_state still runs below
      }
    }
    void sanjeVibeApi
      .clearAuthState()
      .then(async (epoch) => {
        if (epoch < homeEpochRef.current) return;
        homeEpochRef.current = epoch;
        setFeedRevision(`guest:${epoch}`);
        setHomeSectionsSynced(null);
        setFeaturedSelection(null);
        setTasteProfile(null);
        setAuthState({
          hasCookie: false,
          accountName: null,
          authUser: null,
          pageId: null,
        });
        const diag = await sanjeVibeApi.getAuthDiagnostics();
        if (epoch !== homeEpochRef.current) return;
        setAuthDiagnostics(diag);
        void refreshTasteSelection(true);
        setStatusMessage("Disconnected YouTube Music account.");
      })
      .catch((err) => {
        setAuthError(String(err));
      });
  }, [refreshTasteSelection]);

  const handleClearManualQueue = useCallback(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .clearManualQueue()
      .then((snap) => {
        applyPlaybackSnapshot(snap);
        setStatusMessage("Cleared manual queue.");
      })
      .catch((err) =>
        setStatusMessage(`Could not clear queue: ${formatErrorMessage(err)}`)
      );
  }, [applyPlaybackSnapshot]);

  const handleRemoveManualQueueAt = useCallback(
    (index: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .removeManualQueueAt(index)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not update queue: ${formatErrorMessage(err)}`)
        );
    },
    [applyPlaybackSnapshot]
  );

  const handleMoveManualQueue = useCallback(
    (from: number, to: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .moveManualQueue(from, to)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not reorder queue: ${formatErrorMessage(err)}`)
        );
    },
    [applyPlaybackSnapshot]
  );

  const handleRemoveUpNextAt = useCallback(
    (contextIndex: number) => {
      if (!isTauriRuntime()) return;
      void sanjeVibeApi
        .removeUpNextAt(contextIndex)
        .then(applyPlaybackSnapshot)
        .catch((err) =>
          setStatusMessage(`Could not update queue: ${formatErrorMessage(err)}`)
        );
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
      <Suspense fallback={<div className="h-screen w-screen bg-[#07080B]" />}>
        <VinylDisplay
          track={playback.track}
          artworkUrl={playback.artworkUrl}
          bpm={playback.bpm}
        />
      </Suspense>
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
          feedRevision={feedRevision}
          homeSections={homeSectionsSynced ?? EMPTY_SECTIONS}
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
          onNotify={(msg) => setStatusMessage(msg)}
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
          onSetRepeatMode={handleSetRepeatMode}
          onToggleAutoplaySimilar={() =>
            handleToggleAutoplaySimilarSongs(!playback.autoplaySimilarSongs)
          }
          onPlayNext={handlePlayNext}
          onAddToQueue={handleAddToQueue}
          onClearManualQueue={handleClearManualQueue}
          onRemoveManualQueueAt={handleRemoveManualQueueAt}
          onMoveManualQueue={handleMoveManualQueue}
          onRemoveUpNextAt={handleRemoveUpNextAt}
          onPlayQueueIndex={handlePlayQueueIndex}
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
          <Suspense fallback={null}>
            <CsvImportModal
              open={csvImportOpen}
              onClose={() => setCsvImportOpen(false)}
              onImported={() => {
                void refreshLibrary();
              }}
            />
          </Suspense>
        )}
        <AuthModal
          open={authModalOpen}
          firebaseUser={firebaseUser}
          firebaseSigningIn={firebaseSigningIn}
          ytMusicSignedIn={Boolean(authDiagnostics?.isSignedIn && authDiagnostics.sessionValid)}
          ytMusicAccountLabel={authDiagnostics?.accountLabel ?? authState.accountName}
          ytMusicSigningIn={ytMusicSigningIn}
          tasteSyncing={tasteSyncing}
          lastTasteSyncAt={lastTasteSyncAt}
          authError={authError}
          isTauri={isTauriRuntime()}
          onSignInYouTubeMusic={handleSignInYouTubeMusic}
          onSignOutYouTubeMusic={handleSignOutYouTubeMusic}
          onClose={() => {
            authCancelRef.current += 1;
            setAuthModalOpen(false);
            setAuthError(null);
            setFirebaseSigningIn(false);
          }}
          onSignInGoogle={() => {
            setAuthError(null);
            setFirebaseSigningIn(true);
            const token = ++authCancelRef.current;
            const timeout = new Promise<never>((_, reject) => {
              window.setTimeout(
                () =>
                  reject(
                    new Error(
                      "Google sign-in timed out after 60s. Ensure Firebase Auth is configured for this app."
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
                    "Redirecting for Google sign-in… If blocked inside the app WebView, complete Firebase Android/Deep-Link setup."
                  );
                  return;
                }
                setFirebaseUser(user);
                await syncMusicTasteWithCloud(user);
              })
              .catch((e: unknown) => {
                if (authCancelRef.current === token) {
                  setAuthError(e instanceof Error ? e.message : String(e));
                }
              })
              .finally(() => {
                if (authCancelRef.current === token) {
                  setFirebaseSigningIn(false);
                }
              });
          }}
          onCancelSignIn={() => {
            authCancelRef.current += 1;
            setFirebaseSigningIn(false);
            setAuthError("Sign-in cancelled.");
          }}
          onSignOut={() => {
            void signOutFirebase().then(() => {
              setLastTasteSyncAt(null);
              setStatusMessage("Signed out of SanjeVibe.");
            });
          }}
          onSyncNow={() => {
            if (firebaseUser) void syncMusicTasteWithCloud(firebaseUser);
          }}
        />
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
              <WhatsNewPopover currentVersion={__APP_VERSION__} />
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
            <div className="mx-auto mb-5 flex max-w-[1200px] items-center gap-3 rounded-[8px] border border-[#EF4444]/40 bg-[#1A1014] px-4 py-2 text-xs text-[#FCA5A5]">
              <span className="min-w-0 flex-1">
                Playback error: {playback.error}
              </span>
              {playback.track && (
                <button
                  type="button"
                  onClick={handleRetryPlayback}
                  className="shrink-0 rounded-full bg-[#EF4444]/20 px-3 py-1 text-[11px] font-semibold text-[#FECACA] hover:bg-[#EF4444]/30"
                >
                  Retry
                </button>
              )}
              <button
                type="button"
                onClick={handleDismissPlaybackError}
                aria-label="Dismiss playback error"
                className="shrink-0 p-1 text-[#FCA5A5]/80 hover:text-[#FECACA]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          )}

          {activeTab === "engineer" && selectedPlaylistId === null ? (
            <Suspense fallback={<div className="p-6 text-xs text-[#9299A6]">Loading Engineer Studio…</div>}>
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
            </Suspense>
          ) : (activeTab === "mixer" ||
              activeTab === "modes" ||
              activeTab === "automix") &&
            selectedPlaylistId === null ? (
            <Suspense fallback={<div className="p-6 text-xs text-[#9299A6]">Loading audio controls…</div>}>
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
            </Suspense>
          ) : activeTab === "settings" && selectedPlaylistId === null ? (
            <Suspense fallback={<div className="p-6 text-xs text-[#9299A6]">Loading settings…</div>}>
              <SettingsView
                authState={authState}
                authDiagnostics={authDiagnostics}
                firebaseUser={firebaseUser}
                lastTasteSyncAt={lastTasteSyncAt}
                autoplaySimilarSongs={playback.autoplaySimilarSongs ?? true}
                trackCount={libraryTracks.length}
                downloadCount={getDownloadSnapshot().records.length || downloads.length}
                playlistCount={playlists.length}
                onToggleAutoplaySimilarSongs={handleToggleAutoplaySimilarSongs}
                onSaveBrandPageId={handleSaveBrandPageId}
                onOpenAuthModal={handleOpenAuthModal}
                onExportBackup={handleExportBackup}
                onOpenEngineerMode={openEngineerMode}
                onOpenExternalDisplay={handleOpenExternalDisplay}
                onResetAllSettings={handleResetAllSettings}
              />
            </Suspense>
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
              mixTitle={playback.mixTitle ?? null}
              mixSubtitle={playback.mixSubtitle ?? null}
              mixSourceLabel={playback.mixSourceLabel ?? null}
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
              feedRevision={feedRevision}
              homeSectionsSynced={homeSectionsSynced}
              authDiagnostics={authDiagnostics}
              homeSyncing={homeSyncing}
              hasYtCookie={Boolean(authState.hasCookie)}
              onSyncTasteNow={() => void refreshTasteSelection(true)}
              onReconnectYtMusic={handleOpenAuthModal}
              onAutoMixQueue={handleAutoMixQueue}
            />
          )}
          </main>
        </div>

        {lyricsOpen && (
          <Suspense fallback={null}>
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
          </Suspense>
        )}
      </div>

      {csvImportOpen && (
        <Suspense fallback={null}>
          <CsvImportModal
            open={csvImportOpen}
            onClose={() => setCsvImportOpen(false)}
            onImported={(playlistId, summary) => {
              setStatusMessage(summary);
              setSelectedPlaylistId(playlistId);
              void refreshLibrary();
            }}
          />
        </Suspense>
      )}

      <PlayerBar
        playback={playback}
        isLiked={playback.track ? likedIds.has(playback.track.id) : false}
        lyricsOpen={lyricsOpen}
        queueOpen={activeTab === "queue" && selectedPlaylistId === null}
        onTogglePlay={handleTogglePlay}
        onRetryPlayback={handleRetryPlayback}
        onNext={handleNext}
        onPrevious={handlePrevious}
        onSeek={handleSeek}
        onVolumeChange={handleVolumeChange}
        onToggleLike={handleToggleCurrentLike}
        onToggleDownload={handleDownloadOffline}
        onToggleShuffle={handleToggleShuffle}
        onCycleRepeat={handleCycleRepeat}
        onToggleAutoplay={handleToggleAutoplayBar}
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

      <AuthModal
        open={authModalOpen}
        firebaseUser={firebaseUser}
        firebaseSigningIn={firebaseSigningIn}
        ytMusicSignedIn={Boolean(authDiagnostics?.isSignedIn && authDiagnostics.sessionValid)}
        ytMusicAccountLabel={authDiagnostics?.accountLabel ?? authState.accountName}
        ytMusicSigningIn={ytMusicSigningIn}
        tasteSyncing={tasteSyncing}
        lastTasteSyncAt={lastTasteSyncAt}
        authError={authError}
        isTauri={isTauriRuntime()}
        onSignInYouTubeMusic={handleSignInYouTubeMusic}
        onSignOutYouTubeMusic={handleSignOutYouTubeMusic}
        onClose={() => {
          authCancelRef.current += 1;
          setAuthModalOpen(false);
          setAuthError(null);
          setFirebaseSigningIn(false);
        }}
        onSignInGoogle={() => {
          setAuthError(null);
          setFirebaseSigningIn(true);
          const token = ++authCancelRef.current;
          const timeout = new Promise<never>((_, reject) => {
            window.setTimeout(
              () =>
                reject(
                  new Error(
                    "Google sign-in timed out after 60s. Ensure Firebase Auth is configured for this app."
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
                  "Redirecting for Google sign-in… If blocked inside the app WebView, complete Firebase Android/Deep-Link setup."
                );
                return;
              }
              setFirebaseUser(user);
              await syncMusicTasteWithCloud(user);
            })
            .catch((e: unknown) => {
              if (authCancelRef.current === token) {
                setAuthError(e instanceof Error ? e.message : String(e));
              }
            })
            .finally(() => {
              if (authCancelRef.current === token) {
                setFirebaseSigningIn(false);
              }
            });
        }}
        onCancelSignIn={() => {
          authCancelRef.current += 1;
          setFirebaseSigningIn(false);
          setAuthError("Sign-in cancelled.");
        }}
        onSignOut={() => {
          void signOutFirebase().then(() => {
            setLastTasteSyncAt(null);
            setStatusMessage("Signed out of SanjeVibe.");
          });
        }}
        onSyncNow={() => {
          if (firebaseUser) void syncMusicTasteWithCloud(firebaseUser);
        }}
      />
    </div>
  );
}
