// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ChevronLeft,
  Disc3,
  Download,
  ShieldCheck,
  Trash2,
  Upload,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useDownloadStore } from "../../lib/downloads-store";
import {
  sanjeVibeApi,
  type AuthDiagnostics,
  type AutoPlayDiagnostics,
  type MixerConfig,
  type PlaybackStateEvent,
} from "../../lib/sanjevibe-api";
import {
  formatBytes,
  type MobileAppearancePrefs,
  type MobileThemePreset,
} from "./types";

function SubHeader({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <div className="mb-4 flex items-center gap-2">
      <button
        type="button"
        onClick={onBack}
        aria-label="Back"
        className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full text-[#94A3B8]"
      >
        <ChevronLeft className="h-5 w-5" />
      </button>
      <h2 className="truncate text-[20px] font-bold text-[#F4F6F9]">{title}</h2>
    </div>
  );
}

export function MobileAudioPlayback({
  playback,
  mixerConfig,
  onVolumeChange,
  onToggleAutoplay,
  onChangeMixer,
  onBack,
}: {
  playback: PlaybackStateEvent;
  mixerConfig: MixerConfig;
  onVolumeChange: (v: number) => void;
  onToggleAutoplay: () => void;
  onChangeMixer: (cfg: MixerConfig) => void;
  onBack: () => void;
}) {
  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="Audio & Playback" onBack={onBack} />

      <section className="space-y-3 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <h3 className="text-[14px] font-semibold text-[#F4F6F9]">Audio Output</h3>
        <div className="flex items-center justify-between text-[13px]">
          <span className="text-[#94A3B8]">Pipeline</span>
          <span className="tabular-nums text-[#F4F6F9]">48 kHz / f64 DSP</span>
        </div>
        <label className="block pt-1">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#94A3B8]">Output Volume</span>
            <span className="tabular-nums text-[#3B82F6]">
              {Math.round(playback.volume * 100)}%
            </span>
          </div>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={playback.volume}
            onChange={(e) => onVolumeChange(Number(e.target.value))}
            className="sv-slider w-full"
          />
        </label>
      </section>

      <section className="space-y-2 rounded-[12px] border border-white/[0.06] bg-[#131922] p-2">
        <button
          type="button"
          onClick={onToggleAutoplay}
          className="flex w-full items-center justify-between rounded-[10px] p-2.5 text-left"
        >
          <div>
            <p className="text-[14px] font-medium text-[#F4F6F9]">
              AutoPlay Similar Songs
            </p>
            <p className="text-[12px] text-[#94A3B8]">
              Keep radio playing when queue ends
            </p>
          </div>
          <span
            className={`h-6 w-11 shrink-0 rounded-full p-0.5 ${
              playback.autoplaySimilarSongs ? "bg-[#3B82F6]" : "bg-[#202633]"
            }`}
          >
            <span
              className={`block h-5 w-5 rounded-full bg-white transition-transform ${
                playback.autoplaySimilarSongs ? "translate-x-5" : ""
              }`}
            />
          </span>
        </button>

        <button
          type="button"
          onClick={() =>
            onChangeMixer({
              ...mixerConfig,
              automixEnabled: !mixerConfig.automixEnabled,
            })
          }
          className="flex w-full items-center justify-between rounded-[10px] p-2.5 text-left"
        >
          <div>
            <p className="text-[14px] font-medium text-[#F4F6F9]">AutoMix</p>
            <p className="text-[12px] text-[#94A3B8]">
              Beat-matched crossfade between tracks
            </p>
          </div>
          <span
            className={`h-6 w-11 shrink-0 rounded-full p-0.5 ${
              mixerConfig.automixEnabled ? "bg-[#3B82F6]" : "bg-[#202633]"
            }`}
          >
            <span
              className={`block h-5 w-5 rounded-full bg-white transition-transform ${
                mixerConfig.automixEnabled ? "translate-x-5" : ""
              }`}
            />
          </span>
        </button>
      </section>
    </div>
  );
}

export function MobileAppearance({
  prefs,
  onChangePrefs,
  onBack,
}: {
  prefs: MobileAppearancePrefs;
  onChangePrefs: (p: MobileAppearancePrefs) => void;
  onBack: () => void;
}) {
  const presets: Array<{ id: MobileThemePreset; name: string; color: string }> = [
    { id: "obsidian", name: "Obsidian Slate", color: "#0B0F14" },
    { id: "ocean", name: "Deep Ocean", color: "#071019" },
    { id: "warm", name: "Warm Industrial", color: "#0F0D0B" },
    { id: "nocturne", name: "Nocturne", color: "#07080B" },
  ];

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="Appearance" onBack={onBack} />
      <section className="space-y-2">
        <h3 className="text-[14px] font-semibold text-[#F4F6F9]">Theme Presets</h3>
        {presets.map((p) => {
          const active = prefs.theme === p.id;
          return (
            <button
              key={p.id}
              type="button"
              onClick={() => onChangePrefs({ ...prefs, theme: p.id })}
              className={`flex w-full items-center justify-between rounded-[12px] border p-3.5 text-left ${
                active
                  ? "border-[#3B82F6] bg-[#172538]"
                  : "border-white/[0.06] bg-[#131922]"
              }`}
            >
              <span className="flex items-center gap-3">
                <span
                  style={{ backgroundColor: p.color }}
                  className="h-7 w-7 rounded-full border border-white/20"
                />
                <span className="text-[14px] font-medium text-[#F4F6F9]">
                  {p.name}
                </span>
              </span>
              <span
                className={`text-[12px] font-semibold ${
                  active ? "text-[#3B82F6]" : "text-[#8896AA]"
                }`}
              >
                {active ? "Active" : "Preset"}
              </span>
            </button>
          );
        })}
      </section>

      <section className="space-y-2 rounded-[12px] border border-white/[0.06] bg-[#131922] p-2">
        <button
          type="button"
          onClick={() =>
            onChangePrefs({ ...prefs, reducedMotion: !prefs.reducedMotion })
          }
          className="flex w-full items-center justify-between rounded-[10px] p-2.5 text-left"
        >
          <div>
            <p className="text-[14px] font-medium text-[#F4F6F9]">
              Reduced Motion
            </p>
            <p className="text-[12px] text-[#94A3B8]">
              Minimize vinyl & sheet transitions
            </p>
          </div>
          <span
            className={`h-6 w-11 shrink-0 rounded-full p-0.5 ${
              prefs.reducedMotion ? "bg-[#3B82F6]" : "bg-[#202633]"
            }`}
          >
            <span
              className={`block h-5 w-5 rounded-full bg-white transition-transform ${
                prefs.reducedMotion ? "translate-x-5" : ""
              }`}
            />
          </span>
        </button>
      </section>
    </div>
  );
}

export function MobileDownloadsStorage({ onBack }: { onBack: () => void }) {
  const { records } = useDownloadStore();
  const list = useMemo(() => Object.values(records), [records]);
  const totalBytes = useMemo(
    () => list.reduce((acc, d) => acc + (d.byteSize || 0), 0),
    [list]
  );

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="Downloads & Storage" onBack={onBack} />
      <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <p className="text-[12px] text-[#94A3B8]">Offline Storage</p>
        <p className="mt-1 text-[22px] font-bold tabular-nums text-[#F4F6F9]">
          {formatBytes(totalBytes)}
        </p>
        <p className="mt-0.5 text-[12px] tabular-nums text-[#8896AA]">
          {list.length} offline tracks stored locally
        </p>
      </div>

      <section className="space-y-2">
        <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
          Downloaded Tracks
        </h3>
        {list.length === 0 ? (
          <p className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px] text-[#94A3B8]">
            No downloaded tracks yet.
          </p>
        ) : (
          list.map((d) => (
            <div
              key={d.song.id}
              className="flex items-center justify-between gap-3 rounded-[10px] border border-white/[0.06] bg-[#131922] p-3"
            >
              <div className="min-w-0 flex-1">
                <p className="truncate text-[14px] font-medium text-[#F4F6F9]">
                  {d.song.title}
                </p>
                <p className="truncate text-[12px] tabular-nums text-[#94A3B8]">
                  {d.song.artist} · {formatBytes(d.byteSize)}
                </p>
              </div>
              <button
                type="button"
                aria-label={`Remove ${d.song.title}`}
                onClick={() => void sanjeVibeApi.removeDownload(d.song.id)}
                className="flex h-10 w-10 items-center justify-center rounded-full text-[#94A3B8] hover:text-[#EF4444]"
              >
                <Trash2 className="h-4 w-4" />
              </button>
            </div>
          ))
        )}
      </section>
    </div>
  );
}

export function MobilePerformance({ onBack }: { onBack: () => void }) {
  const { records } = useDownloadStore();
  const list = useMemo(() => Object.values(records), [records]);
  const totalBytes = useMemo(
    () => list.reduce((acc, d) => acc + (d.byteSize || 0), 0),
    [list]
  );

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="Performance" onBack={onBack} />
      <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <p className="text-[12px] text-[#94A3B8]">Offline Storage Usage</p>
        <p className="mt-1 text-[22px] font-bold tabular-nums text-[#F4F6F9]">
          {formatBytes(totalBytes)}
        </p>
        <p className="mt-0.5 text-[12px] tabular-nums text-[#8896AA]">
          {list.length} offline tracks · bounded LRU audio streaming cache
        </p>
      </div>
      <div className="space-y-2 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px]">
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">Decode Buffer</span>
          <span className="font-mono text-[#F4F6F9]">Lock-free ringbuf</span>
        </div>
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">Eviction Policy</span>
          <span className="font-mono text-[#F4F6F9]">LRU</span>
        </div>
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">DSP Precision</span>
          <span className="font-mono text-[#F4F6F9]">f64 biquad</span>
        </div>
      </div>
    </div>
  );
}

export function MobilePrivacy({
  authDiagnostics,
  onOpenAuthModal,
  onExportBackup,
  onImportBackup,
  onBack,
}: {
  authDiagnostics: AuthDiagnostics | null;
  onOpenAuthModal: () => void;
  onExportBackup: () => void;
  onImportBackup: (file: File) => void;
  onBack: () => void;
}) {
  const fileRef = useRef<HTMLInputElement>(null);
  const [autoplayDiag, setAutoplayDiag] = useState<AutoPlayDiagnostics | null>(
    null
  );
  useEffect(() => {
    void sanjeVibeApi
      .getAutoplayDiagnostics()
      .then((d) => setAutoplayDiag(d))
      .catch(() => {});
  }, []);

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="Privacy" onBack={onBack} />
      <div className="rounded-[12px] border border-[#22C55E]/25 bg-[#131922] p-4">
        <div className="flex items-center gap-2 text-[#22C55E]">
          <ShieldCheck className="h-5 w-5" />
          <h3 className="text-[14px] font-semibold">Privacy-First Local Library</h3>
        </div>
        <p className="mt-2 text-[12px] leading-relaxed text-[#94A3B8]">
          Playlists, history, and EQ presets live locally in SQLite. Session cookies
          stay strictly inside OS Keychain / secure storage with zero tracking.
        </p>
      </div>

      <button
        type="button"
        onClick={onOpenAuthModal}
        className="flex w-full items-center justify-between rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-left"
      >
        <div>
          <p className="text-[14px] font-semibold text-[#F4F6F9]">
            YouTube Music / Google Sign-In
          </p>
          <p className="text-[12px] text-[#94A3B8]">
            {authDiagnostics?.sessionValid
              ? "YouTube Music connected"
              : "YouTube Music not linked (Guest mode)"}
          </p>
        </div>
        <span className="text-[12px] font-semibold text-[#3B82F6]">Manage</span>
      </button>

      {authDiagnostics && (
        <div className="space-y-1.5 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[12px]">
          <p className="text-[11px] font-semibold uppercase tracking-wider text-[#8896AA]">
            Sync &amp; Mix Diagnostics
          </p>
          <div className="flex justify-between">
            <span className="text-[#94A3B8]">Status</span>
            <span className="font-medium text-[#F4F6F9]">
              {authDiagnostics.sessionValid ? "YT Music Connected" : "Guest"}
            </span>
          </div>
          <div className="flex justify-between tabular-nums">
            <span className="text-[#94A3B8]">Synced Graph</span>
            <span className="text-[#F4F6F9]">
              {authDiagnostics.likedSongsCount} likes · {authDiagnostics.historyCount} hist ·{" "}
              {authDiagnostics.rdmmCount ?? 0} RDMM
            </span>
          </div>
          <div className="flex justify-between tabular-nums">
            <span className="text-[#94A3B8]">Playlists</span>
            <span className="text-[#F4F6F9]">
              {authDiagnostics.likedPlaylistsCount} items
            </span>
          </div>
          {autoplayDiag && autoplayDiag.finalCount > 0 && (
            <div className="flex justify-between gap-3 tabular-nums">
              <span className="shrink-0 text-[#94A3B8]">AutoPlay Mix</span>
              <span className="truncate text-right text-[#F4F6F9]">
                {autoplayDiag.sourceLabel || "Mix"} · {autoplayDiag.languageCoherencePct}% lang · {autoplayDiag.uniqueArtists ?? 0} artists · {autoplayDiag.latencyMs ?? 0}ms
              </span>
            </div>
          )}
        </div>
      )}

      <div className="grid grid-cols-2 gap-2.5">
        <button
          type="button"
          onClick={onExportBackup}
          className="inline-flex min-h-[44px] items-center justify-center gap-2 rounded-[12px] border border-white/[0.06] bg-[#131922] text-[13px] font-medium text-[#F4F6F9]"
        >
          <Download className="h-4 w-4 text-[#3B82F6]" />
          Export JSON
        </button>
        <button
          type="button"
          onClick={() => fileRef.current?.click()}
          className="inline-flex min-h-[44px] items-center justify-center gap-2 rounded-[12px] border border-white/[0.06] bg-[#131922] text-[13px] font-medium text-[#F4F6F9]"
        >
          <Upload className="h-4 w-4 text-[#3B82F6]" />
          Import JSON
        </button>
        <input
          ref={fileRef}
          type="file"
          accept="application/json,.json"
          className="hidden"
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) onImportBackup(f);
            e.target.value = "";
          }}
        />
      </div>
    </div>
  );
}

export function MobileAbout({ onBack }: { onBack: () => void }) {
  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="About SanjeVibe" onBack={onBack} />
      <div className="flex flex-col items-center rounded-[12px] border border-white/[0.06] bg-[#131922] p-6 text-center">
        <span className="mb-3 flex h-14 w-14 items-center justify-center rounded-[14px] bg-[#3B82F6]/15 text-[#3B82F6]">
          <Disc3 className="h-8 w-8" />
        </span>
        <h3 className="text-[20px] font-bold text-[#F4F6F9]">SanjeVibe</h3>
        <p className="mt-1 text-[12px] tabular-nums text-[#94A3B8]">
          Version {__APP_VERSION__} · Mobile
        </p>
      </div>

      <div className="space-y-2 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-[13px]">
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">Audio Engine</span>
          <span className="font-mono text-[#F4F6F9]">sanjevibe-core (f64)</span>
        </div>
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">License</span>
          <span className="text-[#F4F6F9]">GPL-3.0-only</span>
        </div>
        <div className="flex justify-between">
          <span className="text-[#94A3B8]">Telemetry</span>
          <span className="text-[#22C55E]">Zero analytics</span>
        </div>
      </div>
    </div>
  );
}
