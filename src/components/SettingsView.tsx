import {
  CheckCircle2,
  Disc3,
  Download,
  Infinity as InfinityIcon,
  KeyRound,
  RotateCcw,
  Shield,
  Wrench,
} from "lucide-react";
import { memo, useEffect, useState } from "react";
import { useDownloadStore } from "../lib/downloads-store";
import type { FirebaseTasteUser } from "../lib/firebase";
import {
  sanjeVibeApi,
  type AuthDiagnostics,
  type AutoPlayDiagnostics,
  type AuthViewState,
  type RecommendationMode,
  type TastePreferences,
} from "../lib/sanjevibe-api";

interface SettingsViewProps {
  authState: AuthViewState;
  authDiagnostics: AuthDiagnostics | null;
  firebaseUser: FirebaseTasteUser | null;
  lastTasteSyncAt: string | null;
  autoplaySimilarSongs: boolean;
  trackCount: number;
  downloadCount: number;
  playlistCount: number;
  onToggleAutoplaySimilarSongs: (enabled: boolean) => void;
  onSaveBrandPageId: (pageId: string | null) => void;
  onOpenAuthModal: () => void;
  onExportBackup: () => void;
  onOpenEngineerMode: () => void;
  onOpenExternalDisplay: () => void;
  onResetAllSettings: () => void;
}

export const SettingsView = memo(function SettingsView({
  authState,
  authDiagnostics,
  firebaseUser,
  lastTasteSyncAt: _lastTasteSyncAt,
  autoplaySimilarSongs,
  trackCount,
  downloadCount,
  playlistCount,
  onToggleAutoplaySimilarSongs,
  onSaveBrandPageId,
  onOpenAuthModal,
  onExportBackup,
  onOpenEngineerMode,
  onOpenExternalDisplay,
  onResetAllSettings,
}: SettingsViewProps) {
  const downloadStore = useDownloadStore();
  const liveDownloadCount = downloadStore.records.length || downloadCount;
  const [confirmResetAll, setConfirmResetAll] = useState(false);
  const [pageIdDraft, setPageIdDraft] = useState(
    authDiagnostics?.pageId ?? authState.pageId ?? ""
  );
  const [tastePrefs, setTastePrefs] = useState<TastePreferences>({
    preferredLanguages: [],
    eraPreference: "modern",
    lockAutoplayLanguage: true,
    autoFollowSessionLanguage: true,
    homeRecommendationMode: "adaptiveTasteMix",
    radioRecommendationMode: "adaptiveTasteMix",
  });
  const [autoplayDiag, setAutoplayDiag] = useState<AutoPlayDiagnostics | null>(
    null
  );
  useEffect(() => {
    setPageIdDraft(authDiagnostics?.pageId ?? authState.pageId ?? "");
  }, [authDiagnostics?.pageId, authState.pageId]);
  useEffect(() => {
    void sanjeVibeApi
      .getTastePreferences()
      .then((prefs) => {
        if (prefs) setTastePrefs(prefs);
      })
      .catch(() => {});
    void sanjeVibeApi
      .getAutoplayDiagnostics()
      .then((diag) => {
        if (diag) setAutoplayDiag(diag);
      })
      .catch(() => {});
  }, []);
  const setRecMode = (mode: RecommendationMode) => {
    const next: TastePreferences = {
      ...tastePrefs,
      homeRecommendationMode: mode,
      radioRecommendationMode: mode,
    };
    setTastePrefs(next);
    void sanjeVibeApi.setTastePreferences(next).catch(() => {});
  };
  return (
    <div className="mx-auto max-w-[960px] space-y-6">
      <div className="flex items-center gap-4 border-b border-[#272D38] pb-5">
        <img
          src="/logo.png"
          alt="SanjeVibe logo"
          className="h-12 w-12 rounded-full object-cover ring-1 ring-[#272D38]"
        />
        <div>
          <h2 className="font-display text-base font-semibold text-[#F1F2F5]">
            SanjeVibe v{__APP_VERSION__}
          </h2>
          <p className="mt-0.5 text-sm text-[#9299A6]">
            Local-first Rust audio engine, privacy controls, and backup archives.
          </p>
        </div>
      </div>

      <section className="space-y-3">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
          Playback
        </h2>
        <div className="flex flex-wrap items-center justify-between gap-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
          <div className="flex min-w-0 flex-1 items-start gap-3">
            <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-[5px] bg-[#191E28] text-[#269FD6]">
              <InfinityIcon className="h-4 w-4" />
            </span>
            <div className="min-w-0">
              <h3 className="text-sm font-medium text-[#F1F2F5]">
                AutoPlay Similar Songs
              </h3>
              <p className="mt-0.5 text-xs leading-relaxed text-[#9299A6]">
                Automatically queue similar tracks and artists when your queue ends
              </p>
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={autoplaySimilarSongs}
            aria-label="AutoPlay Similar Songs"
            onClick={() => onToggleAutoplaySimilarSongs(!autoplaySimilarSongs)}
            className={`relative h-6 w-11 shrink-0 rounded-full border transition-colors ${
              autoplaySimilarSongs
                ? "border-[#269FD6] bg-[#269FD6]"
                : "border-[#272D38] bg-[#191E28]"
            }`}
          >
            <span
              className={`absolute top-0.5 h-4.5 w-4.5 rounded-full bg-[#F1F2F5] transition-transform ${
                autoplaySimilarSongs ? "left-5.5 bg-[#07080B]" : "left-0.5"
              }`}
            />
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
          <div className="min-w-0 flex-1">
            <h3 className="text-sm font-medium text-[#F1F2F5]">
              Recommendation Mode
            </h3>
            <p className="mt-0.5 text-xs leading-relaxed text-[#9299A6]">
              Adaptive Taste Mix weights recent listens on Home while keeping track radio focused; Exact YouTube Order uses YouTube&apos;s raw ordering.
            </p>
          </div>
          <div className="flex flex-wrap gap-1.5 rounded-[8px] border border-[#272D38] bg-[#0C0E13] p-1">
            {(
              [
                ["adaptiveTasteMix", "Adaptive Feed"],
                ["balancedMix", "Balanced Mix"],
                ["exactYoutubeOrder", "Exact YouTube Order"],
              ] as const
            ).map(([mode, label]) => {
              const active =
                (tastePrefs.homeRecommendationMode ?? "adaptiveTasteMix") ===
                mode;
              return (
                <button
                  key={mode}
                  type="button"
                  onClick={() => setRecMode(mode)}
                  className={`rounded-[6px] px-3 py-1.5 text-xs font-medium transition-colors ${
                    active
                      ? "bg-[#269FD6] text-[#07080B]"
                      : "text-[#9299A6] hover:text-[#F1F2F5]"
                  }`}
                >
                  {label}
                </button>
              );
            })}
          </div>
        </div>
      </section>

      <section className="space-y-3">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
          Workspace &amp; Engine
        </h2>
        <div className="space-y-2">
          <SettingCard
            icon={Wrench}
            title="Sound Engineer / DJ Tuner Mode"
            desc="Open the tucked-away mastering console (10-band Q EQ, compressor, limiter, dual-deck crossfader, bass swap, and Studio Presets). Shortcut: Cmd/Ctrl+Shift+E."
            actionLabel="Open Studio"
            onAction={onOpenEngineerMode}
          />
          <SettingCard
            icon={Disc3}
            title="External Display Vinyl Mode"
            desc="Launch the frameless fullscreen spinning vinyl window targeting an attached external monitor when available."
            actionLabel="Launch Vinyl"
            onAction={onOpenExternalDisplay}
          />
        </div>
      </section>

      <section className="space-y-3">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
          Privacy &amp; Data
        </h2>
        <div className="space-y-2">
          <SettingCard
            icon={KeyRound}
            title="YouTube Music Account Sync"
            desc={
              authDiagnostics?.isSignedIn && authDiagnostics.sessionValid
                ? `YT Music Connected as ${authDiagnostics.accountLabel ?? authState.accountName ?? "Account"} · ${authDiagnostics.historyCount} history, ${authDiagnostics.likedSongsCount} likes, ${authDiagnostics.likedPlaylistsCount} playlists pulled.`
                : firebaseUser
                ? `Preferences backup active for ${firebaseUser.email ?? "Gmail"} · YouTube Music not linked.`
                : "Not connected. Sign in with YouTube Music to sync likes, history, and personalized recommendations (stored strictly in OS Keychain)."
            }
            actionLabel={
              authDiagnostics?.isSignedIn && authDiagnostics.sessionValid
                ? "Manage"
                : "Connect"
            }
            onAction={onOpenAuthModal}
          />
          {authDiagnostics && (
            <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  {authDiagnostics.isSignedIn && authDiagnostics.sessionValid ? (
                    <CheckCircle2 className="h-4 w-4 text-[#22C55E]" />
                  ) : authDiagnostics.isSignedIn ? (
                    <Shield className="h-4 w-4 text-[#9299A6]" />
                  ) : (
                    <Shield className="h-4 w-4 text-[#626B79]" />
                  )}
                  <h3 className="text-xs font-semibold uppercase tracking-wider text-[#F1F2F5]">
                    YouTube Music Session Diagnostics
                  </h3>
                </div>
                {authDiagnostics.isSignedIn && !authDiagnostics.sessionValid && (
                  <button
                    type="button"
                    onClick={onOpenAuthModal}
                    className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-2.5 py-1 text-[11px] font-medium text-[#9299A6] hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
                  >
                    Manage Session
                  </button>
                )}
              </div>
              <dl className="mt-3 grid grid-cols-2 gap-x-4 gap-y-2 text-xs sm:grid-cols-4">
                <div>
                  <dt className="text-[#626B79]">Session</dt>
                  <dd className="mt-0.5 font-medium text-[#F1F2F5]">
                    {authDiagnostics.isSignedIn
                      ? authDiagnostics.sessionValid
                        ? "Valid"
                        : "Expired"
                      : "Guest"}
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">SAPISID Auth</dt>
                  <dd className="mt-0.5 font-medium tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.hasSapisid ? "Present" : "Missing"} ·{" "}
                    {authDiagnostics.cookieKeyNames.length} keys
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">Keychain</dt>
                  <dd className="mt-0.5 truncate font-medium text-[#F1F2F5]">
                    {authDiagnostics.keychainStatus}
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">Last Feed Sync</dt>
                  <dd className="mt-0.5 tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.lastSyncAt
                      ? new Date(authDiagnostics.lastSyncAt).toLocaleTimeString()
                      : "Never"}
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">History Pulled</dt>
                  <dd className="mt-0.5 font-medium tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.historyCount} tracks
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">Liked Songs</dt>
                  <dd className="mt-0.5 font-medium tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.likedSongsCount} tracks
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">Liked Playlists</dt>
                  <dd className="mt-0.5 font-medium tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.likedPlaylistsCount} items
                  </dd>
                </div>
                <div>
                  <dt className="text-[#626B79]">AuthUser Slot</dt>
                  <dd className="mt-0.5 font-medium tabular-nums text-[#F1F2F5]">
                    {authDiagnostics.authUser ?? "0"}
                  </dd>
                </div>
              </dl>
              {authDiagnostics.isSignedIn && (
                <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-[#272D38] pt-3">
                  <label
                    htmlFor="brand-page-id"
                    className="text-[11px] text-[#9299A6]"
                  >
                    Brand Account ID (optional 21-digit{" "}
                    <code className="text-[#269FD6]">onBehalfOfUser</code>):
                  </label>
                  <input
                    id="brand-page-id"
                    type="text"
                    value={pageIdDraft}
                    onChange={(e) => setPageIdDraft(e.target.value)}
                    placeholder="e.g. 112233445566778899001"
                    className="min-w-[180px] flex-1 rounded-[5px] border border-[#272D38] bg-[#07080B] px-2.5 py-1 text-[11px] tabular-nums text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
                  />
                  <button
                    type="button"
                    onClick={() => onSaveBrandPageId(pageIdDraft.trim() || null)}
                    className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-2.5 py-1 text-[11px] font-medium text-[#F1F2F5] hover:border-[#269FD6]/50"
                  >
                    Save ID
                  </button>
                </div>
              )}
              {authDiagnostics.cookieKeyNames.length > 0 && (
                <p className="mt-2.5 truncate text-[11px] text-[#626B79]">
                  Cookie keys (values hidden):{" "}
                  {authDiagnostics.cookieKeyNames.join(", ")}
                </p>
              )}
              {authDiagnostics.lastError && (
                <p className="mt-2 rounded-[6px] border border-[#EF4444]/40 bg-[#1A1014] px-2.5 py-1.5 text-[11px] text-[#FCA5A5]">
                  {authDiagnostics.lastError}
                </p>
              )}
              {autoplayDiag && autoplayDiag.finalCount > 0 && (
                <p className="mt-2 border-t border-[#272D38] pt-2 text-[11px] tabular-nums text-[#626B79]">
                  AutoPlay ({autoplayDiag.sourceLabel || "Mix"}): {autoplayDiag.finalCount} queued ·{" "}
                  {autoplayDiag.languageCoherencePct}% lang ·{" "}
                  {autoplayDiag.uniqueArtists ?? 0} artists ·{" "}
                  {autoplayDiag.crossoverCount ?? 0} crossover ·{" "}
                  {autoplayDiag.junkFiltered} junk ·{" "}
                  {autoplayDiag.excludedCount ?? 0} excluded ·{" "}
                  {autoplayDiag.deduped} deduped (RD {autoplayDiag.webRdCount ?? 0}, radio{" "}
                  {autoplayDiag.radioCount}, related{" "}
                  {autoplayDiag.relatedCount}, RDMM {autoplayDiag.rdmmCount ?? 0}, transitions{" "}
                  {autoplayDiag.transitionCount}) · {autoplayDiag.latencyMs ?? 0} ms · Synced RDMM: {authDiagnostics.rdmmCount ?? 0}
                </p>
              )}
            </div>
          )}
          <SettingCard
            icon={Download}
            title="Backup & Restore (JSON)"
            desc={`${trackCount} tracks, ${playlistCount} playlists, and ${liveDownloadCount} offline items indexed locally. Export a portable JSON archive compatible across platforms.`}
            actionLabel="Export JSON"
            onAction={onExportBackup}
          />
          <div className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
            <div className="flex items-start gap-3">
              <Shield className="mt-0.5 h-4 w-4 shrink-0 text-[#22C55E]" />
              <div>
                <h3 className="text-sm font-medium text-[#F1F2F5]">
                  Privacy-First Architecture
                </h3>
                <p className="mt-1 text-xs leading-relaxed text-[#9299A6]">
                  SanjeVibe communicates strictly with YouTube/InnerTube,
                  LyricsPlus/LRCLIB, Google search suggestions, and (only if you
                  sign in) Firebase Auth/Firestore to sync your own music taste.
                  We take <strong>only your song taste</strong> — zero Gmail,
                  Drive, or contact access, and zero analytics or ads.
                </p>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section className="space-y-3">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-[#626B79]">
          Reset
        </h2>
        <div className="flex flex-wrap items-center justify-between gap-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
          <div className="flex min-w-0 flex-1 items-start gap-3">
            <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-[5px] bg-[#191E28] text-[#FF3D87]">
              <RotateCcw className="h-4 w-4" />
            </span>
            <div className="min-w-0">
              <h3 className="text-sm font-medium text-[#F1F2F5]">
                Reset All App Settings
              </h3>
              <p className="mt-0.5 text-xs leading-relaxed text-[#9299A6]">
                Restore 10-band EQ, Audio Mode, AutoMix, Sound Engineer, DJ
                Deck, and master volume to factory defaults.{" "}
                <strong className="text-[#F1F2F5]">
                  Your music taste (likes, playlists, play/skip history,
                  dislikes, downloads) and account data are never changed.
                </strong>
              </p>
            </div>
          </div>
          {confirmResetAll ? (
            <div className="flex shrink-0 items-center gap-2">
              <button
                type="button"
                onClick={() => setConfirmResetAll(false)}
                className="rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#9299A6] hover:text-[#F1F2F5]"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  onResetAllSettings();
                  setConfirmResetAll(false);
                }}
                className="rounded-[5px] bg-[#FF3D87] px-3.5 py-1.5 text-xs font-semibold text-[#07080B] hover:opacity-90"
              >
                Confirm Reset
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setConfirmResetAll(true)}
              className="shrink-0 rounded-[5px] border border-[#FF3D87]/40 bg-[#FF3D87]/10 px-3.5 py-1.5 text-xs font-medium text-[#FF3D87] transition-colors hover:bg-[#FF3D87]/20"
            >
              Reset All Settings
            </button>
          )}
        </div>
      </section>
    </div>
  );
});

function SettingCard({
  icon: Icon,
  title,
  desc,
  actionLabel,
  onAction,
}: {
  icon: typeof Wrench;
  title: string;
  desc: string;
  actionLabel: string;
  onAction: () => void;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
      <div className="flex min-w-0 flex-1 items-start gap-3">
        <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-[5px] bg-[#191E28] text-[#269FD6]">
          <Icon className="h-4 w-4" />
        </span>
        <div className="min-w-0">
          <h3 className="text-sm font-medium text-[#F1F2F5]">{title}</h3>
          <p className="mt-0.5 text-xs leading-relaxed text-[#9299A6]">
            {desc}
          </p>
        </div>
      </div>
      <button
        type="button"
        onClick={onAction}
        className="shrink-0 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3.5 py-1.5 text-xs font-medium text-[#F1F2F5] transition-colors hover:border-[#269FD6]/50 hover:bg-[#202633]"
      >
        {actionLabel}
      </button>
    </div>
  );
}
