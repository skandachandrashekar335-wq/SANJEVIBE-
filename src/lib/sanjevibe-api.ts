import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getArtworkFallbackChain, upgradeArtworkUrl } from "./artwork";

export { getArtworkFallbackChain, upgradeArtworkUrl };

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

export interface AuthViewState {
  hasCookie: boolean;
  accountName: string | null;
  authUser?: string | null;
  pageId?: string | null;
}

export interface AuthDiagnostics {
  isSignedIn: boolean;
  sessionValid: boolean;
  cookieKeyNames: string[];
  hasSapisid: boolean;
  accountLabel: string | null;
  authUser?: string | null;
  pageId?: string | null;
  historyCount: number;
  likedSongsCount: number;
  likedPlaylistsCount: number;
  rdmmCount?: number;
  keychainStatus: string;
  lastSyncAt: string | null;
  lastError: string | null;
}

export interface ExploreSyncPayload {
  categories: PageRef[];
  sections: BrowseSection[];
  globalSections: BrowseSection[];
  hasPersonalization: boolean;
  epoch?: number;
  accountScope?: string;
}

export type RepeatMode = "off" | "all" | "one";

export interface AutoPlayDiagnostics {
  radioCount: number;
  webRdCount?: number;
  rdmmCount?: number;
  relatedCount: number;
  transitionCount: number;
  junkFiltered: number;
  deduped: number;
  excludedCount?: number;
  crossoverCount?: number;
  uniqueArtists?: number;
  latencyMs?: number;
  languageDistribution?: Record<string, number>;
  languageCoherencePct: number;
  finalCount: number;
  sourceLabel?: string;
}

export interface EqCurvePoint {
  freqHz: number;
  db: number;
}

export interface EqCurveExtras {
  vocalHpfHz?: number;
  bassShelfDb?: number;
  vocalPresenceDb?: number;
  spatialAirDb?: number;
}

export interface EqCurveSvg {
  linePath: string;
  fillPath: string;
  width: number;
  height: number;
  points: EqCurvePoint[];
}

export interface LibrarySummary {
  totalTracks: number;
  likedCount: number;
  downloadedCount: number;
  playlistCount: number;
  totalListenedLabel: string;
}

export type RefreshDecision =
  | "retryWithForcedRefresh"
  | "revokeSession"
  | "rethrowWithoutClearing";

export interface HomeSyncPayload {
  featured: FeaturedSelection;
  sections: BrowseSection[];
  exploreShelves?: BrowseSection[];
  topLanguages?: string[];
  diagnostics: AuthDiagnostics;
  epoch?: number;
  accountScope?: string;
}

export type SyncState =
  | { state: "signedOutGuest" }
  | { state: "signingIn" }
  | { state: "connectedSyncing" }
  | {
      state: "connectedSynced";
      lastSyncMs: number;
      likedCount: number;
      historyCount: number;
      playlistsCount: number;
      homeSections: number;
      accountLabel: string | null;
      authUser: string;
    }
  | { state: "needsReconnect"; reason: string };

export type DownloadStatus = "queued" | "downloading" | "completed" | "failed";

export interface DownloadRecord {
  song: Song;
  localPath: string;
  byteSize: number;
  codec: string;
  bitrateKbps: number;
  downloadedAt: string;
}

export interface DownloadProgressEvent {
  videoId: string;
  status: DownloadStatus;
  bytesDownloaded: number;
  totalBytes: number;
  error: string | null;
}

export interface ArtistWeight {
  name: string;
  score: number;
  playCount: number;
}

export type EraPreference = "modern" | "balanced" | "classic";

export type RecommendationMode =
  | "exactYoutubeOrder"
  | "balancedMix"
  | "adaptiveTasteMix";

export interface TastePreferences {
  preferredLanguages: string[];
  eraPreference: EraPreference;
  lockAutoplayLanguage: boolean;
  autoFollowSessionLanguage: boolean;
  homeRecommendationMode?: RecommendationMode;
  radioRecommendationMode?: RecommendationMode;
  explorationRatio?: number;
}

export interface TasteProfile {
  topArtists: ArtistWeight[];
  recentTracks: Song[];
  excludedTrackIds: string[];
  excludedArtistNames: string[];
  lastSyncedAt: string | null;
  sessionValid: boolean;
}

export type FeaturedSource =
  | "homePersonalized"
  | "tasteMix"
  | "regionalFallback";

export interface FeaturedSelection {
  badge: string;
  title: string;
  subtitle: string;
  thumbnail: string | null;
  source: FeaturedSource;
  pageRef: PageRef | null;
  seedSong: Song | null;
  tracks: Song[];
  sessionValid: boolean;
  lastSyncedAt: string | null;
}

export type PlaybackPhase =
  | "idle"
  | "resolving"
  | "connecting"
  | "buffering"
  | "playing"
  | "paused"
  | "seeking"
  | "transitioning"
  | "recovering"
  | "failed";

export interface PlaybackTelemetryEvent {
  generation: number;
  seq?: number;
  coreEpoch?: string;
  positionSec: number;
  durationSec: number;
  rmsAmplitude: number;
  beatPulse: number;
  isPlaying: boolean;
  isMixing: boolean;
  bufferRatio: number;
  phase: PlaybackPhase;
}

export interface LatencyTrace {
  generation: number;
  requestId: number;
  isCold: boolean;
  cacheHit: boolean;
  prefetchHit: boolean;
  progressive: boolean;
  coordAckMs: number;
  resolveMs: number;
  firstByteMs: number;
  initialBufferMs: number;
  decoderOpenMs: number;
  firstSampleMs: number;
  firstOutputCallbackMs?: number;
  stabilizedMs?: number;
  cancelRequestedMs?: number;
  cancelDispatchedMs?: number;
  cancelCompletedMs?: number;
  cancelCompleteMs?: number;
  failureReason?: string;
  decoderOpenRecorded?: boolean;
  firstSampleRecorded?: boolean;
  totalMs: number;
}

export interface LatencyPercentiles {
  count: number;
  p50Ms: number;
  p95Ms: number;
  p99Ms: number;
  maxMs: number;
}

export interface PerfSnapshot {
  networkRequests: number;
  cancelledRequests: number;
  cacheHits: number;
  cacheMisses: number;
  prefetchHits: number;
  prefetchMisses: number;
  prefetchWastedBytes: number;
  underruns: number;
  recoveryAttempts: number;
  failedLoads: number;
  startupToFirstSample: LatencyPercentiles;
  coldSwitch: LatencyPercentiles;
  cachedSwitch: LatencyPercentiles;
  prefetchedSwitch: LatencyPercentiles;
  coordAck: LatencyPercentiles;
  recentTraces: LatencyTrace[];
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
  repeatMode: RepeatMode;
  shuffleEnabled: boolean;
  autoplaySimilarSongs: boolean;
  activePresetId: string | null;
  hasPreviousNormalProfile: boolean;
  queue: Song[];
  queueIndex: number;
  manualQueue: Song[];
  autoplayFinding: boolean;
  mixTitle?: string | null;
  mixSubtitle?: string | null;
  mixSourceLabel?: string | null;
  phase?: PlaybackPhase;
  generation?: number;
  seq?: number;
  coreEpoch?: string;
  bufferRatio?: number;
  underruns?: number;
  error: string | null;
}

export const PLAYBACK_EVENT_NAME = "sanjevibe://playback-state";
export const AUTH_EVENT_NAME = "sanjevibe://auth-updated";
export const HOME_UPDATED_EVENT_NAME = "sanjevibe://home-updated";
export const TASTE_UPDATED_EVENT_NAME = "sanjevibe://taste-updated";
export const DOWNLOAD_PROGRESS_EVENT_NAME = "sanjevibe://download-progress";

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
  explorePersonalized: () => call<ExploreSyncPayload>("explore_personalized"),
  setAutoplaySimilarSongs: (enabled: boolean) =>
    call<PlaybackStateEvent>("set_autoplay_similar_songs", { enabled }),
  getAutoplaySimilarSongs: () => call<boolean>("get_autoplay_similar_songs"),
  getTastePreferences: () => call<TastePreferences>("get_taste_preferences"),
  setTastePreferences: (prefs: TastePreferences) =>
    call<void>("set_taste_preferences", { prefs }),
  resetTastePreferences: () =>
    call<TastePreferences>("reset_taste_preferences"),
  importTakeoutHistory: (rawJson: string) =>
    call<number>("import_takeout_history", { rawJson }),
  setRepeatMode: (mode: RepeatMode) =>
    call<PlaybackStateEvent>("set_repeat_mode", { mode }),
  toggleShuffle: () => call<PlaybackStateEvent>("toggle_shuffle"),
  setBrandAccountPageId: (pageId: string | null) =>
    call<AuthDiagnostics>("set_brand_account_page_id", { pageId }),

  browsePage: (kind: RefKind, id: string, params?: string) =>
    call<BrowsePage>("browse_page", { kind, id, params: params ?? null }),

  // Local-Only Google Auth (sanitized view model — raw cookies stay inside Rust/Keychain)
  getAuthState: () => call<AuthViewState>("get_auth_state"),
  clearAuthState: () => call<number>("clear_auth_state"),
  openGoogleSignIn: () => call<void>("open_google_signin"),
  completeGoogleSignIn: () => call<AuthViewState>("complete_google_signin"),
  desktopGoogleSignIn: () => call<string>("desktop_google_sign_in"),
  importYtmusicSession: (
    rawInput: string,
    accountLabel?: string,
    authUser?: string
  ) =>
    call<HomeSyncPayload>("import_ytmusic_session", {
      rawInput,
      accountLabel: accountLabel ?? null,
      authUser: authUser ?? null,
    }),

  // Lyrics
  fetchLyrics: (song: Song) => call<LyricLine[]>("fetch_lyrics", { song }),
  searchLyricsManual: (title: string, artist: string, duration = 0) =>
    call<LyricLine[]>("search_lyrics_manual", { title, artist, duration }),

  // Transport & Two-Deck Engine
  playSong: (song: Song) => call<PlaybackStateEvent>("play_song", { song }),
  playQueue: (songs: Song[], startIndex = 0) =>
    call<PlaybackStateEvent>("play_queue", { songs, startIndex }),
  playNext: (song: Song) => call<PlaybackStateEvent>("play_next", { song }),
  addToQueue: (song: Song) =>
    call<PlaybackStateEvent>("add_to_queue", { song }),
  clearManualQueue: () => call<PlaybackStateEvent>("clear_manual_queue"),
  removeManualQueueAt: (index: number) =>
    call<PlaybackStateEvent>("remove_manual_queue_at", { index }),
  moveManualQueue: (from: number, to: number) =>
    call<PlaybackStateEvent>("move_manual_queue", { from, to }),
  removeUpNextAt: (contextIndex: number) =>
    call<PlaybackStateEvent>("remove_up_next_at", { contextIndex }),
  togglePlayPause: () => call<PlaybackStateEvent>("toggle_play_pause"),
  setPlaying: (playing: boolean) => call<PlaybackStateEvent>("set_playing", { playing }),
  stopPlayback: () => call<PlaybackStateEvent>("stop_playback"),
  seekTo: (seconds: number) => call<PlaybackStateEvent>("seek_to", { seconds }),
  nextTrack: () => call<PlaybackStateEvent>("next_track"),
  previousTrack: () => call<PlaybackStateEvent>("previous_track"),
  setVolume: (volume: number) => call<PlaybackStateEvent>("set_volume", { volume }),
  getPlaybackState: () => call<PlaybackStateEvent>("get_playback_state"),
  getPerfSnapshot: () => call<PerfSnapshot>("get_perf_snapshot"),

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
  resetAllSettings: () => call<PlaybackStateEvent>("reset_all_settings"),

  // SQLite Library, Playlists, Offline Downloads & Backup
  toggleLike: (song: Song) => call<boolean>("toggle_like", { song }),
  setDisliked: (song: Song, disliked: boolean) =>
    call<void>("set_disliked", { song, disliked }),
  listLiked: () => call<TrackRecord[]>("list_liked"),
  listTracks: () => call<TrackRecord[]>("list_tracks"),
  listDownloads: () => call<TrackRecord[]>("list_downloads"),
  listOfflineDownloads: () => call<DownloadRecord[]>("list_offline_downloads"),
  getDownloadStatus: (videoId: string) =>
    call<DownloadRecord | null>("get_download_status", { videoId }),
  removeDownload: (videoId: string) =>
    call<void>("remove_download", { videoId }),
  downloadTrack: (song: Song) =>
    call<DownloadRecord>("download_track", { song }),
  downloadCollection: (songs: Song[]) =>
    call<DownloadRecord[]>("download_collection", { songs }),
  downloadOffline: (song: Song) => call<string>("download_offline", { song }),
  listPlaylists: () => call<PlaylistRecord[]>("list_playlists"),
  createPlaylist: (name: string, songs: Song[] = []) =>
    call<PlaylistRecord>("create_playlist", { name, songs }),
  addToPlaylist: (playlistId: number, song: Song) =>
    call<void>("add_to_playlist", { playlistId, song }),
  renamePlaylist: (id: number, newName: string) =>
    call<void>("rename_playlist", { id, newName }),
  removeFromPlaylist: (playlistId: number, videoId: string) =>
    call<void>("remove_from_playlist", { playlistId, videoId }),
  deletePlaylist: (id: number) => call<void>("delete_playlist", { id }),
  exportBackupJson: () => call<string>("export_backup_json"),
  importBackupJson: (json: string) =>
    call<ImportSummary>("import_backup_json", { json }),

  // External Display Mode ("Vinyl Disc Mode")
  openExternalDisplay: () => call<void>("open_external_display"),
  closeExternalDisplay: () => call<void>("close_external_display"),
  getMonitorCount: () => call<number>("get_monitor_count"),

  // Taste-Synced Featured Selection, Full Home Feed & Session Diagnostics
  syncTasteNow: () => call<FeaturedSelection>("sync_taste_now"),
  syncHomeTaste: () => call<HomeSyncPayload>("sync_home_taste"),
  getSyncStatus: () => call<SyncState>("get_sync_status"),
  getAutoplayDiagnostics: () => call<AutoPlayDiagnostics>("get_autoplay_diagnostics"),
  computeEqCurveSvg: (args: {
    eqBands: number[];
    eqQ?: number[];
    preampDb: number;
    extras?: EqCurveExtras;
    width: number;
    height: number;
    rangeDb: number;
    numPoints?: number;
    sampleRate?: number;
  }) => call<EqCurveSvg>("compute_eq_curve_svg", args),
  parseSpotifyCsv: (csvText: string) =>
    call<Array<{ title: string; artist: string; album?: string }>>("parse_spotify_csv", { csvText }),
  parseGithubReleases: (raw: unknown) =>
    call<Array<{ tag: string; name: string; publishedAt: string; url: string; highlights: string[]; assetCount: number }>>("parse_github_releases", { raw }),
  classifyAuthError: (args: {
    status?: number;
    code?: string;
    message?: string;
    alreadyRetried?: boolean;
  }) => call<RefreshDecision>("classify_auth_error", args),
  buildLibrarySummary: (tracks: TrackRecord[], playlists: PlaylistRecord[]) =>
    call<LibrarySummary>("build_library_summary", { tracks, playlists }),
  computeFeedCacheKey: (mode: string, accountScope: string | null, sessionValid: boolean) =>
    call<string>("compute_feed_cache_key", { mode, accountScope, sessionValid }),
  moreLikeThis: (song: Song) => call<void>("more_like_this", { song }),
  resetTasteProfile: () => call<void>("reset_taste_profile"),
  getAuthDiagnostics: () => call<AuthDiagnostics>("get_auth_diagnostics"),
  getFeaturedSelection: () =>
    call<FeaturedSelection>("get_featured_selection"),
  getTasteProfile: () => call<TasteProfile>("get_taste_profile"),
  checkYtmusicSession: () => call<boolean>("check_ytmusic_session"),
  excludeArtist: (artist: string) =>
    call<FeaturedSelection>("exclude_artist", { artist }),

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

  onPlaybackTelemetry: async (
    handler: (telemetry: PlaybackTelemetryEvent) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<PlaybackTelemetryEvent>("sanjevibe://playback-telemetry", (event) => {
      handler(event.payload);
    });
  },

  onAuthUpdated: async (
    handler: (auth: AuthViewState) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<AuthViewState>(AUTH_EVENT_NAME, (event) => {
      handler(event.payload);
    });
  },

  onHomeUpdated: async (
    handler: (payload: HomeSyncPayload) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<HomeSyncPayload>(HOME_UPDATED_EVENT_NAME, (event) => {
      handler(event.payload);
    });
  },

  onTasteUpdated: async (handler: () => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen(TASTE_UPDATED_EVENT_NAME, () => {
      handler();
    });
  },

  onDownloadProgress: async (
    handler: (progress: DownloadProgressEvent) => void
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return () => {};
    }
    return listen<DownloadProgressEvent>(
      DOWNLOAD_PROGRESS_EVENT_NAME,
      (event) => {
        handler(event.payload);
      }
    );
  },
};

export function songArtwork(song: Song | null, px = 320): string {
  if (!song) return "";
  return upgradeArtworkUrl(song.thumbnail, song.id, px);
}

export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const whole = Math.floor(seconds);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}
