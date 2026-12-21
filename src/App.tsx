import { CheckCircle2, ChevronDown, LogOut, Search, Shield, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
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
import {
  ISO_EQ_FREQUENCIES,
  isTauriRuntime,
  sanjeVibeApi,
  type DjDeckControls,
  type EngineerParams,
  type LocalAuthState,
  type MixerConfig,
  type PlaybackStateEvent,
  type PlaylistRecord,
  type Song,
  type StudioPreset,
  type TrackRecord,
} from "./lib/sanjevibe-api";

const INITIAL_MIXER: MixerConfig = {
  presetName: "Flat Reference",
  preampDb: 0,
  gainDb: 0,
  stereoWidth: 1,
  balance: 0,
  bands: ISO_EQ_FREQUENCIES.map((freqHz, idx) => ({
    freqHz,
    q: 1,
    gainDb: 0,
    filterType:
      idx === 0 ? "lowShelf" : idx === 9 ? "highShelf" : "peaking",
    enabled: true,
  })),
  audioMode: "standard",
  automixEnabled: true,
};

const INITIAL_ENGINEER: EngineerParams = {
  eqBands: Array(10).fill(0) as number[],
  eqQ: Array(10).fill(1) as number[],
  preampDb: 0,
  gainDb: 0,
  stereoWidth: 1,
  balance: 0,
  bassShelfDb: 0,
  vocalPresenceDb: 0,
  vocalHpfHz: 0,
  spatialAirDb: 0,
  tapeDrive: 0,
  compThresholdDb: -18,
  compRatio: 1,
  compAttackMs: 10,
  compReleaseMs: 120,
  limiterCeilingDb: -0.2,
  crossfadeSec: 8,
  bassSwapHz: 200,
  automixEnabled: true,
  mode: "standard",
};

const INITIAL_DJ: DjDeckControls = {
  manualActive: false,
  deckAGain: 1,
  deckBGain: 1,
  crossfade: 0,
  bassSwapHz: 200,
  bassSwapEnabled: true,
  tempoNudge: 0,
};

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
  activePresetId: null,
  hasPreviousNormalProfile: false,
  queue: [],
  queueIndex: 0,
  error: null,
};

export default function App() {
  const isVinylMode =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("mode") === "vinyl";

  const [playback, setPlayback] =
    useState<PlaybackStateEvent>(INITIAL_PLAYBACK);
  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [prevTab, setPrevTab] = useState<NavTab>("home");
  const [headerSearch, setHeaderSearch] = useState("");
  const [externalSearchQuery, setExternalSearchQuery] = useState("");
  const [externalSearchSeq, setExternalSearchSeq] = useState(0);
  const [selectedPlaylistId, setSelectedPlaylistId] = useState<number | null>(
    null
  );
  const [lyricsOpen, setLyricsOpen] = useState(false);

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
  const [authSigningIn, setAuthSigningIn] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [showAdvancedAuth, setShowAdvancedAuth] = useState(false);
  const [cookieDraft, setCookieDraft] = useState("");
  const [statusMessage, setStatusMessage] = useState<string | null>(null);

  const openEngineerMode = useCallback(() => {
    setSelectedPlaylistId(null);
    setActiveTab((cur) => {
      if (cur === "engineer") return prevTab;
      setPrevTab(cur);
      return "engineer";
    });
  }, [prevTab]);

  // Global keyboard shortcut: Cmd/Ctrl + Shift + E toggles Sound Engineer Studio
  useEffect(() => {
    if (isVinylMode) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        openEngineerMode();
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

  const refreshLibrary = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [tracks, dls, pls, pList, auth] = await Promise.all([
        sanjeVibeApi.listTracks(),
        sanjeVibeApi.listDownloads(),
        sanjeVibeApi.listPlaylists(),
        sanjeVibeApi.listMixerPresets(),
        sanjeVibeApi.getAuthState(),
      ]);
      setLibraryTracks(tracks);
      setDownloads(dls);
      setPlaylists(pls);
      if (pList.length > 0) setPresets(pList);
      setAuthState(auth);
      setCookieDraft(auth.cookie ?? "");
      await refreshAudioState();
    } catch {
      // Non-fatal during initial mount
    }
  }, [refreshAudioState]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let unlistenAuth: (() => void) | undefined;
    if (isTauriRuntime()) {
      void sanjeVibeApi.getPlaybackState().then(setPlayback).catch(() => {});
      void sanjeVibeApi.onPlaybackState(setPlayback).then((fn) => {
        unlisten = fn;
      });
      void sanjeVibeApi
        .onAuthUpdated((nextAuth) => {
          setAuthState(nextAuth);
          setAuthSigningIn(false);
          setAuthError(null);
          setAuthModalOpen(false);
          setStatusMessage("Connected Google account locally for personalized Home feed.");
          void refreshLibrary();
        })
        .then((fn) => {
          unlistenAuth = fn;
        });
      if (!isVinylMode) {
        void refreshLibrary();
      }
    }
    return () => {
      if (unlisten) unlisten();
      if (unlistenAuth) unlistenAuth();
    };
  }, [isVinylMode, refreshLibrary]);

  const likedIds = useMemo(
    () => new Set(libraryTracks.filter((t) => t.liked).map((t) => t.song.id)),
    [libraryTracks]
  );

  if (isVinylMode) {
    return <VinylDisplay playback={playback} />;
  }

  const selectedPlaylist =
    playlists.find((p) => p.id === selectedPlaylistId) ?? null;
  const playlistSongs: Song[] = selectedPlaylist
    ? selectedPlaylist.trackIds
        .map((id) => libraryTracks.find((t) => t.song.id === id)?.song)
        .filter((s): s is Song => Boolean(s))
    : [];

  const handleMixerChange = (cfg: MixerConfig) => {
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
      void sanjeVibeApi.setMixerConfig(cfg).then(setPlayback);
    }
  };

  const handleEngineerParamsChange = (next: EngineerParams) => {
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
      void sanjeVibeApi.setEngineerParams(next).then(setPlayback);
    }
  };

  const handleDjChange = (next: DjDeckControls) => {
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
        .then(setPlayback);
    }
  };

  const handleApplyStudioPreset = (id: string) => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .applyStudioPreset(id)
      .then(async (snap) => {
        setPlayback(snap);
        await refreshAudioState();
      })
      .catch((e: unknown) =>
        setStatusMessage(e instanceof Error ? e.message : String(e))
      );
  };

  const handleRevertToNormal = () => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .revertToNormalProfile()
      .then(async (snap) => {
        setPlayback(snap);
        await refreshAudioState();
        setStatusMessage("Restored your normal listening profile.");
      })
      .catch((e: unknown) =>
        setStatusMessage(e instanceof Error ? e.message : String(e))
      );
  };

  const handleExportBackup = () => {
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
  };

  const handleImportBackup = (json: string) => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi.importBackupJson(json).then((summary) => {
      setStatusMessage(
        `Imported ${summary.songsImported} songs, ${summary.playlistsImported} playlists, ${summary.presetsImported} presets.`
      );
      void refreshLibrary();
    });
  };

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

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[#07080B] text-[#F1F2F5]">
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <Sidebar
          activeTab={activeTab}
          onSelectTab={(tab) => {
            setSelectedPlaylistId(null);
            setActiveTab(tab);
          }}
          playlists={playlists}
          selectedPlaylistId={selectedPlaylistId}
          onSelectPlaylist={(id) => setSelectedPlaylistId(id)}
          onCreatePlaylist={(name) => {
            void sanjeVibeApi
              .createPlaylist(name, [])
              .then(() => refreshLibrary());
          }}
          onOpenExternalDisplay={() => {
            void sanjeVibeApi.openExternalDisplay().catch((e: unknown) => {
              setStatusMessage(e instanceof Error ? e.message : String(e));
            });
          }}
          onExportBackup={handleExportBackup}
          onImportBackup={handleImportBackup}
          authState={authState}
          onOpenAuthModal={() => setAuthModalOpen(true)}
          hasActivePreset={playback.activePresetId !== null}
        />

        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
          {/* Persistent 64px top header matching sanjevibe_desktop_home.html */}
          <header className="flex h-16 shrink-0 items-center justify-between gap-4 border-b border-[#272D38] bg-[#07080B] px-6 lg:px-8">
            <div className="flex min-w-0 items-baseline gap-4">
              <h1 className="font-display truncate text-xl font-semibold tracking-tight text-[#F1F2F5]">
                {headerTitle}
              </h1>
              <span className="hidden shrink-0 text-xs tabular-nums text-[#626B79] lg:inline">
                Rust DSP · 48 kHz / f64
              </span>
            </div>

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
                type="search"
                value={headerSearch}
                onChange={(e) => setHeaderSearch(e.target.value)}
                placeholder="Search songs, artists, albums..."
                className="w-full rounded-[5px] border border-[#272D38] bg-[#12151C] py-1.5 pr-3 pl-9 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
              />
            </form>
          </header>

          <main className="min-w-0 flex-1 overflow-y-auto px-6 py-6 lg:px-8">
          {!isTauriRuntime() && (
            <div className="mx-auto mb-5 max-w-[1200px] rounded-[8px] border border-[#272D38] bg-[#12151C] px-4 py-2.5 text-xs text-[#9299A6]">
              Browser preview active. Run{" "}
              <code className="text-[#269FD6]">npm run tauri dev</code> to attach
              the native Rust Core audio, SQLite, and InnerTube engine.
            </div>
          )}

          {statusMessage && (
            <div className="mx-auto mb-5 flex max-w-[1200px] items-center justify-between rounded-[8px] border border-[#272D38] bg-[#191E28] px-4 py-2 text-xs text-[#F1F2F5]">
              <span>{statusMessage}</span>
              <button
                type="button"
                onClick={() => setStatusMessage(null)}
                className="text-[#9299A6] hover:text-[#F1F2F5]"
              >
                Dismiss
              </button>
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
              trackCount={libraryTracks.length}
              downloadCount={downloads.length}
              playlistCount={playlists.length}
              onOpenAuthModal={() => setAuthModalOpen(true)}
              onExportBackup={handleExportBackup}
              onOpenEngineerMode={openEngineerMode}
              onOpenExternalDisplay={() => {
                void sanjeVibeApi.openExternalDisplay().catch((e: unknown) => {
                  setStatusMessage(e instanceof Error ? e.message : String(e));
                });
              }}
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
              playlistSongs={playlistSongs}
              playlistTitle={selectedPlaylist?.name ?? "Playlist"}
              onPlaySongs={(songs, index) => {
                if (songs.length === 1 && index === 0) {
                  void sanjeVibeApi.playSong(songs[0]).then(setPlayback);
                } else {
                  void sanjeVibeApi.playQueue(songs, index).then(setPlayback);
                }
              }}
              onToggleLike={(song) => {
                void sanjeVibeApi.toggleLike(song).then(() => refreshLibrary());
              }}
              onDownloadOffline={(song) => {
                setStatusMessage(
                  `Downloading "${song.title}" for offline playback...`
                );
                void sanjeVibeApi
                  .downloadOffline(song)
                  .then(() => {
                    setStatusMessage(`Saved "${song.title}" offline.`);
                    return refreshLibrary();
                  })
                  .catch((e: unknown) =>
                    setStatusMessage(e instanceof Error ? e.message : String(e))
                  );
              }}
              onDislike={(song) => {
                void sanjeVibeApi.setDisliked(song, true).then(() => {
                  setStatusMessage(`Hid "${song.title}" from recommendations.`);
                  return refreshLibrary();
                });
              }}
              onAddToPlaylistPrompt={(song) => {
                if (playlists.length === 0) {
                  const name = window.prompt(
                    "Create playlist for song:",
                    "Favorites"
                  );
                  if (name && name.trim()) {
                    void sanjeVibeApi
                      .createPlaylist(name.trim(), [song])
                      .then(() => refreshLibrary());
                  }
                  return;
                }
                const listText = playlists
                  .map((p) => `${p.id}: ${p.name}`)
                  .join("\n");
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
              }}
              onSelectPlaylist={(id) => setSelectedPlaylistId(id)}
              onCreatePlaylist={(name) => {
                void sanjeVibeApi
                  .createPlaylist(name, [])
                  .then(() => refreshLibrary());
              }}
              onDeletePlaylist={(id) => {
                void sanjeVibeApi.deletePlaylist(id).then(() => {
                  if (selectedPlaylistId === id) setSelectedPlaylistId(null);
                  return refreshLibrary();
                });
              }}
              onNavigateSearch={() => {
                setSelectedPlaylistId(null);
                setActiveTab("search");
              }}
              onNavigateAutoMix={() => {
                setSelectedPlaylistId(null);
                setActiveTab("automix");
              }}
            />
          )}
          </main>
        </div>

        {lyricsOpen && (
          <LyricsDrawer
            song={playback.track}
            positionSec={playback.positionSec}
            onSeek={(sec) => void sanjeVibeApi.seekTo(sec).then(setPlayback)}
            onClose={() => setLyricsOpen(false)}
          />
        )}
      </div>

      <PlayerBar
        playback={playback}
        isLiked={playback.track ? likedIds.has(playback.track.id) : false}
        lyricsOpen={lyricsOpen}
        queueOpen={activeTab === "queue" && selectedPlaylistId === null}
        onTogglePlay={() =>
          void sanjeVibeApi.togglePlayPause().then(setPlayback)
        }
        onNext={() => void sanjeVibeApi.nextTrack().then(setPlayback)}
        onPrevious={() => void sanjeVibeApi.previousTrack().then(setPlayback)}
        onSeek={(sec) => void sanjeVibeApi.seekTo(sec).then(setPlayback)}
        onVolumeChange={(vol) =>
          void sanjeVibeApi.setVolume(vol).then(setPlayback)
        }
        onToggleLike={() => {
          if (!playback.track) return;
          void sanjeVibeApi
            .toggleLike(playback.track)
            .then(() => refreshLibrary());
        }}
        onToggleLyrics={() => setLyricsOpen((v) => !v)}
        onToggleQueue={() => {
          setSelectedPlaylistId(null);
          setActiveTab((cur) => (cur === "queue" ? "search" : "queue"));
        }}
        onOpenExternalDisplay={() => {
          void sanjeVibeApi.openExternalDisplay().catch((e: unknown) => {
            setStatusMessage(e instanceof Error ? e.message : String(e));
          });
        }}
      />

      {authModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
          role="dialog"
          aria-modal="true"
          aria-labelledby="auth-dialog-title"
        >
          <div className="w-full max-w-md rounded-[12px] border border-[#272D38] bg-[#12151C] p-6 shadow-2xl">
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
                    Google Sign-In (Optional)
                  </h2>
                  <p className="text-xs text-[#9299A6]">
                    Personalize your YouTube Music Home feed
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  setAuthModalOpen(false);
                  setAuthError(null);
                  setAuthSigningIn(false);
                }}
                aria-label="Close sign-in dialog"
                className="rounded p-1 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {authState.cookie ? (
              <div className="mt-5 space-y-4">
                <div className="flex items-center gap-3 rounded-[8px] border border-[#22C55E]/30 bg-[#22C55E]/10 p-3.5">
                  <CheckCircle2 className="h-5 w-5 shrink-0 text-[#22C55E]" />
                  <div className="min-w-0">
                    <div className="text-sm font-medium text-[#F1F2F5]">
                      Connected as {authState.accountName ?? "Google Account"}
                    </div>
                    <div className="text-xs text-[#9299A6]">
                      Session saved only in local SQLite on this device.
                    </div>
                  </div>
                </div>
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      void sanjeVibeApi.clearAuthState().then(() => {
                        setCookieDraft("");
                        setAuthModalOpen(false);
                        setStatusMessage("Signed out of local Google session.");
                        return refreshLibrary();
                      });
                    }}
                    className="inline-flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-2 text-xs font-medium text-[#F1F2F5] hover:border-[#EF4444]/50 hover:text-[#FCA5A5]"
                  >
                    <LogOut className="h-3.5 w-3.5" />
                    Sign Out
                  </button>
                </div>
              </div>
            ) : (
              <div className="mt-5 space-y-4">
                <p className="text-xs leading-relaxed text-[#9299A6]">
                  SanjeVibe works fully without signing in. Sign in directly
                  through Google&apos;s official login window to sync your
                  personalized Home recommendations — no manual cookies to copy.
                </p>

                <button
                  type="button"
                  disabled={!isTauriRuntime()}
                  onClick={() => {
                    setAuthError(null);
                    setAuthSigningIn(true);
                    void sanjeVibeApi.openGoogleSignIn().catch((e: unknown) => {
                      setAuthSigningIn(false);
                      setAuthError(e instanceof Error ? e.message : String(e));
                    });
                  }}
                  className="flex w-full items-center justify-center gap-2.5 rounded-[6px] bg-[#F1F2F5] px-4 py-2.5 text-sm font-semibold text-[#07080B] transition-opacity hover:opacity-90 disabled:opacity-50"
                >
                  <svg viewBox="0 0 24 24" className="h-4 w-4 shrink-0" aria-hidden="true">
                    <path
                      fill="#4285F4"
                      d="M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92c-.26 1.37-1.04 2.53-2.21 3.31v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.09z"
                    />
                    <path
                      fill="#34A853"
                      d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"
                    />
                    <path
                      fill="#FBBC05"
                      d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z"
                    />
                    <path
                      fill="#EA4335"
                      d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z"
                    />
                  </svg>
                  {authSigningIn
                    ? "Waiting for Google sign-in..."
                    : "Continue with Google"}
                </button>

                {authSigningIn && (
                  <button
                    type="button"
                    onClick={() => {
                      setAuthError(null);
                      void sanjeVibeApi
                        .completeGoogleSignIn()
                        .then((next) => {
                          setAuthState(next);
                          setAuthSigningIn(false);
                          setAuthModalOpen(false);
                          return refreshLibrary();
                        })
                        .catch((e: unknown) =>
                          setAuthError(
                            e instanceof Error ? e.message : String(e)
                          )
                        );
                    }}
                    className="w-full rounded-[5px] border border-[#269FD6]/50 bg-[#202633] py-2 text-xs font-medium text-[#269FD6] hover:bg-[#269FD6]/10"
                  >
                    I&apos;ve signed in — Sync Session Now
                  </button>
                )}

                {authError && (
                  <div className="rounded-[6px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-xs text-[#FCA5A5]">
                    {authError}
                  </div>
                )}

                <div className="flex items-start gap-2 rounded-[6px] border border-[#272D38] bg-[#0C0E13] px-3 py-2.5 text-[11px] leading-relaxed text-[#9299A6]">
                  <Shield className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#22C55E]" />
                  <span>
                    Tokens are read directly from Google&apos;s login window and
                    stored exclusively in your local SQLite database.
                  </span>
                </div>

                <div className="border-t border-[#272D38] pt-3">
                  <button
                    type="button"
                    onClick={() => setShowAdvancedAuth((v) => !v)}
                    className="flex w-full items-center justify-between text-xs text-[#626B79] hover:text-[#9299A6]"
                  >
                    <span>Advanced (Manual session / Firebase note)</span>
                    <ChevronDown
                      className={`h-3.5 w-3.5 transition-transform ${
                        showAdvancedAuth ? "rotate-180" : ""
                      }`}
                    />
                  </button>
                  {showAdvancedAuth && (
                    <div className="mt-3 space-y-2.5">
                      <p className="text-[11px] leading-relaxed text-[#626B79]">
                        Note: Firebase Google OAuth only returns an app identity
                        token and cannot access YouTube Music&apos;s private
                        feed cookies. Use the button above for automatic login,
                        or paste a session header below:
                      </p>
                      <textarea
                        rows={3}
                        value={cookieDraft}
                        onChange={(e) => setCookieDraft(e.target.value)}
                        placeholder="SAPISID=...; __Secure-3PAPISID=...;"
                        className="w-full rounded-[6px] border border-[#272D38] bg-[#07080B] p-2 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
                      />
                      <div className="flex justify-end">
                        <button
                          type="button"
                          onClick={() => {
                            void sanjeVibeApi
                              .setAuthState({
                                cookie: cookieDraft.trim() || null,
                                visitorData: null,
                                dataSyncId: null,
                                accountName: cookieDraft.trim()
                                  ? "Google Account"
                                  : null,
                              })
                              .then(() => {
                                setAuthModalOpen(false);
                                return refreshLibrary();
                              });
                          }}
                          className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50"
                        >
                          Save Manually
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
