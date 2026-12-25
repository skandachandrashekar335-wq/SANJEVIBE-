// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  Activity,
  AudioWaveform,
  ChevronRight,
  Disc3,
  FileSpreadsheet,
  HardDriveDownload,
  Info,
  Palette,
  RefreshCw,
  ShieldCheck,
  Sliders,
  Sparkles,
  UserCheck,
  Volume2,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useDownloadStore } from "../../lib/downloads-store";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type AuthDiagnostics,
  type EraPreference,
  type MixerConfig,
  type TastePreferences,
  type TasteProfile,
} from "../../lib/sanjevibe-api";
import type { FirebaseTasteUser } from "../../lib/firebase";
import { formatBytes, type MobileRoute } from "./types";

const LANG_OPTIONS = ["tamil", "english", "hindi", "telugu", "kannada", "malayalam"];
const DEFAULT_TASTE_PREFS: TastePreferences = {
  preferredLanguages: [],
  eraPreference: "modern",
  lockAutoplayLanguage: true,
  autoFollowSessionLanguage: true,
  homeRecommendationMode: "adaptiveTasteMix",
  radioRecommendationMode: "exactYoutubeOrder",
};

interface MobileToolsProps {
  mixerConfig: MixerConfig;
  tasteProfile: TasteProfile | null;
  authDiagnostics: AuthDiagnostics | null;
  firebaseUser: FirebaseTasteUser | null;
  onNavigate: (route: MobileRoute) => void;
  onOpenAuthModal: () => void;
  onOpenCsvImport: () => void;
  onResetAllSettings: () => void;
}

export function MobileTools({
  mixerConfig,
  tasteProfile,
  authDiagnostics,
  firebaseUser,
  onNavigate,
  onOpenAuthModal,
  onOpenCsvImport,
  onResetAllSettings,
}: MobileToolsProps) {
  const { records: downloadRecords } = useDownloadStore();

  const completedDownloads = useMemo(
    () => Object.values(downloadRecords),
    [downloadRecords]
  );
  const totalBytes = useMemo(
    () => completedDownloads.reduce((acc, d) => acc + (d.byteSize || 0), 0),
    [completedDownloads]
  );

  const ytSynced = Boolean(authDiagnostics?.sessionValid);
  const [tastePrefs, setTastePrefs] = useState<TastePreferences>(DEFAULT_TASTE_PREFS);
  const [takeoutStatus, setTakeoutStatus] = useState<string | null>(null);
  const takeoutRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void sanjeVibeApi
      .getTastePreferences()
      .then(setTastePrefs)
      .catch(() => {});
  }, []);

  const updateTastePrefs = (next: TastePreferences) => {
    setTastePrefs(next);
    try {
      localStorage.setItem("sanjevibe.tastePrefsUpdatedAt.v1", new Date().toISOString());
    } catch {
      // ignore storage errors
    }
    if (!isTauriRuntime()) return;
    void sanjeVibeApi.setTastePreferences(next).catch(() => {});
  };

  return (
    <div className="space-y-4 px-4 pb-6 pt-3">
      <h2 className="text-[22px] font-bold tracking-tight text-[#F4F6F9]">
        Tools & Settings
      </h2>

      {/* Account / Taste Sync Card */}
      <button
        type="button"
        onClick={onOpenAuthModal}
        className="flex w-full items-center justify-between gap-3 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3.5 text-left active:bg-[#161E29]"
      >
        <div className="flex min-w-0 items-center gap-3">
          <span
            className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-full ${
              ytSynced || firebaseUser
                ? "bg-[#22C55E]/15 text-[#22C55E]"
                : "bg-[#3B82F6]/15 text-[#3B82F6]"
            }`}
          >
            <UserCheck className="h-5 w-5" />
          </span>
          <div className="min-w-0">
            <p className="truncate text-[14px] font-semibold text-[#F4F6F9]">
              {ytSynced
                ? "YT Music Synced"
                : firebaseUser
                  ? firebaseUser.displayName || firebaseUser.email
                  : "Sign In · Taste Sync"}
            </p>
            <p className="truncate text-[12px] text-[#94A3B8]">
              {ytSynced
                ? authDiagnostics?.accountLabel || "Active session"
                : "Guest Mode · Optional account sync"}
            </p>
          </div>
        </div>
        <ChevronRight className="h-4 w-4 shrink-0 text-[#8896AA]" />
      </button>

      {/* Equalizer & Audio Card */}
      <section className="space-y-2 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3.5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <Sliders className="h-4 w-4 text-[#3B82F6]" />
            <div>
              <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
                Equalizer & Audio
              </h3>
              <p className="text-[11px] tabular-nums text-[#8896AA]">
                10-band DSP · Mode: {mixerConfig.audioMode}
              </p>
            </div>
          </div>
          <span className="rounded-full bg-[#3B82F6]/15 px-2.5 py-0.5 text-[11px] font-semibold text-[#3B82F6]">
            Active
          </span>
        </div>

        <div className="grid grid-cols-2 gap-2 pt-2">
          <button
            type="button"
            onClick={() => onNavigate({ kind: "audio-modes" })}
            className="flex min-h-[42px] items-center justify-between rounded-[10px] bg-[#161E29] px-3 text-[13px] font-medium text-[#F4F6F9]"
          >
            <span className="flex items-center gap-2">
              <Sparkles className="h-3.5 w-3.5 text-[#3B82F6]" />
              Audio Modes
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-[#8896AA]" />
          </button>
          <button
            type="button"
            onClick={() => onNavigate({ kind: "custom-mixer" })}
            className="flex min-h-[42px] items-center justify-between rounded-[10px] bg-[#161E29] px-3 text-[13px] font-medium text-[#F4F6F9]"
          >
            <span className="flex items-center gap-2">
              <Sliders className="h-3.5 w-3.5 text-[#3B82F6]" />
              Mixer
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-[#8896AA]" />
          </button>
          <button
            type="button"
            onClick={() => onNavigate({ kind: "automix" })}
            className="flex min-h-[42px] items-center justify-between rounded-[10px] bg-[#161E29] px-3 text-[13px] font-medium text-[#F4F6F9]"
          >
            <span className="flex items-center gap-2">
              <Disc3 className="h-3.5 w-3.5 text-[#3B82F6]" />
              AutoMix
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-[#8896AA]" />
          </button>
          <button
            type="button"
            onClick={() => onNavigate({ kind: "engineer" })}
            className="flex min-h-[42px] items-center justify-between rounded-[10px] bg-[#161E29] px-3 text-[13px] font-medium text-[#F4F6F9]"
          >
            <span className="flex items-center gap-2">
              <AudioWaveform className="h-3.5 w-3.5 text-[#3B82F6]" />
              Studio
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-[#8896AA]" />
          </button>
        </div>
      </section>

      {/* Smart Mix & Taste Controls */}
      <section className="space-y-3 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3.5">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
              Smart Mix & Taste
            </h3>
            <p className="text-[11px] text-[#8896AA]">
              Controls AutoPlay language lock, era, & history
            </p>
          </div>
          <button
            type="button"
            onClick={() => {
              updateTastePrefs(DEFAULT_TASTE_PREFS);
              if (isTauriRuntime()) {
                void sanjeVibeApi.resetTastePreferences().catch(() => {});
              }
            }}
            className="text-[11px] font-medium text-[#3B82F6]"
          >
            Reset
          </button>
        </div>

        {/* Preferred Languages */}
        <div>
          <p className="mb-1.5 text-[11px] font-medium text-[#94A3B8]">
            Preferred Languages
          </p>
          <div className="flex flex-wrap gap-1.5">
            {LANG_OPTIONS.map((lang) => {
              const selected = tastePrefs.preferredLanguages.includes(lang);
              return (
                <button
                  key={lang}
                  type="button"
                  onClick={() => {
                    const nextLangs = selected
                      ? tastePrefs.preferredLanguages.filter((l) => l !== lang)
                      : [...tastePrefs.preferredLanguages, lang];
                    updateTastePrefs({
                      ...tastePrefs,
                      preferredLanguages: nextLangs,
                    });
                  }}
                  className={`min-h-[32px] rounded-full px-3 text-[12px] capitalize ${
                    selected
                      ? "bg-[#3B82F6] font-semibold text-white"
                      : "bg-[#161E29] text-[#94A3B8]"
                  }`}
                >
                  {lang}
                </button>
              );
            })}
          </div>
        </div>

        {/* Era Preference */}
        <div>
          <p className="mb-1.5 text-[11px] font-medium text-[#94A3B8]">
            Era Preference
          </p>
          <div className="grid grid-cols-3 gap-1.5">
            {(
              [
                ["modern", "Modern"],
                ["balanced", "Balanced"],
                ["classic", "Retro"],
              ] as Array<[EraPreference, string]>
            ).map(([era, label]) => (
              <button
                key={era}
                type="button"
                onClick={() =>
                  updateTastePrefs({ ...tastePrefs, eraPreference: era })
                }
                className={`min-h-[34px] rounded-[8px] text-[12px] font-medium ${
                  tastePrefs.eraPreference === era
                    ? "bg-[#3B82F6] text-white"
                    : "bg-[#161E29] text-[#94A3B8]"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        {/* Lock AutoPlay Language toggle */}
        <button
          type="button"
          onClick={() =>
            updateTastePrefs({
              ...tastePrefs,
              lockAutoplayLanguage: !tastePrefs.lockAutoplayLanguage,
            })
          }
          className="flex w-full items-center justify-between rounded-[10px] bg-[#161E29] px-3 py-2.5 text-left"
        >
          <div className="min-w-0 pr-2">
            <p className="text-[13px] font-medium text-[#F4F6F9]">
              Lock AutoPlay to current language
            </p>
            <p className="text-[11px] text-[#8896AA]">
              Prevents Tamil sessions jumping to Hindi
            </p>
          </div>
          <span
            className={`h-6 w-11 shrink-0 rounded-full p-0.5 ${
              tastePrefs.lockAutoplayLanguage ? "bg-[#3B82F6]" : "bg-[#202633]"
            }`}
          >
            <span
              className={`block h-5 w-5 rounded-full bg-white transition-transform ${
                tastePrefs.lockAutoplayLanguage
                  ? "translate-x-5"
                  : "translate-x-0"
              }`}
            />
          </span>
        </button>

        {/* Recommendation Mode (Home & Track Radio) */}
        <div className="space-y-2 rounded-[10px] bg-[#161E29] px-3 py-2.5">
          <div>
            <p className="text-[13px] font-medium text-[#F4F6F9]">
              Recommendation Mode
            </p>
            <p className="text-[11px] text-[#8896AA]">
              Home blends recency-weighted taste; Radio defaults to YouTube order
            </p>
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            {(
              [
                ["adaptiveTasteMix", "Adaptive Feed"],
                ["balancedMix", "Balanced Mix"],
                ["exactYoutubeOrder", "Exact YT"],
              ] as const
            ).map(([mode, label]) => {
              const active =
                (tastePrefs.homeRecommendationMode ?? "adaptiveTasteMix") ===
                mode;
              return (
                <button
                  key={mode}
                  type="button"
                  onClick={() =>
                    updateTastePrefs({
                      ...tastePrefs,
                      homeRecommendationMode: mode,
                      radioRecommendationMode: mode,
                    })
                  }
                  className={`min-h-[34px] rounded-[8px] px-1.5 text-[10px] font-semibold transition-colors ${
                    active
                      ? "bg-[#3B82F6] text-white"
                      : "bg-[#10151D] text-[#94A3B8] hover:text-[#F4F6F9]"
                  }`}
                >
                  {label}
                </button>
              );
            })}
          </div>
          <button
            type="button"
            onClick={() => {
              if (
                window.confirm(
                  "Reset behavioral taste profile? Your YouTube Music login, playlists, and likes will stay intact."
                )
              ) {
                void sanjeVibeApi.resetTasteProfile().catch(() => {});
              }
            }}
            className="mt-1 min-h-[34px] w-full rounded-[8px] border border-white/[0.08] bg-[#10151D] text-[11px] font-medium text-[#94A3B8] hover:text-[#F4F6F9]"
          >
            Reset Taste Profile
          </button>
        </div>

        {/* Google Takeout watch-history.json importer */}
        <button
          type="button"
          onClick={() => takeoutRef.current?.click()}
          className="flex min-h-[40px] w-full items-center justify-center gap-2 rounded-[10px] border border-white/[0.08] bg-[#161E29] text-[12px] font-medium text-[#F4F6F9]"
        >
          <FileSpreadsheet className="h-3.5 w-3.5 text-[#3B82F6]" />
          Import Google Takeout watch-history.json
        </button>
        <input
          ref={takeoutRef}
          type="file"
          accept="application/json,.json"
          className="hidden"
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (!f || !isTauriRuntime()) return;
            void f.text().then(async (raw) => {
              try {
                const count = await sanjeVibeApi.importTakeoutHistory(raw);
                setTakeoutStatus(`Imported ${count} tracks from Takeout history.`);
              } catch (err: unknown) {
                setTakeoutStatus(err instanceof Error ? err.message : String(err));
              }
            });
          }}
        />
        {takeoutStatus && (
          <p className="text-[11px] text-[#94A3B8]">{takeoutStatus}</p>
        )}
      </section>

      {/* Listening Activity (real taste data) */}
      <section className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-3.5">
        <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
          Listening Activity
        </h3>
        <div className="mt-3 grid grid-cols-3 gap-2 text-center">
          <div className="rounded-[8px] bg-[#161E29] p-2.5">
            <p className="text-[18px] font-bold tabular-nums text-[#F4F6F9]">
              {tasteProfile?.recentTracks.length ?? 0}
            </p>
            <p className="text-[11px] text-[#94A3B8]">Recent Plays</p>
          </div>
          <div className="rounded-[8px] bg-[#161E29] p-2.5">
            <p className="text-[18px] font-bold tabular-nums text-[#F4F6F9]">
              {tasteProfile?.topArtists.length ?? 0}
            </p>
            <p className="text-[11px] text-[#94A3B8]">Top Artists</p>
          </div>
          <div className="rounded-[8px] bg-[#161E29] p-2.5">
            <p className="text-[18px] font-bold tabular-nums text-[#F4F6F9]">
              {completedDownloads.length}
            </p>
            <p className="text-[11px] text-[#94A3B8]">Offline</p>
          </div>
        </div>
      </section>

      {/* Offline Downloads Card */}
      <button
        type="button"
        onClick={() => onNavigate({ kind: "downloads-storage" })}
        className="flex w-full items-center justify-between gap-3 rounded-[12px] border border-white/[0.06] bg-[#131922] p-3.5 text-left active:bg-[#161E29]"
      >
        <div className="flex items-center gap-3">
          <HardDriveDownload className="h-5 w-5 text-[#22C55E]" />
          <div>
            <p className="text-[14px] font-semibold text-[#F4F6F9]">
              Downloads & Storage
            </p>
            <p className="text-[12px] tabular-nums text-[#94A3B8]">
              {completedDownloads.length} tracks · {formatBytes(totalBytes)}
            </p>
          </div>
        </div>
        <ChevronRight className="h-4 w-4 text-[#8896AA]" />
      </button>

      {/* Preferences & About */}
      <section className="overflow-hidden rounded-[12px] border border-white/[0.06] bg-[#131922]">
        {[
          { icon: Volume2, label: "Audio & Playback", route: { kind: "audio-playback" } as MobileRoute },
          { icon: Palette, label: "Appearance", route: { kind: "appearance" } as MobileRoute },
          { icon: Activity, label: "Performance & Cache", route: { kind: "performance" } as MobileRoute },
          { icon: ShieldCheck, label: "Privacy & Backup", route: { kind: "privacy" } as MobileRoute },
          { icon: Info, label: "About SanjeVibe", route: { kind: "about" } as MobileRoute },
        ].map(({ icon: Icon, label, route }) => (
          <button
            key={label}
            type="button"
            onClick={() => onNavigate(route)}
            className="flex min-h-[48px] w-full items-center justify-between border-b border-white/[0.04] px-4 text-left text-[14px] text-[#F4F6F9] last:border-b-0 active:bg-[#161E29]"
          >
            <span className="flex items-center gap-3">
              <Icon className="h-4 w-4 text-[#94A3B8]" />
              {label}
            </span>
            <ChevronRight className="h-4 w-4 text-[#8896AA]" />
          </button>
        ))}

        <button
          type="button"
          onClick={onOpenCsvImport}
          className="flex min-h-[48px] w-full items-center justify-between border-t border-white/[0.04] px-4 text-left text-[14px] text-[#F4F6F9] active:bg-[#161E29]"
        >
          <span className="flex items-center gap-3">
            <FileSpreadsheet className="h-4 w-4 text-[#94A3B8]" />
            Import CSV Playlist
          </span>
          <ChevronRight className="h-4 w-4 text-[#8896AA]" />
        </button>

        <button
          type="button"
          onClick={onResetAllSettings}
          className="flex min-h-[48px] w-full items-center justify-between border-t border-white/[0.04] px-4 text-left text-[14px] text-[#94A3B8] active:bg-[#161E29]"
        >
          <span className="flex items-center gap-3">
            <RefreshCw className="h-4 w-4" />
            Reset All Audio Settings
          </span>
          <ChevronRight className="h-4 w-4 text-[#8896AA]" />
        </button>
      </section>
    </div>
  );
}
