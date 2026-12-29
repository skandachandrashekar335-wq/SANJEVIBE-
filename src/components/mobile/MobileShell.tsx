// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  Disc3,
  Heart,
  Home,
  Library,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  Search,
  SlidersHorizontal,
  User,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArtworkImage } from "../ArtworkImage";
import { WhatsNewPopover } from "../WhatsNewPopover";
import { deriveTransportUiState } from "../../lib/playback-change";
import { usePlaybackTelemetry } from "../../lib/playback-store";
import type { PlaybackStateEvent } from "../../lib/sanjevibe-api";
import { MobileHome, MobileExplore } from "./MobileHome";
import { MobileSearch } from "./MobileSearch";
import {
  MobileLibrary,
  MobileLikedSongs,
  MobilePlaylists,
} from "./MobileLibrary";
import { MobilePageDetail, MobilePlaylistDetail } from "./MobileDetailViews";
import {
  MobileNowPlaying,
  MobileQueueSheet,
  MobileVinylSheet,
} from "./MobileNowPlaying";
import { MobileTools } from "./MobileTools";
import {
  MobileAudioModes,
  MobileAutomix,
  MobileCustomMixer,
  MobileEngineerStudio,
} from "./MobileAudioViews";
import {
  MobileAbout,
  MobileAppearance,
  MobileAudioPlayback,
  MobileDownloadsStorage,
  MobilePerformance,
  MobilePrivacy,
} from "./MobileSettingsSubviews";
import type {
  MobileAppearancePrefs,
  MobileRoute,
  MobileShellProps,
  MobileTab,
} from "./types";

const APPEARANCE_KEY = "sanjevibe.mobile.appearance.v1";
const TAP_DEDUP_MS = 150;

function loadAppearance(): MobileAppearancePrefs {
  try {
    const raw = localStorage.getItem(APPEARANCE_KEY);
    if (!raw) return { theme: "obsidian", compactDensity: false, reducedMotion: false };
    const p = JSON.parse(raw) as Partial<MobileAppearancePrefs>;
    return {
      theme: p.theme ?? "obsidian",
      compactDensity: Boolean(p.compactDensity),
      reducedMotion: Boolean(p.reducedMotion),
    };
  } catch {
    return { theme: "obsidian", compactDensity: false, reducedMotion: false };
  }
}

function MiniPlayer({
  playback,
  isLiked,
  onOpenNowPlaying,
  onToggleLike,
  onTogglePlay,
  onRetryPlayback,
}: {
  playback: PlaybackStateEvent;
  isLiked: boolean;
  onOpenNowPlaying: () => void;
  onToggleLike: () => void;
  onTogglePlay: () => void;
  onRetryPlayback: () => void;
}) {
  const telemetry = usePlaybackTelemetry();
  const ui = deriveTransportUiState(playback, telemetry);
  const track = playback.track;
  const lastTapRef = useRef(0);
  if (!track) return null;

  const pct =
    ui.durationSec > 0
      ? Math.min(100, Math.max(0, (ui.positionSec / ui.durationSec) * 100))
      : 0;

  const handlePrimaryTap = () => {
    const now = performance.now();
    if (now - lastTapRef.current < TAP_DEDUP_MS) return;
    lastTapRef.current = now;
    if (ui.isFailed) {
      onRetryPlayback();
    } else {
      onTogglePlay();
    }
  };

  return (
    <div className="fixed inset-x-2.5 bottom-[calc(64px+env(safe-area-inset-bottom,0px)+6px)] z-40 h-16 overflow-hidden rounded-[14px] border border-white/[0.1] bg-[#161E29]/98 shadow-xl">
      <div className="flex h-full items-center gap-3 px-2.5">
        <button
          type="button"
          onClick={onOpenNowPlaying}
          className="flex min-w-0 flex-1 items-center gap-3 text-left"
        >
          <ArtworkImage
            src={playback.artworkUrl ?? track.thumbnail}
            videoId={track.id}
            alt={track.title}
            className="h-11 w-11 shrink-0 rounded-[8px] object-cover"
          />
          <div className="min-w-0 flex-1">
            <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
              {track.title}
            </p>
            <p className="truncate text-[12px] text-[#94A3B8]">
              {ui.statusLabel ? (
                <span className={ui.isFailed ? "text-[#FCA5A5]" : "text-[#3B82F6]"}>
                  {ui.statusLabel}
                </span>
              ) : (
                track.artist
              )}
            </p>
          </div>
        </button>
        <button
          type="button"
          aria-label={isLiked ? "Unlike" : "Like"}
          onClick={onToggleLike}
          className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-full ${
            isLiked ? "text-[#3B82F6]" : "text-[#94A3B8]"
          }`}
        >
          <Heart className={`h-5 w-5 ${isLiked ? "fill-current" : ""}`} />
        </button>
        <button
          type="button"
          aria-label={
            ui.isFailed
              ? "Retry playback"
              : ui.isBusy
              ? ui.statusLabel ?? "Loading"
              : ui.displayPlaying
              ? "Pause"
              : "Play"
          }
          onClick={handlePrimaryTap}
          className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-full ${
            ui.isFailed
              ? "bg-[#EF4444] text-[#F4F6F9]"
              : "bg-[#F4F6F9] text-[#0B0F14]"
          }`}
        >
          {ui.isFailed ? (
            <RotateCcw className="h-5 w-5" />
          ) : ui.isBusy ? (
            <Loader2 className="h-5 w-5 animate-spin" />
          ) : ui.displayPlaying ? (
            <Pause className="h-5 w-5 fill-current" />
          ) : (
            <Play className="ml-0.5 h-5 w-5 fill-current" />
          )}
        </button>
      </div>
      <div className="absolute inset-x-0 bottom-0 h-[2px] bg-white/[0.08]">
        <div
          className="h-full bg-[#3B82F6] transition-[width] duration-150"
          style={{ width: `${pct}%` }}
        />
      </div>
    </div>
  );
}

export function MobileShell(props: MobileShellProps) {
  const [tab, setTab] = useState<MobileTab>("home");
  const [routeStack, setRouteStack] = useState<MobileRoute[]>([{ kind: "home" }]);
  const [nowPlayingOpen, setNowPlayingOpen] = useState(false);
  const [queueOpen, setQueueOpen] = useState(false);
  const [vinylOpen, setVinylOpen] = useState(false);
  const [keyboardOpen, setKeyboardOpen] = useState(false);
  const [appearance, setAppearance] = useState<MobileAppearancePrefs>(loadAppearance);
  const [dismissedErrorKey, setDismissedErrorKey] = useState<string | null>(null);

  const errorKey = props.playback.error
    ? `${props.playback.generation ?? 0}:${props.playback.track?.id ?? ""}:${props.playback.error}`
    : null;
  const errorDismissed = errorKey !== null && dismissedErrorKey === errorKey;

  const handleDismissPlaybackError = useCallback(() => {
    if (errorKey) setDismissedErrorKey(errorKey);
  }, [errorKey]);

  const handleRetryPlayback = useCallback(() => {
    const track = props.playback.track;
    if (!track) return;
    setDismissedErrorKey(null);
    if (props.playback.queue.length > 0) {
      props.onPlaySong(track, props.playback.queue, props.playback.queueIndex);
    } else {
      props.onPlaySong(track, [track], 0);
    }
  }, [props.playback.track, props.playback.queue, props.playback.queueIndex, props.onPlaySong]);

  // Wire Android hardware/gesture back button to close overlays or pop routeStack.
  const backStateRef = useRef({
    vinylOpen,
    queueOpen,
    nowPlayingOpen,
    routeLength: routeStack.length,
  });
  backStateRef.current = {
    vinylOpen,
    queueOpen,
    nowPlayingOpen,
    routeLength: routeStack.length,
  };
  useEffect(() => {
    const win = window as unknown as { __SANJEVIBE_ON_BACK__?: () => boolean };
    win.__SANJEVIBE_ON_BACK__ = () => {
      const s = backStateRef.current;
      if (s.vinylOpen) {
        setVinylOpen(false);
        return true;
      }
      if (s.queueOpen) {
        setQueueOpen(false);
        return true;
      }
      if (s.nowPlayingOpen) {
        setNowPlayingOpen(false);
        return true;
      }
      if (s.routeLength > 1) {
        setRouteStack((prev) => (prev.length > 1 ? prev.slice(0, -1) : prev));
        return true;
      }
      return false;
    };
    return () => {
      delete win.__SANJEVIBE_ON_BACK__;
    };
  }, []);

  const currentRoute = routeStack[routeStack.length - 1] ?? { kind: "home" };

  const pushRoute = (route: MobileRoute) => {
    setRouteStack((prev) => [...prev, route]);
  };

  const popRoute = () => {
    setRouteStack((prev) => (prev.length > 1 ? prev.slice(0, -1) : prev));
  };

  const switchTab = (next: MobileTab) => {
    setTab(next);
    const root: MobileRoute =
      next === "home"
        ? { kind: "home" }
        : next === "search"
          ? { kind: "search" }
          : next === "library"
            ? { kind: "library" }
            : { kind: "tools" };
    setRouteStack([root]);
  };

  // Detect soft keyboard via visualViewport so bottom dock doesn't cover inputs
  useEffect(() => {
    const vv = window.visualViewport;
    if (!vv) return;
    const onResize = () => {
      setKeyboardOpen(window.innerHeight - vv.height > 150);
    };
    vv.addEventListener("resize", onResize);
    return () => vv.removeEventListener("resize", onResize);
  }, []);

  const updateAppearance = (next: MobileAppearancePrefs) => {
    setAppearance(next);
    try {
      localStorage.setItem(APPEARANCE_KEY, JSON.stringify(next));
    } catch {
      // ignore storage errors
    }
  };

  const isCurrentLiked = useMemo(() => {
    const id = props.playback.track?.id;
    if (!id) return false;
    return props.tracks.some((t) => t.song.id === id && t.liked);
  }, [props.playback.track?.id, props.tracks]);

  const ytMusicConnected = Boolean(props.authDiagnostics?.sessionValid);
  const firebaseConnected = Boolean(props.firebaseUser);
  const hasAnyAccount = ytMusicConnected || firebaseConnected;

  const userInitials = useMemo(() => {
    if (!hasAnyAccount) return null;
    const label =
      props.firebaseUser?.displayName ||
      props.authDiagnostics?.accountLabel ||
      props.firebaseUser?.email ||
      "";
    const chars = label
      .split(/[\s@._-]+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((s) => s[0]?.toUpperCase() ?? "")
      .join("");
    return chars || "YT";
  }, [hasAnyAccount, props.firebaseUser, props.authDiagnostics?.accountLabel]);

  const showMiniPlayer = Boolean(props.playback.track) && !keyboardOpen;

  return (
    <div
      className={`sv-mobile-root flex min-h-[100dvh] w-full flex-col overflow-x-hidden ${
        appearance.theme === "ocean"
          ? "sv-theme-ocean"
          : appearance.theme === "warm"
            ? "sv-theme-warm"
            : appearance.theme === "nocturne"
              ? "sv-theme-nocturne"
              : ""
      } ${appearance.compactDensity ? "sv-density-compact" : ""} ${
        appearance.reducedMotion ? "sv-reduced-motion" : ""
      }`}
    >
      {/* Sticky Translucent Top Header — single env(safe-area-inset-top) handles Android 15 edge-to-edge without doubling on Android 14 */}
      <header className="sticky top-0 z-30 flex items-center justify-between border-b border-white/[0.06] bg-[#0B0F14]/98 px-4 pb-2.5 pt-[calc(10px+env(safe-area-inset-top,0px))]">
        <button
          type="button"
          onClick={() => switchTab("home")}
          className="flex min-h-[40px] items-center gap-2.5 text-left"
        >
          <span className="flex h-8 w-8 items-center justify-center rounded-[8px] bg-[#3B82F6]/15 text-[#3B82F6]">
            <Disc3 className="h-5 w-5" />
          </span>
          <span className="text-[19px] font-bold tracking-tight text-[#F4F6F9]">
            SanjeVibe
          </span>
        </button>

        <div className="flex items-center gap-1">
          <WhatsNewPopover currentVersion={__APP_VERSION__} />
          <button
            type="button"
            aria-label={
              ytMusicConnected
                ? "YouTube Music connected — Account & Settings"
                : firebaseConnected
                  ? "Preferences backed up · YouTube Music not connected"
                  : "Connect YouTube Music"
            }
            onClick={props.onOpenAuthModal}
            className="relative flex h-10 w-10 items-center justify-center rounded-full"
          >
            {hasAnyAccount && userInitials ? (
              <>
                <span
                  className={`flex h-8 w-8 items-center justify-center rounded-full border text-[12px] font-semibold text-[#F4F6F9] ${
                    ytMusicConnected
                      ? "border-[#22C55E]/40 bg-[#15242B]"
                      : "border-white/[0.16] bg-[#161E29]"
                  }`}
                >
                  {userInitials}
                </span>
                {ytMusicConnected && (
                  <span className="absolute bottom-1 right-1 h-2.5 w-2.5 rounded-full border-2 border-[#0B0F14] bg-[#22C55E]" />
                )}
              </>
            ) : (
              <span className="flex h-8 w-8 items-center justify-center rounded-full border border-white/[0.12] bg-[#161E29] text-[#94A3B8]">
                <User className="h-4 w-4" />
              </span>
            )}
          </button>
        </div>
      </header>

      {/* Main Scrollable Area */}
      <main
        className={`min-w-0 flex-1 overflow-y-auto ${
          keyboardOpen
            ? "pb-6"
            : showMiniPlayer
              ? "pb-[calc(148px+env(safe-area-inset-bottom,0px))]"
              : "pb-[calc(80px+env(safe-area-inset-bottom,0px))]"
        }`}
      >
        {props.playback.error && !errorDismissed && (
          <div className="mx-4 mt-3 flex items-center gap-2 rounded-[10px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-[12px] text-[#FCA5A5]">
            <span className="min-w-0 flex-1">
              Playback error: {props.playback.error}
            </span>
            {props.playback.track && (
              <button
                type="button"
                onClick={handleRetryPlayback}
                className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[#EF4444]/20 px-2.5 py-1 text-[11px] font-semibold text-[#FECACA]"
              >
                <RotateCcw className="h-3 w-3" />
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
        {props.statusMessage && (
          <button
            type="button"
            onClick={props.onClearStatus}
            className="mx-4 mt-3 block w-[calc(100%-2rem)] rounded-[10px] border border-[#3B82F6]/30 bg-[#131922] px-3 py-2 text-left text-[12px] text-[#F4F6F9]"
          >
            {props.statusMessage}
          </button>
        )}

        {currentRoute.kind === "home" && (
          <MobileHome
            tracks={props.tracks}
            playlists={props.playlists}
            featuredSelection={props.featuredSelection}
            tasteProfile={props.tasteProfile}
            homeSections={props.homeSections}
            homeLoading={props.homeLoading}
            onRefreshHomeTaste={props.onRefreshHomeTaste}
            onPlaySong={props.onPlaySong}
            onOpenPage={(page) => pushRoute({ kind: "page", page })}
            onOpenPlaylist={(playlistId, title) =>
              pushRoute({ kind: "playlist", playlistId, title })
            }
            onNavigate={(target) => {
              if (target === "explore") pushRoute({ kind: "explore" });
              else if (target === "liked") pushRoute({ kind: "liked" });
              else if (target === "playlists") pushRoute({ kind: "playlists" });
              else pushRoute({ kind: "downloads-storage" });
            }}
          />
        )}

        {currentRoute.kind === "explore" && (
          <MobileExplore
            key={props.feedRevision}
            feedRevision={props.feedRevision}
            sessionValid={Boolean(props.authDiagnostics?.sessionValid)}
            onBack={popRoute}
            onPlaySong={props.onPlaySong}
            onOpenPage={(page) => pushRoute({ kind: "page", page })}
          />
        )}

        {currentRoute.kind === "search" && (
          <MobileSearch
            initialQuery={currentRoute.initialQuery}
            onPlaySong={props.onPlaySong}
            onPlayNext={props.onPlayNext}
            onAddToQueue={props.onAddToQueue}
            onOpenPage={(page) => pushRoute({ kind: "page", page })}
          />
        )}

        {currentRoute.kind === "library" && (
          <MobileLibrary
            tracks={props.tracks}
            playlists={props.playlists}
            onOpenLiked={() => pushRoute({ kind: "liked" })}
            onOpenPlaylists={() => pushRoute({ kind: "playlists" })}
            onOpenDownloads={() => pushRoute({ kind: "downloads-storage" })}
            onOpenPlaylist={(playlistId, title) =>
              pushRoute({ kind: "playlist", playlistId, title })
            }
            onCreatePlaylist={props.onCreatePlaylist}
            onPlaySong={props.onPlaySong}
          />
        )}

        {currentRoute.kind === "liked" && (
          <MobileLikedSongs
            tracks={props.tracks}
            onBack={popRoute}
            onPlaySong={props.onPlaySong}
            onToggleLike={props.onToggleLike}
          />
        )}

        {currentRoute.kind === "playlists" && (
          <MobilePlaylists
            playlists={props.playlists}
            onBack={popRoute}
            onOpenPlaylist={(playlistId, title) =>
              pushRoute({ kind: "playlist", playlistId, title })
            }
            onCreatePlaylist={props.onCreatePlaylist}
            onDeletePlaylist={props.onDeletePlaylist}
          />
        )}

        {currentRoute.kind === "playlist" && (
          <MobilePlaylistDetail
            playlistId={currentRoute.playlistId}
            playlists={props.playlists}
            tracks={props.tracks}
            onBack={popRoute}
            onPlaySong={props.onPlaySong}
            onAddToQueue={props.onAddToQueue}
            onRefreshLibrary={props.onRefreshLibrary}
          />
        )}

        {currentRoute.kind === "page" && (
          <MobilePageDetail
            pageRef={currentRoute.page}
            onBack={popRoute}
            onPlaySong={props.onPlaySong}
            onAddToQueue={props.onAddToQueue}
            onOpenPage={(page) => pushRoute({ kind: "page", page })}
          />
        )}

        {currentRoute.kind === "tools" && (
          <MobileTools
            mixerConfig={props.mixerConfig}
            tasteProfile={props.tasteProfile}
            authDiagnostics={props.authDiagnostics}
            firebaseUser={props.firebaseUser}
            onNavigate={(r) => pushRoute(r)}
            onOpenAuthModal={props.onOpenAuthModal}
            onOpenCsvImport={props.onOpenCsvImport}
            onResetAllSettings={props.onResetAllSettings}
          />
        )}

        {currentRoute.kind === "audio-modes" && (
          <MobileAudioModes
            mixerConfig={props.mixerConfig}
            onChangeMixer={props.onChangeMixer}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "custom-mixer" && (
          <MobileCustomMixer
            mixerConfig={props.mixerConfig}
            studioPresets={props.studioPresets}
            activePresetId={props.playback.activePresetId}
            onChangeMixer={props.onChangeMixer}
            onApplyStudioPreset={props.onApplyStudioPreset}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "automix" && (
          <MobileAutomix
            mixerConfig={props.mixerConfig}
            djControls={props.djControls}
            playback={props.playback}
            onChangeMixer={props.onChangeMixer}
            onChangeDj={props.onChangeDj}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "engineer" && (
          <MobileEngineerStudio
            params={props.engineerParams}
            studioPresets={props.studioPresets}
            activePresetId={props.playback.activePresetId}
            hasPreviousNormalProfile={props.playback.hasPreviousNormalProfile}
            onChangeParams={props.onChangeEngineer}
            onApplyStudioPreset={props.onApplyStudioPreset}
            onRevertToNormal={props.onRevertToNormal}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "audio-playback" && (
          <MobileAudioPlayback
            playback={props.playback}
            mixerConfig={props.mixerConfig}
            onVolumeChange={props.onVolumeChange}
            onToggleAutoplay={props.onToggleAutoplaySimilar}
            onChangeMixer={props.onChangeMixer}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "appearance" && (
          <MobileAppearance
            prefs={appearance}
            onChangePrefs={updateAppearance}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "downloads-storage" && (
          <MobileDownloadsStorage onBack={popRoute} />
        )}

        {currentRoute.kind === "performance" && (
          <MobilePerformance onBack={popRoute} />
        )}

        {currentRoute.kind === "privacy" && (
          <MobilePrivacy
            authDiagnostics={props.authDiagnostics}
            onOpenAuthModal={props.onOpenAuthModal}
            onExportBackup={props.onExportBackup}
            onImportBackup={props.onImportBackup}
            onBack={popRoute}
          />
        )}

        {currentRoute.kind === "about" && <MobileAbout onBack={popRoute} />}
      </main>

      {/* Floating 64px Mini-Player */}
      {showMiniPlayer && props.playback.track && (
        <MiniPlayer
          playback={props.playback}
          isLiked={isCurrentLiked}
          onOpenNowPlaying={() => setNowPlayingOpen(true)}
          onToggleLike={() =>
            props.playback.track && props.onToggleLike(props.playback.track)
          }
          onTogglePlay={props.onTogglePlay}
          onRetryPlayback={handleRetryPlayback}
        />
      )}

      {/* 4-Tab Bottom Navigation Bar */}
      {!keyboardOpen && (
        <nav
          aria-label="Primary navigation"
          className="fixed inset-x-0 bottom-0 z-30 border-t border-white/[0.06] bg-[#0B0F14]/98 pb-[env(safe-area-inset-bottom,0px)]"
        >
          <div className="grid h-16 grid-cols-4">
            {(
              [
                { id: "home", label: "Home", icon: Home },
                { id: "search", label: "Search", icon: Search },
                { id: "library", label: "Library", icon: Library },
                { id: "tools", label: "Tools", icon: SlidersHorizontal },
              ] as const
            ).map(({ id, label, icon: Icon }) => {
              const active = tab === id;
              return (
                <button
                  key={id}
                  type="button"
                  onClick={() => switchTab(id)}
                  className={`flex min-h-[44px] flex-col items-center justify-center gap-1 transition-colors ${
                    active ? "text-[#3B82F6]" : "text-[#94A3B8]"
                  }`}
                >
                  <Icon className="h-5 w-5" />
                  <span className="text-[11px] font-medium">{label}</span>
                </button>
              );
            })}
          </div>
        </nav>
      )}

      {/* Fullscreen Overlays */}
      {nowPlayingOpen && (
        <MobileNowPlaying
          playback={props.playback}
          isLiked={isCurrentLiked}
          errorDismissed={errorDismissed}
          onNotify={props.onNotify}
          onClose={() => setNowPlayingOpen(false)}
          onTogglePlay={props.onTogglePlay}
          onRetryPlayback={handleRetryPlayback}
          onDismissPlaybackError={handleDismissPlaybackError}
          onNext={props.onNext}
          onPrevious={props.onPrevious}
          onSeek={props.onSeek}
          onToggleLike={props.onToggleLike}
          onToggleShuffle={props.onToggleShuffle}
          onCycleRepeat={props.onCycleRepeat}
          onOpenQueue={() => setQueueOpen(true)}
          onOpenVinyl={() => setVinylOpen(true)}
          onOpenMixer={() => {
            setNowPlayingOpen(false);
            setTab("tools");
            setRouteStack([{ kind: "tools" }, { kind: "custom-mixer" }]);
          }}
        />
      )}

      {queueOpen && (
        <MobileQueueSheet
          playback={props.playback}
          onClose={() => setQueueOpen(false)}
          onToggleAutoplay={props.onToggleAutoplaySimilar}
          onClearManualQueue={props.onClearManualQueue}
          onRemoveManualQueueAt={props.onRemoveManualQueueAt}
          onMoveManualQueue={props.onMoveManualQueue}
          onRemoveUpNextAt={props.onRemoveUpNextAt}
          onPlayQueueIndex={props.onPlayQueueIndex}
        />
      )}

      {vinylOpen && (
        <MobileVinylSheet
          playback={props.playback}
          onClose={() => setVinylOpen(false)}
          onTogglePlay={props.onTogglePlay}
        />
      )}
    </div>
  );
}
