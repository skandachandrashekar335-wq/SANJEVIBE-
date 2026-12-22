// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import {
  ChevronLeft,
  Headphones,
  Mic,
  Minus,
  Moon,
  RotateCcw,
  Volume2,
} from "lucide-react";
import { useState } from "react";
import type {
  AudioMode,
  DjDeckControls,
  EngineerParams,
  MixerConfig,
  PlaybackStateEvent,
  StudioPreset,
} from "../../lib/sanjevibe-api";

const EQ_LABELS = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

function SubHeader({
  title,
  onBack,
  action,
}: {
  title: string;
  onBack: () => void;
  action?: React.ReactNode;
}) {
  return (
    <div className="mb-4 flex items-center justify-between gap-2">
      <div className="flex min-w-0 items-center gap-2">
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
      {action}
    </div>
  );
}

export function MobileAudioModes({
  mixerConfig,
  onChangeMixer,
  onBack,
}: {
  mixerConfig: MixerConfig;
  onChangeMixer: (cfg: MixerConfig) => void;
  onBack: () => void;
}) {
  const modes: Array<{
    id: AudioMode;
    name: string;
    desc: string;
    icon: React.ComponentType<{ className?: string }>;
  }> = [
    {
      id: "standard",
      name: "Neutral / Off",
      desc: "Bit-transparent playback with zero DSP coloration.",
      icon: Minus,
    },
    {
      id: "vocalFocus",
      name: "Vocal Focus",
      desc: "Mid/Side side attenuation + 1–4 kHz presence shelf.",
      icon: Mic,
    },
    {
      id: "bassMode",
      name: "Bass Mode",
      desc: "Low-shelf boost below 110 Hz with soft-clip limiter.",
      icon: Volume2,
    },
    {
      id: "nightMode",
      name: "Night Mode",
      desc: "Dynamic range compression for quiet listening.",
      icon: Moon,
    },
    {
      id: "spatial",
      name: "Spatial",
      desc: "Subtle stereo widening & airy high-frequency shelf.",
      icon: Headphones,
    },
  ];

  return (
    <div className="px-4 pb-6 pt-2">
      <SubHeader title="Audio Modes" onBack={onBack} />
      <div className="space-y-2.5">
        {modes.map(({ id, name, desc, icon: Icon }) => {
          const active = mixerConfig.audioMode === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => onChangeMixer({ ...mixerConfig, audioMode: id })}
              className={`flex w-full items-center gap-3.5 rounded-[12px] border p-4 text-left transition-colors ${
                active
                  ? "border-[#3B82F6] bg-[#172538]"
                  : "border-white/[0.06] bg-[#131922]"
              }`}
            >
              <span
                className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-full ${
                  active
                    ? "bg-[#3B82F6] text-white"
                    : "bg-[#161E29] text-[#94A3B8]"
                }`}
              >
                <Icon className="h-5 w-5" />
              </span>
              <div className="min-w-0 flex-1">
                <p className="text-[14px] font-semibold text-[#F4F6F9]">{name}</p>
                <p className="mt-0.5 text-[12px] text-[#94A3B8]">{desc}</p>
              </div>
              <span
                className={`shrink-0 text-[11px] font-semibold ${
                  active ? "text-[#3B82F6]" : "text-[#8896AA]"
                }`}
              >
                {active ? "Active" : "Off"}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

export function MobileCustomMixer({
  mixerConfig,
  studioPresets,
  activePresetId,
  onChangeMixer,
  onApplyStudioPreset,
  onBack,
}: {
  mixerConfig: MixerConfig;
  studioPresets: StudioPreset[];
  activePresetId: string | null;
  onChangeMixer: (cfg: MixerConfig) => void;
  onApplyStudioPreset: (id: string) => void;
  onBack: () => void;
}) {
  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader
        title="Custom Mixer"
        onBack={onBack}
        action={
          <button
            type="button"
            onClick={() =>
              onChangeMixer({
                ...mixerConfig,
                preampDb: 0,
                gainDb: 0,
                stereoWidth: 1,
                balance: 0,
                bands: mixerConfig.bands.map((b) => ({ ...b, gainDb: 0 })),
              })
            }
            className="inline-flex min-h-[36px] items-center gap-1 rounded-full bg-[#131922] px-3 text-[12px] text-[#94A3B8]"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Flat
          </button>
        }
      />

      {/* Studio Presets */}
      <div className="-mx-4 flex items-center gap-2 overflow-x-auto px-4 no-scrollbar">
        {studioPresets.map((p) => (
          <button
            key={p.id}
            type="button"
            onClick={() => onApplyStudioPreset(p.id)}
            className={`min-h-[34px] shrink-0 rounded-full px-3.5 text-[12px] font-medium ${
              activePresetId === p.id
                ? "bg-[#3B82F6] text-white"
                : "bg-[#131922] text-[#94A3B8]"
            }`}
          >
            {p.name}
          </button>
        ))}
      </div>

      {/* Preamp / Width / Balance */}
      <div className="space-y-4 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Preamp Gain</span>
            <span className="tabular-nums text-[#3B82F6]">
              {mixerConfig.preampDb >= 0 ? "+" : ""}
              {mixerConfig.preampDb.toFixed(1)} dB
            </span>
          </div>
          <input
            type="range"
            min={-12}
            max={12}
            step={0.5}
            value={mixerConfig.preampDb}
            onChange={(e) =>
              onChangeMixer({ ...mixerConfig, preampDb: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Stereo Width</span>
            <span className="tabular-nums text-[#3B82F6]">
              {Math.round(mixerConfig.stereoWidth * 100)}%
            </span>
          </div>
          <input
            type="range"
            min={0}
            max={2}
            step={0.05}
            value={mixerConfig.stereoWidth}
            onChange={(e) =>
              onChangeMixer({ ...mixerConfig, stereoWidth: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Balance (L / R)</span>
            <span className="tabular-nums text-[#3B82F6]">
              {mixerConfig.balance.toFixed(2)}
            </span>
          </div>
          <input
            type="range"
            min={-1}
            max={1}
            step={0.05}
            value={mixerConfig.balance}
            onChange={(e) =>
              onChangeMixer({ ...mixerConfig, balance: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>
      </div>

      {/* 10-Band Graphic EQ */}
      <section className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
            10-Band Parametric EQ
          </h3>
          <span className="text-[11px] tabular-nums text-[#8896AA]">±12 dB</span>
        </div>
        <div className="space-y-2.5">
          {mixerConfig.bands.slice(0, 10).map((band, idx) => (
            <div key={idx} className="flex items-center gap-3">
              <span className="w-9 shrink-0 text-[11px] tabular-nums text-[#94A3B8]">
                {EQ_LABELS[idx] ?? `${Math.round(band.freqHz)}`}
              </span>
              <input
                type="range"
                min={-12}
                max={12}
                step={0.5}
                value={band.gainDb}
                onChange={(e) => {
                  const bands = mixerConfig.bands.map((b, i) =>
                    i === idx ? { ...b, gainDb: Number(e.target.value) } : b
                  );
                  onChangeMixer({ ...mixerConfig, bands });
                }}
                className="sv-slider min-w-0 flex-1"
              />
              <span className="w-11 shrink-0 text-right text-[11px] tabular-nums text-[#F4F6F9]">
                {band.gainDb >= 0 ? "+" : ""}
                {band.gainDb.toFixed(1)}
              </span>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}

export function MobileAutomix({
  mixerConfig,
  djControls,
  playback,
  onChangeMixer,
  onChangeDj,
  onBack,
}: {
  mixerConfig: MixerConfig;
  djControls: DjDeckControls;
  playback: PlaybackStateEvent;
  onChangeMixer: (cfg: MixerConfig) => void;
  onChangeDj: (dj: DjDeckControls) => void;
  onBack: () => void;
}) {
  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader title="AutoMix" onBack={onBack} />

      <button
        type="button"
        onClick={() =>
          onChangeMixer({
            ...mixerConfig,
            automixEnabled: !mixerConfig.automixEnabled,
          })
        }
        className="flex w-full items-center justify-between rounded-[12px] border border-white/[0.06] bg-[#131922] p-4 text-left"
      >
        <div>
          <p className="text-[14px] font-semibold text-[#F4F6F9]">
            Enable AutoMix
          </p>
          <p className="text-[12px] text-[#94A3B8]">
            Dual-deck beat-matching with bass-swap crossover
          </p>
        </div>
        <span
          className={`h-6 w-11 shrink-0 rounded-full p-0.5 transition-colors ${
            mixerConfig.automixEnabled ? "bg-[#3B82F6]" : "bg-[#202633]"
          }`}
        >
          <span
            className={`block h-5 w-5 rounded-full bg-white transition-transform ${
              mixerConfig.automixEnabled ? "translate-x-5" : "translate-x-0"
            }`}
          />
        </span>
      </button>

      {/* Active Deck Readout */}
      <div className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <p className="text-[11px] font-semibold uppercase tracking-wider text-[#3B82F6]">
          Deck A · Active
        </p>
        <p className="mt-1 truncate text-[15px] font-semibold text-[#F4F6F9]">
          {playback.track?.title ?? "No active track"}
        </p>
        <p className="truncate text-[12px] tabular-nums text-[#94A3B8]">
          {playback.bpm ? `${playback.bpm.toFixed(1)} BPM` : "Analyzing BPM…"}
        </p>
      </div>

      {/* Transition controls */}
      <div className="space-y-4 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Crossfader (Deck A ↔ B)</span>
            <span className="tabular-nums text-[#3B82F6]">
              {Math.round(djControls.crossfade * 100)}%
            </span>
          </div>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            value={djControls.crossfade}
            onChange={(e) =>
              onChangeDj({ ...djControls, crossfade: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Bass-Swap Crossover</span>
            <span className="tabular-nums text-[#3B82F6]">
              {Math.round(djControls.bassSwapHz)} Hz
            </span>
          </div>
          <input
            type="range"
            min={100}
            max={350}
            step={5}
            value={djControls.bassSwapHz}
            onChange={(e) =>
              onChangeDj({ ...djControls, bassSwapHz: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1.5 flex justify-between text-[13px]">
            <span className="text-[#F4F6F9]">Tempo Nudge</span>
            <span className="tabular-nums text-[#3B82F6]">
              {djControls.tempoNudge >= 0 ? "+" : ""}
              {(djControls.tempoNudge * 100).toFixed(1)}%
            </span>
          </div>
          <input
            type="range"
            min={-0.08}
            max={0.08}
            step={0.005}
            value={djControls.tempoNudge}
            onChange={(e) =>
              onChangeDj({ ...djControls, tempoNudge: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>
      </div>
    </div>
  );
}

export function MobileEngineerStudio({
  params,
  studioPresets,
  activePresetId,
  hasPreviousNormalProfile,
  onChangeParams,
  onApplyStudioPreset,
  onRevertToNormal,
  onBack,
}: {
  params: EngineerParams;
  studioPresets: StudioPreset[];
  activePresetId: string | null;
  hasPreviousNormalProfile: boolean;
  onChangeParams: (p: EngineerParams) => void;
  onApplyStudioPreset: (id: string) => void;
  onRevertToNormal: () => void;
  onBack: () => void;
}) {
  const [selectedBand, setSelectedBand] = useState(3);
  const freqLabels = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

  return (
    <div className="space-y-4 px-4 pb-6 pt-2">
      <SubHeader
        title="Engineer Studio"
        onBack={onBack}
        action={
          hasPreviousNormalProfile ? (
            <button
              type="button"
              onClick={onRevertToNormal}
              className="rounded-full bg-[#131922] px-3 py-1.5 text-[11px] font-semibold text-[#3B82F6]"
            >
              Revert
            </button>
          ) : undefined
        }
      />

      {/* Studio Presets */}
      <div className="-mx-4 flex items-center gap-2 overflow-x-auto px-4 no-scrollbar">
        {studioPresets.map((p) => (
          <button
            key={p.id}
            type="button"
            onClick={() => onApplyStudioPreset(p.id)}
            className={`min-h-[34px] shrink-0 rounded-full px-3.5 text-[12px] font-medium ${
              activePresetId === p.id
                ? "bg-[#3B82F6] text-white"
                : "bg-[#131922] text-[#94A3B8]"
            }`}
          >
            {p.name}
          </button>
        ))}
      </div>

      {/* Band selector */}
      <section className="rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
            Parametric Band {selectedBand + 1} · {freqLabels[selectedBand]} Hz
          </h3>
        </div>
        <div className="mb-4 flex gap-1.5 overflow-x-auto no-scrollbar">
          {freqLabels.map((hz, i) => (
            <button
              key={hz}
              type="button"
              onClick={() => setSelectedBand(i)}
              className={`min-h-[32px] shrink-0 rounded-[8px] px-2.5 text-[11px] tabular-nums ${
                selectedBand === i
                  ? "bg-[#3B82F6] font-semibold text-white"
                  : "bg-[#161E29] text-[#94A3B8]"
              }`}
            >
              {hz >= 1000 ? `${hz / 1000}k` : hz}
            </button>
          ))}
        </div>

        <div className="space-y-3">
          <label className="block">
            <div className="mb-1 flex justify-between text-[12px]">
              <span className="text-[#94A3B8]">Gain</span>
              <span className="tabular-nums text-[#F4F6F9]">
                {(params.eqBands[selectedBand] ?? 0).toFixed(1)} dB
              </span>
            </div>
            <input
              type="range"
              min={-12}
              max={12}
              step={0.5}
              value={params.eqBands[selectedBand] ?? 0}
              onChange={(e) => {
                const eqBands = [...params.eqBands];
                eqBands[selectedBand] = Number(e.target.value);
                onChangeParams({ ...params, eqBands });
              }}
              className="sv-slider w-full"
            />
          </label>

          <label className="block">
            <div className="mb-1 flex justify-between text-[12px]">
              <span className="text-[#94A3B8]">Q-Factor</span>
              <span className="tabular-nums text-[#F4F6F9]">
                {(params.eqQ[selectedBand] ?? 1.4).toFixed(2)} Q
              </span>
            </div>
            <input
              type="range"
              min={0.3}
              max={5}
              step={0.05}
              value={params.eqQ[selectedBand] ?? 1.4}
              onChange={(e) => {
                const eqQ = [...params.eqQ];
                eqQ[selectedBand] = Number(e.target.value);
                onChangeParams({ ...params, eqQ });
              }}
              className="sv-slider w-full"
            />
          </label>
        </div>
      </section>

      {/* Mastering Dynamics */}
      <section className="space-y-3 rounded-[12px] border border-white/[0.06] bg-[#131922] p-4">
        <h3 className="text-[14px] font-semibold text-[#F4F6F9]">
          Dynamics & Limiter
        </h3>
        <label className="block">
          <div className="mb-1 flex justify-between text-[12px]">
            <span className="text-[#94A3B8]">Compressor Threshold</span>
            <span className="tabular-nums text-[#F4F6F9]">
              {params.compThresholdDb.toFixed(1)} dB
            </span>
          </div>
          <input
            type="range"
            min={-40}
            max={0}
            step={0.5}
            value={params.compThresholdDb}
            onChange={(e) =>
              onChangeParams({
                ...params,
                compThresholdDb: Number(e.target.value),
              })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1 flex justify-between text-[12px]">
            <span className="text-[#94A3B8]">Ratio</span>
            <span className="tabular-nums text-[#F4F6F9]">
              {params.compRatio.toFixed(1)}:1
            </span>
          </div>
          <input
            type="range"
            min={1}
            max={12}
            step={0.5}
            value={params.compRatio}
            onChange={(e) =>
              onChangeParams({ ...params, compRatio: Number(e.target.value) })
            }
            className="sv-slider w-full"
          />
        </label>

        <label className="block">
          <div className="mb-1 flex justify-between text-[12px]">
            <span className="text-[#94A3B8]">Limiter Ceiling</span>
            <span className="tabular-nums text-[#F4F6F9]">
              {params.limiterCeilingDb.toFixed(1)} dB
            </span>
          </div>
          <input
            type="range"
            min={-6}
            max={0}
            step={0.1}
            value={params.limiterCeilingDb}
            onChange={(e) =>
              onChangeParams({
                ...params,
                limiterCeilingDb: Number(e.target.value),
              })
            }
            className="sv-slider w-full"
          />
        </label>
      </section>
    </div>
  );
}
