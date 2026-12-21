import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface Song {
  id: string;
  title: string;
  artist: string;
  thumbnail: string | null;
  duration: number;
}

export type RefKind = "album" | "artist" | "playlist" | "category";

export interface PageRef {
  kind: RefKind;
  id: string;
  title: string;
  subtitle: string;
  thumbnail: string | null;
  params?: string | null;
  color?: number | null;
}

export type BrowseItem =
  | { type: "song"; song: Song }
  | { type: "page"; page: PageRef };

export interface BrowseSection {
  title: string;
  items: BrowseItem[];
}

export interface SearchFilterChip {
  title: string;
  params: string;
}

export interface SearchPage {
  top: BrowseItem | null;
  items: BrowseItem[];
  filters: SearchFilterChip[];
}

export type SearchFilter =
  | "all"
  | "songs"
  | "albums"
  | "artists"
  | "videos"
  | "playlists";

export interface BrowseHeader {
  title: string;
  subtitle: string;
  thumbnail: string | null;
}

export interface BrowsePage {
  header: BrowseHeader | null;
  sections: BrowseSection[];
}

export interface LyricWord {
  timeSec: number;
  durationSec: number;
  text: string;
}

export interface LyricLine {
  id: number;
  timeSec: number | null;
  durationSec: number | null;
  text: string;
  romanized: string | null;
  words: LyricWord[];
}

export type AudioMode =
  | "standard"
  | "vocalFocus"
  | "bassMode"
  | "nightMode"
  | "spatial"
  | "engineer";

export type EqBandFilterType = "peaking" | "lowShelf" | "highShelf";

export interface EqBandConfig {
  freqHz: number;
  q: number;
  gainDb: number;
  filterType: EqBandFilterType;
  enabled: boolean;
}

export interface MixerConfig {
  presetName: string;
  preampDb: number;
  gainDb: number;
  stereoWidth: number;
  balance: number;
  bands: EqBandConfig[];
  audioMode: AudioMode;
  automixEnabled: boolean;
}

export interface StudioPreset {
  id: string;
  name: string;
  description: string;
  isBuiltin: boolean;
  eqBands: number[];
  eqQ: number[];
  preampDb: number;
  gainDb: number;
  stereoWidth: number;
  balance: number;
  bassShelfDb: number;
  vocalPresenceDb: number;
  vocalHpfHz: number;
  spatialAirDb: number;
  tapeDrive: number;
  compThresholdDb: number;
  compRatio: number;
  compAttackMs: number;
  compReleaseMs: number;
  limiterCeilingDb: number;
  crossfadeSec: number;
  bassSwapHz: number;
  automixEnabled: boolean;
  mode: AudioMode;
}

export interface EngineerParams {
  eqBands: number[];
  eqQ: number[];
  preampDb: number;
  gainDb: number;
  stereoWidth: number;
  balance: number;
  bassShelfDb: number;
  vocalPresenceDb: number;
  vocalHpfHz: number;
  spatialAirDb: number;
  tapeDrive: number;
  compThresholdDb: number;
  compRatio: number;
  compAttackMs: number;
  compReleaseMs: number;
  limiterCeilingDb: number;
  crossfadeSec: number;
  bassSwapHz: number;
  automixEnabled: boolean;
  mode: AudioMode;
}

export interface DjDeckControls {
  manualActive: boolean;
  deckAGain: number;
  deckBGain: number;
  crossfade: number;
  bassSwapHz: number;
  bassSwapEnabled: boolean;
  tempoNudge: number;
}

export interface TrackRecord {
  song: Song;
  liked: boolean;
  likedAt: string | null;
  playCount: number;
  skipCount: number;
  lastPlayed: string | null;
  disliked: boolean;
  listenedSeconds: number;
  downloaded: boolean;
  localPath: string | null;
}

export interface PlaylistRecord {
  id: number;
  name: string;
  createdAt: string;
  trackIds: string[];
}

export interface ImportSummary {
  songsImported: number;
  playlistsImported: number;
  presetsImported: number;
  tracksToDownload: Song[];
}

export interface LocalAuthState {
  cookie: string | null;
  visitorData: string | null;
  dataSyncId: string | null;
  accountName: string | null;
}

export interface PlaybackStateEvent {
  track: Song | null;
  artworkUrl: string | null;
  isPlaying: boolean;
  isLoading: boolean;
  isMixing: boolean;
  positionSec: number;
  durationSec: number;
  bpm: number | null;
  beatConfidence: number;
  rmsAmplitude: number;
  beatPulse: number;
  volume: number;
  audioMode: AudioMode;
  automixEnabled: boolean;
  activePresetId: string | null;
  hasPreviousNormalProfile: boolean;
  queue: Song[];
  queueIndex: number;
  error: string | null;
}

export const PLAYBACK_EVENT_NAME = "sanjevibe://playback-state";
export const AUTH_EVENT_NAME = "sanjevibe://auth-updated";

export const ISO_EQ_FREQUENCIES = [
  31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000,
] as const;

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error(
      `Tauri runtime unavailable in browser preview (command: ${cmd})`
    );
  }
  return invoke<T>(cmd, args);
}

export const sanjeVibeApi = {
  // InnerTube Discovery & Browse
  search: (query: string, filter: SearchFilter = "all", customParams?: string) =>
    call<SearchPage>("search", {
      query,
      filter,
      customParams: customParams ?? null,
    }),

  searchSuggestions: (query: string) =>
    call<string[]>("search_suggestions", { query }),

  homeFeed: () => call<BrowseSection[]>("home_feed"),

  exploreFeed: () => call<BrowseSection[]>("explore_feed"),

  browsePage: (kind: RefKind, id: string, params?: string) =>
    call<BrowsePage>("browse_page", { kind, id, params: params ?? null }),

  // Local-Only Google Auth
  getAuthState: () => call<LocalAuthState>("get_auth_state"),
  setAuthState: (auth: LocalAuthState) => call<void>("set_auth_state", { auth }),
  clearAuthState: () => call<void>("clear_auth_state"),
  openGoogleSignIn: () => call<void>("open_google_signin"),
  completeGoogleSignIn: () => call<LocalAuthState>("complete_google_signin"),

  // Lyrics
  fetchLyrics: (song: Song) => call<LyricLine[]>("fetch_lyrics", { song }),
  searchLyricsManual: (title: string, artist: string, duration = 0) =>
    call<LyricLine[]>("search_lyrics_manual", { title, artist, duration }),

  // Transport & Two-Deck Engine
  playSong: (song: Song) => call<PlaybackStateEvent>("play_song", { song }),
  playQueue: (songs: Song[], startIndex = 0) =>
    call<PlaybackStateEvent>("play_queue", { songs, startIndex }),
  togglePlayPause: () => call<PlaybackStateEvent>("toggle_play_pause"),
  seekTo: (seconds: number) => call<PlaybackStateEvent>("seek_to", { seconds }),
  nextTrack: () => call<PlaybackStateEvent>("next_track"),
  previousTrack: () => call<PlaybackStateEvent>("previous_track"),
  setVolume: (volume: number) => call<PlaybackStateEvent>("set_volume", { volume }),
  getPlaybackState: () => call<PlaybackStateEvent>("get_playback_state"),

  // Real-Time DSP & Custom Mixer
  setAudioMode: (mode: AudioMode) =>
    call<PlaybackStateEvent>("set_audio_mode", { mode }),
  setMixerConfig: (config: MixerConfig) =>
    call<PlaybackStateEvent>("set_mixer_config", { config }),
  getMixerConfig: () => call<MixerConfig>("get_mixer_config"),
  listMixerPresets: () => call<MixerConfig[]>("list_mixer_presets"),
  saveMixerPreset: (config: MixerConfig) =>
    call<void>("save_mixer_preset", { config }),
  deleteMixerPreset: (name: string) =>
    call<void>("delete_mixer_preset", { name }),

  // Sound Engineer / DJ Tuner Mode & Studio Presets
  listStudioPresets: () => call<StudioPreset[]>("list_studio_presets"),
  applyStudioPreset: (id: string) =>
    call<PlaybackStateEvent>("apply_studio_preset", { id }),
  saveStudioPreset: (preset: StudioPreset) =>
    call<StudioPreset>("save_studio_preset", { preset }),
  deleteStudioPreset: (id: string) =>
    call<void>("delete_studio_preset", { id }),
  revertToNormalProfile: () =>
    call<PlaybackStateEvent>("revert_to_normal_profile"),
  setEngineerParams: (params: EngineerParams) =>
    call<PlaybackStateEvent>("set_engineer_params", { params }),
  getEngineerParams: () => call<EngineerParams>("get_engineer_params"),
  setDjDeckControls: (
    deckAGain: number,
    deckBGain: number,
    crossfade: number,
    bassSwapHz: number,
    tempoNudge: number,
    bassSwapEnabled?: boolean,
    manualActive?: boolean
  ) =>
    call<PlaybackStateEvent>("set_dj_deck_controls", {
      deckAGain,
      deckBGain,
      crossfade,
      bassSwapHz,
      tempoNudge,
      bassSwapEnabled: bassSwapEnabled ?? null,
      manualActive: manualActive ?? null,
    }),
  getDjDeckControls: () => call<DjDeckControls>("get_dj_deck_controls"),

  // SQLite Library, Playlists, Offline Downloads & Backup
  toggleLike: (song: Song) => call<boolean>("toggle_like", { song }),
  setDisliked: (song: Song, disliked: boolean) =>
    call<void>("set_disliked", { song, disliked }),
  listLiked: () => call<TrackRecord[]>("list_liked"),
  listTracks: () => call<TrackRecord[]>("list_tracks"),
  listDownloads: () => call<TrackRecord[]>("list_downloads"),
  downloadOffline: (song: Song) => call<string>("download_offline", { song }),
  listPlaylists: () => call<PlaylistRecord[]>("list_playlists"),
  createPlaylist: (name: string, songs: Song[] = []) =>
    call<PlaylistRecord>("create_playlist", { name, songs }),
  addToPlaylist: (playlistId: number, song: Song) =>
    call<void>("add_to_playlist", { playlistId, song }),
  deletePlaylist: (id: number) => call<void>("delete_playlist", { id }),
  exportBackupJson: () => call<string>("export_backup_json"),
  importBackupJson: (json: string) =>
    call<ImportSummary>("import_backup_json", { json }),

  // External Display Mode ("Vinyl Disc Mode")
  openExternalDisplay: () => call<void>("open_external_display"),
  closeExternalDisplay: () => call<void>("close_external_display"),
  getMonitorCount: () => call<number>("get_monitor_count"),

  // Real-time event listener
  onPlaybackState: async (
    handler: (state: PlaybackStateEvent) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<PlaybackStateEvent>(PLAYBACK_EVENT_NAME, (event) => {
      handler(event.payload);
    });
  },

  onAuthUpdated: async (
    handler: (auth: LocalAuthState) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<LocalAuthState>(AUTH_EVENT_NAME, (event) => {
      handler(event.payload);
    });
  },
};

export function songArtwork(song: Song | null, px = 320): string {
  if (!song) return "";
  if (song.thumbnail) {
    if (
      song.thumbnail.includes("lh3.googleusercontent.com") ||
      song.thumbnail.includes("yt3.ggpht.com")
    ) {
      const idx = song.thumbnail.lastIndexOf("=");
      if (idx > 0) {
        return `${song.thumbnail.slice(0, idx)}=w${px}-h${px}-l90-rj`;
      }
    }
    return song.thumbnail;
  }
  return `https://i.ytimg.com/vi/${song.id}/hqdefault.jpg`;
}

export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const whole = Math.floor(seconds);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}
