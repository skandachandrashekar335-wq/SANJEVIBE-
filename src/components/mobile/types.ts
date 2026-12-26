// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import type {
  AuthDiagnostics,
  BrowseSection,
  DjDeckControls,
  EngineerParams,
  FeaturedSelection,
  LocalAuthState,
  MixerConfig,
  PageRef,
  PlaybackStateEvent,
  PlaylistRecord,
  RepeatMode,
  Song,
  StudioPreset,
  TasteProfile,
  TrackRecord,
} from "../../lib/sanjevibe-api";
import type { FirebaseTasteUser } from "../../lib/firebase";

export type MobileTab = "home" | "search" | "library" | "tools";

export type MobileRoute =
  | { kind: "home" }
  | { kind: "explore" }
  | { kind: "search"; initialQuery?: string }
  | { kind: "library" }
  | { kind: "liked" }
  | { kind: "playlists" }
  | { kind: "playlist"; playlistId: number; title?: string }
  | { kind: "page"; page: PageRef }
  | { kind: "tools" }
  | { kind: "audio-modes" }
  | { kind: "custom-mixer" }
  | { kind: "automix" }
  | { kind: "engineer" }
  | { kind: "audio-playback" }
  | { kind: "appearance" }
  | { kind: "downloads-storage" }
  | { kind: "performance" }
  | { kind: "privacy" }
  | { kind: "about" };

export type MobileThemePreset = "obsidian" | "ocean" | "warm" | "nocturne";

export interface MobileAppearancePrefs {
  theme: MobileThemePreset;
  compactDensity: boolean;
  reducedMotion: boolean;
}

export interface MobileShellProps {
  playback: PlaybackStateEvent;
  tracks: TrackRecord[];
  playlists: PlaylistRecord[];
  featuredSelection: FeaturedSelection | null;
  tasteProfile: TasteProfile | null;
  feedRevision: string;
  homeSections: BrowseSection[];
  homeLoading: boolean;
  onRefreshHomeTaste: () => void;
  mixerConfig: MixerConfig;
  engineerParams: EngineerParams;
  djControls: DjDeckControls;
  studioPresets: StudioPreset[];
  authState: LocalAuthState | null;
  authDiagnostics: AuthDiagnostics | null;
  firebaseUser: FirebaseTasteUser | null;
  statusMessage: string | null;
  onClearStatus: () => void;
  onNotify?: (message: string) => void;
  onPlaySong: (song: Song, queue?: Song[], index?: number) => void;
  onTogglePlay: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onSeek: (sec: number) => void;
  onVolumeChange: (vol: number) => void;
  onToggleLike: (song: Song) => void;
  onToggleShuffle: () => void;
  onCycleRepeat: () => void;
  onSetRepeatMode: (mode: RepeatMode) => void;
  onToggleAutoplaySimilar: () => void;
  onPlayNext: (song: Song) => void;
  onAddToQueue: (song: Song) => void;
  onClearManualQueue: () => void;
  onRemoveManualQueueAt: (index: number) => void;
  onMoveManualQueue: (from: number, to: number) => void;
  onRemoveUpNextAt: (index: number) => void;
  onPlayQueueIndex: (index: number) => void;
  onCreatePlaylist: (name: string) => void;
  onDeletePlaylist: (id: number) => void;
  onRefreshLibrary: () => void;
  onChangeMixer: (cfg: MixerConfig) => void;
  onChangeEngineer: (params: EngineerParams) => void;
  onChangeDj: (dj: DjDeckControls) => void;
  onApplyStudioPreset: (id: string) => void;
  onSaveStudioPreset: (preset: StudioPreset) => void;
  onDeleteStudioPreset: (id: string) => void;
  onRevertToNormal: () => void;
  onOpenAuthModal: () => void;
  onOpenCsvImport: () => void;
  onExportBackup: () => void;
  onImportBackup: (file: File) => void;
  onResetAllSettings: () => void;
}

export function formatTime(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const whole = Math.floor(sec);
  const m = Math.floor(whole / 60);
  const s = whole % 60;
  return `${m}:${s < 10 ? "0" : ""}${s}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 MB";
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function trackRecordToSong(t: TrackRecord): Song {
  return t.song;
}
