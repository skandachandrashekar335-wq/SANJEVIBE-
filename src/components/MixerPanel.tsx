import {
  Activity,
  RotateCcw,
  Save,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Undo2,
  Wrench,
} from "lucide-react";
import { memo, useEffect, useState } from "react";
import { createDefaultMixerConfig } from "../lib/defaults";
import { formatFreq } from "../lib/eq-curve";
import {
  isTauriRuntime,
  ISO_EQ_FREQUENCIES,
  sanjeVibeApi,
  type AudioMode,
  type EngineerParams,
  type MixerConfig,
  type PlaybackStateEvent,
  type StudioPreset,
} from "../lib/sanjevibe-api";

interface MixerPanelProps {
  section: "mixer" | "modes" | "automix";
  config: MixerConfig;
  engineerParams: EngineerParams;
  presets: MixerConfig[];
  studioPresets: StudioPreset[];
  activePresetId: string | null;
  hasPreviousNormalProfile: boolean;
  playback: PlaybackStateEvent;
  onChangeConfig: (cfg: MixerConfig) => void;
  onChangeEngineerParams: (p: EngineerParams) => void;
  onSavePreset: (cfg: MixerConfig) => void;
  onDeletePreset: (name: string) => void;
  onApplyStudioPreset: (id: string) => void;
  onRevertToNormal: () => void;
  onOpenEngineerMode: () => void;
}

const AUDIO_MODE_CARDS: {
  id: AudioMode;
  label: string;
  spec: string;
  desc: string;
}[] = [
  {
    id: "standard",
    label: "Standard / Neutral",
    spec: "0.0 dB · Bypassed",
    desc: "Bit-accurate pass-through without mode shaping or compression.",
  },
  {
    id: "vocalFocus",
    label: "Vocal Focus",
    spec: "M/S -9 dB sides · +4.5 dB @ 2.2 kHz",
    desc: "Attenuates stereo sides and lifts vocal presence intelligibility.",
  },
  {
    id: "bassMode",
    label: "Bass Mode",
    spec: "+6.0 dB shelf @ 110 Hz · Soft clip",
    desc: "Tight sub/bass energy protected by a smooth soft-knee ceiling limiter.",
  },
  {
    id: "nightMode",
    label: "Night Mode",
    spec: "-24 dB threshold · 4:1 ratio",
    desc: "Stereo-linked dynamics compression for balanced late-night listening.",
  },
  {
    id: "spatial",
    label: "Spatial",
    spec: "1.38x width · Allpass + air shelf",
    desc: "Gentle Mid/Side widening and high-frequency shimmer preserving center.",
  },
];

export const MixerPanel = memo(function MixerPanel({
  section,
  config,
  engineerParams,
  presets,
  studioPresets,
  activePresetId,
  hasPreviousNormalProfile,
  playback,
  onChangeConfig,
  onChangeEngineerParams,
  onSavePreset,
  onDeletePreset,
  onApplyStudioPreset,
  onRevertToNormal,
  onOpenEngineerMode,
}: MixerPanelProps) {
  const [presetDraft, setPresetDraft] = useState(config.presetName);

  const [curvePath, setCurvePath] = useState({
    d: "M0,75 L680,75",
    fill: "M0,75 L680,75 L680,75 L0,75 Z",
    w: 680,
    h: 150,
  });

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    sanjeVibeApi
      .computeEqCurveSvg({
        eqBands: config.bands.map((b) => (b.enabled ? b.gainDb : 0)),
        eqQ: config.bands.map((b) => b.q),
        preampDb: config.preampDb,
        width: 680,
        height: 150,
        rangeDb: 14,
        numPoints: 120,
      })
      .then((svg) => {
        if (active) {
          setCurvePath({ d: svg.linePath, fill: svg.fillPath, w: svg.width, h: svg.height });
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [config.bands, config.preampDb]);

  const setBandGain = (idx: number, gainDb: number) => {
    const bands = config.bands.map((b, i) =>
      i === idx ? { ...b, gainDb } : b
    );
    onChangeConfig({ ...config, bands });
  };

  const resetFlatEq = () => {
    onChangeConfig({
      ...config,
      presetName: "Flat Reference",
      bands: ISO_EQ_FREQUENCIES.map((freqHz, idx) => ({
        freqHz,
        q: 1,
        gainDb: 0,
        filterType:
          idx === 0 ? "lowShelf" : idx === 9 ? "highShelf" : "peaking",
        enabled: true,
      })),
    });
  };

  const resetMixerDefaults = () => {
    onChangeConfig({
      ...createDefaultMixerConfig(),
      automixEnabled: config.automixEnabled,
    });
  };

  return (
    <div className="mx-auto max-w-[1200px] space-y-6">
      {/* Subtle inline description + Engineer Studio action bar matching Stitch */}
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-[#272D38] pb-4">
        <p className="text-sm text-[#9299A6]">
          {section === "modes"
            ? "Real-time f64 DSP shaping executed inside the lock-free audio callback."
            : section === "automix"
            ? "Dual-deck beat-matched transitions with Linkwitz-Riley 4th-order bass swap."
            : "10-band parametric equalizer, master stage, and one-tap Studio Presets."}
        </p>

        <div className="flex flex-wrap items-center gap-2">
          {section === "modes" && config.audioMode !== "standard" && (
            <button
              type="button"
              onClick={() => onChangeConfig({ ...config, audioMode: "standard" })}
              className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Reset to Standard
            </button>
          )}
          {section === "automix" && (
            <button
              type="button"
              onClick={() => {
                onChangeConfig({ ...config, automixEnabled: true });
                onChangeEngineerParams({
                  ...engineerParams,
                  automixEnabled: true,
                  crossfadeSec: 8,
                  bassSwapHz: 200,
                });
              }}
              className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Reset AutoMix
            </button>
          )}
          {section === "mixer" && (
            <button
              type="button"
              onClick={resetMixerDefaults}
              className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              Reset Mixer
            </button>
          )}
          {hasPreviousNormalProfile && (
            <button
              type="button"
              onClick={onRevertToNormal}
              className="flex items-center gap-1.5 rounded-[5px] border border-[#FF3D87]/40 bg-[#FF3D87]/10 px-3 py-1.5 text-xs font-medium text-[#FF3D87] transition-colors hover:bg-[#FF3D87]/20"
            >
              <Undo2 className="h-3.5 w-3.5" />
              Return to Normal
            </button>
          )}
          <button
            type="button"
            onClick={onOpenEngineerMode}
            title="Open Sound Engineer / DJ Tuner Mode (Cmd/Ctrl+Shift+E)"
            className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs font-medium text-[#9299A6] transition-colors hover:border-[#269FD6]/50 hover:text-[#F1F2F5]"
          >
            <Wrench className="h-3.5 w-3.5 text-[#269FD6]" />
            Engineer Studio
            <kbd className="ml-1 hidden rounded bg-[#191E28] px-1.5 py-0.5 text-[10px] text-[#626B79] sm:inline">
              ⌘⇧E
            </kbd>
          </button>
        </div>
      </div>

      {/* One-tap Studio Presets Bar */}
      <section className="space-y-2.5 rounded-[10px] border border-[#272D38] bg-[#12151C] p-4">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 text-[#269FD6]" />
            <h2 className="text-sm font-semibold text-[#F1F2F5]">
              Studio Presets
            </h2>
          </div>
          <span className="text-xs text-[#626B79]">
            One-tap atomic DSP profiles
          </span>
        </div>
        <div className="flex flex-wrap gap-2">
          {studioPresets.map((sp) => {
            const active = activePresetId === sp.id;
            return (
              <button
                key={sp.id}
                type="button"
                onClick={() => onApplyStudioPreset(sp.id)}
                title={sp.description}
                className={`rounded-[5px] border px-3.5 py-1.5 text-xs font-medium transition-colors ${
                  active
                    ? "border-[#269FD6] bg-[#202633] text-[#269FD6]"
                    : "border-[#272D38] bg-[#191E28] text-[#9299A6] hover:border-[#269FD6]/40 hover:text-[#F1F2F5]"
                }`}
              >
                {sp.name}
              </button>
            );
          })}
        </div>
      </section>

      {section === "modes" && (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
          {AUDIO_MODE_CARDS.map((card) => {
            const active = config.audioMode === card.id;
            return (
              <div
                key={card.id}
                className={`flex flex-col justify-between rounded-[10px] border p-5 transition-colors ${
                  active
                    ? "border-[#269FD6] bg-[#191E28]"
                    : "border-[#272D38] bg-[#12151C] hover:bg-[#191E28]"
                }`}
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <h3 className="text-base font-semibold text-[#F1F2F5]">
                      {card.label}
                    </h3>
                    {active && (
                      <span className="rounded bg-[#269FD6]/20 px-2 py-0.5 text-[10px] font-semibold text-[#269FD6]">
                        Active
                      </span>
                    )}
                  </div>
                  <p className="mt-1 text-xs tabular-nums text-[#626B79]">
                    {card.spec}
                  </p>
                  <p className="mt-3 text-xs leading-relaxed text-[#9299A6]">
                    {card.desc}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    onChangeConfig({ ...config, audioMode: card.id })
                  }
                  className={`mt-4 w-full rounded-[5px] py-1.5 text-xs font-semibold transition-colors ${
                    active
                      ? "bg-[#269FD6] text-[#07080B]"
                      : "border border-[#272D38] bg-[#202633] text-[#F1F2F5] hover:border-[#269FD6]/50"
                  }`}
                >
                  {active ? "Enabled" : "Enable"}
                </button>
              </div>
            );
          })}
        </div>
      )}

      {section === "automix" && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Activity className="h-4 w-4 text-[#269FD6]" />
                <h2 className="text-base font-semibold text-[#F1F2F5]">
                  AutoMix Engine
                </h2>
              </div>
              <div className="flex items-center gap-2">
                {!config.automixEnabled && (
                  <button
                    type="button"
                    onClick={() =>
                      onChangeConfig({ ...config, automixEnabled: true })
                    }
                    title="Reset AutoMix to Enabled"
                    className="rounded-[5px] border border-[#272D38] bg-[#191E28] p-1 text-[#9299A6] hover:text-[#F1F2F5]"
                  >
                    <RotateCcw className="h-3 w-3" />
                  </button>
                )}
                <button
                  type="button"
                  onClick={() =>
                    onChangeConfig({
                      ...config,
                      automixEnabled: !config.automixEnabled,
                    })
                  }
                  className={`rounded-full px-3.5 py-1 text-xs font-semibold transition-colors ${
                    config.automixEnabled
                      ? "bg-[#269FD6] text-[#07080B]"
                      : "border border-[#272D38] bg-[#191E28] text-[#9299A6]"
                  }`}
                >
                  {config.automixEnabled ? "Enabled" : "Disabled"}
                </button>
              </div>
            </div>

            <div className="space-y-3 border-t border-[#272D38] pt-4 text-xs">
              <div className="flex items-center justify-between">
                <span className="text-[#9299A6]">Crossfade Overlap</span>
                <div className="flex items-center gap-2">
                  <span className="tabular-nums text-[#F1F2F5]">
                    {engineerParams.crossfadeSec.toFixed(1)} s
                  </span>
                  {Math.abs(engineerParams.crossfadeSec - 8) > 0.05 && (
                    <button
                      type="button"
                      onClick={() =>
                        onChangeEngineerParams({
                          ...engineerParams,
                          crossfadeSec: 8,
                        })
                      }
                      title="Reset Crossfade Overlap to 8.0 s"
                      aria-label="Reset Crossfade Overlap"
                      className="text-[#626B79] hover:text-[#269FD6]"
                    >
                      <RotateCcw className="h-3 w-3" />
                    </button>
                  )}
                </div>
              </div>
              <input
                type="range"
                min={2}
                max={24}
                step={0.5}
                value={engineerParams.crossfadeSec}
                onChange={(e) =>
                  onChangeEngineerParams({
                    ...engineerParams,
                    crossfadeSec: Number(e.target.value),
                  })
                }
                className="sv-slider w-full"
              />

              <div className="flex items-center justify-between pt-2">
                <span className="text-[#9299A6]">
                  LR4 Bass-Swap Crossover
                </span>
                <div className="flex items-center gap-2">
                  <span className="tabular-nums text-[#FF3D87]">
                    {Math.round(engineerParams.bassSwapHz)} Hz
                  </span>
                  {Math.abs(engineerParams.bassSwapHz - 200) > 1 && (
                    <button
                      type="button"
                      onClick={() =>
                        onChangeEngineerParams({
                          ...engineerParams,
                          bassSwapHz: 200,
                        })
                      }
                      title="Reset Bass-Swap Crossover to 200 Hz"
                      aria-label="Reset Bass-Swap Crossover"
                      className="text-[#626B79] hover:text-[#FF3D87]"
                    >
                      <RotateCcw className="h-3 w-3" />
                    </button>
                  )}
                </div>
              </div>
              <input
                type="range"
                min={100}
                max={350}
                step={5}
                value={engineerParams.bassSwapHz}
                onChange={(e) =>
                  onChangeEngineerParams({
                    ...engineerParams,
                    bassSwapHz: Number(e.target.value),
                  })
                }
                className="sv-slider sv-slider-rose w-full"
              />
            </div>
          </div>

          <div className="space-y-3 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <h2 className="text-base font-semibold text-[#F1F2F5]">
              Active Deck Telemetry
            </h2>
            <div className="grid grid-cols-2 gap-3 text-xs">
              <div className="rounded-[6px] border border-[#272D38] bg-[#191E28] p-3">
                <div className="text-[#626B79]">Deck A (Active)</div>
                <div className="mt-1 truncate font-medium text-[#F1F2F5]">
                  {playback.track ? playback.track.title : "Idle"}
                </div>
                <div className="mt-0.5 tabular-nums text-[#269FD6]">
                  {playback.bpm ? `${playback.bpm.toFixed(1)} BPM` : "No BPM"}
                </div>
              </div>
              <div className="rounded-[6px] border border-[#272D38] bg-[#191E28] p-3">
                <div className="text-[#626B79]">Deck B (Next)</div>
                <div className="mt-1 truncate font-medium text-[#F1F2F5]">
                  {playback.queue[playback.queueIndex + 1]?.title ?? "Awaiting queue"}
                </div>
                <div className="mt-0.5 tabular-nums text-[#FF3D87]">
                  {playback.isMixing ? "Blending now" : "Standby"}
                </div>
              </div>
            </div>
            <p className="text-xs leading-relaxed text-[#626B79]">
              During blends, Deck A’s sub-bass is high-passed out while Deck B’s
              low end fades in across the midpoint so kick drums never collide.
            </p>
          </div>
        </div>
      )}

      {section === "mixer" && (
        <>
          {/* Frequency Response Curve */}
          <section className="rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="mb-3 flex items-center justify-between">
              <div className="flex items-center gap-2">
                <SlidersHorizontal className="h-4 w-4 text-[#269FD6]" />
                <h2 className="text-sm font-semibold text-[#F1F2F5]">
                  Frequency Response
                </h2>
              </div>
              <button
                type="button"
                onClick={resetFlatEq}
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2.5 py-1 text-xs text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset EQ
              </button>
            </div>

            <div className="overflow-hidden rounded-[6px] border border-[#272D38] bg-[#07080B] p-2">
              <svg
                viewBox={`0 0 ${curvePath.w} ${curvePath.h}`}
                className="h-36 w-full"
                role="img"
                aria-label="10-band EQ magnitude response curve"
              >
                <defs>
                  <linearGradient id="svEqFill" x1="0" x2="0" y1="0" y2="1">
                    <stop offset="0%" stopColor="#269FD6" stopOpacity="0.28" />
                    <stop offset="100%" stopColor="#269FD6" stopOpacity="0.02" />
                  </linearGradient>
                </defs>
                {/* Reference lines */}
                {[-12, -6, 0, 6, 12].map((db) => {
                  const y = curvePath.h * 0.5 - (db / 14) * (curvePath.h * 0.44);
                  return (
                    <line
                      key={db}
                      x1="0"
                      x2={curvePath.w}
                      y1={y}
                      y2={y}
                      stroke={db === 0 ? "#384152" : "#191E28"}
                      strokeWidth={db === 0 ? 1 : 0.75}
                    />
                  );
                })}
                <path d={curvePath.fill} fill="url(#svEqFill)" />
                <path
                  d={curvePath.d}
                  fill="none"
                  stroke="#269FD6"
                  strokeWidth="2"
                  strokeLinecap="round"
                />
              </svg>
            </div>

            {/* 10-band parametric faders */}
            <div className="mt-5 grid grid-cols-5 gap-3 sm:grid-cols-10">
              {config.bands.map((band, idx) => (
                <div
                  key={band.freqHz}
                  className="flex flex-col items-center gap-2 rounded-[6px] border border-[#272D38] bg-[#191E28] px-1.5 py-2.5"
                >
                  <span className="text-[11px] tabular-nums text-[#269FD6]">
                    {band.gainDb > 0 ? `+${band.gainDb.toFixed(1)}` : band.gainDb.toFixed(1)}
                  </span>
                  <input
                    type="range"
                    min={-12}
                    max={12}
                    step={0.5}
                    value={band.gainDb}
                    onChange={(e) => setBandGain(idx, Number(e.target.value))}
                    aria-label={`${formatFreq(band.freqHz)} Hz gain`}
                    className="sv-slider h-24 w-1 cursor-pointer [writing-mode:vertical-lr] [direction:rtl]"
                  />
                  <span className="text-[10px] font-medium tabular-nums text-[#9299A6]">
                    {formatFreq(band.freqHz)}
                  </span>
                  {Math.abs(band.gainDb) > 0.05 && (
                    <button
                      type="button"
                      onClick={() => setBandGain(idx, 0)}
                      title={`Reset ${formatFreq(band.freqHz)} Hz`}
                      aria-label={`Reset ${formatFreq(band.freqHz)} Hz`}
                      className="text-[10px] text-[#626B79] hover:text-[#269FD6]"
                    >
                      0 dB
                    </button>
                  )}
                </div>
              ))}
            </div>
          </section>

          {/* Master & Spatial Stage + Saved Presets */}
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
            <section className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
              <div className="flex items-center justify-between">
                <h2 className="text-sm font-semibold text-[#F1F2F5]">
                  Master &amp; Spatial Stage
                </h2>
                <button
                  type="button"
                  onClick={() =>
                    onChangeConfig({
                      ...config,
                      preampDb: 0,
                      gainDb: 0,
                      stereoWidth: 1,
                      balance: 0,
                    })
                  }
                  className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2 py-1 text-[11px] text-[#9299A6] hover:text-[#F1F2F5]"
                >
                  <RotateCcw className="h-3 w-3" />
                  Reset Stage
                </button>
              </div>
              <SliderRow
                label="Preamp"
                value={config.preampDb}
                defaultValue={0}
                min={-12}
                max={12}
                step={0.5}
                display={`${config.preampDb >= 0 ? "+" : ""}${config.preampDb.toFixed(1)} dB`}
                onChange={(v) => onChangeConfig({ ...config, preampDb: v })}
              />
              <SliderRow
                label="Output Gain"
                value={config.gainDb}
                defaultValue={0}
                min={-12}
                max={12}
                step={0.5}
                display={`${config.gainDb >= 0 ? "+" : ""}${config.gainDb.toFixed(1)} dB`}
                onChange={(v) => onChangeConfig({ ...config, gainDb: v })}
              />
              <SliderRow
                label="Stereo Width"
                value={config.stereoWidth}
                defaultValue={1}
                min={0}
                max={2}
                step={0.05}
                display={`${Math.round(config.stereoWidth * 100)}%`}
                onChange={(v) => onChangeConfig({ ...config, stereoWidth: v })}
              />
              <SliderRow
                label="Balance (L / R)"
                value={config.balance}
                defaultValue={0}
                min={-1}
                max={1}
                step={0.05}
                display={
                  Math.abs(config.balance) < 0.02
                    ? "Center"
                    : config.balance < 0
                    ? `L ${Math.round(Math.abs(config.balance) * 100)}%`
                    : `R ${Math.round(config.balance * 100)}%`
                }
                onChange={(v) => onChangeConfig({ ...config, balance: v })}
              />
            </section>

            <section className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Saved EQ Presets
              </h2>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={presetDraft}
                  onChange={(e) => setPresetDraft(e.target.value)}
                  placeholder="Preset name..."
                  className="flex-1 rounded-[5px] border border-[#272D38] bg-[#07080B] px-3 py-1.5 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
                />
                <button
                  type="button"
                  onClick={() => {
                    const name = presetDraft.trim() || "Custom EQ";
                    onSavePreset({ ...config, presetName: name });
                  }}
                  className="flex items-center gap-1.5 rounded-[5px] bg-[#269FD6] px-3.5 py-1.5 text-xs font-semibold text-[#07080B] hover:bg-[#3AB2E8]"
                >
                  <Save className="h-3.5 w-3.5" />
                  Save
                </button>
              </div>
              <div className="max-h-40 space-y-1.5 overflow-y-auto">
                {presets.map((p) => (
                  <div
                    key={p.presetName}
                    className="flex items-center justify-between rounded-[6px] border border-[#272D38] bg-[#191E28] px-3 py-2 text-xs"
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setPresetDraft(p.presetName);
                        onChangeConfig(p);
                      }}
                      className="flex-1 truncate text-left font-medium text-[#F1F2F5] hover:text-[#269FD6]"
                    >
                      {p.presetName}
                    </button>
                    <button
                      type="button"
                      onClick={() => onDeletePreset(p.presetName)}
                      aria-label={`Delete preset ${p.presetName}`}
                      className="ml-2 text-[#626B79] hover:text-[#EF4444]"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            </section>
          </div>
        </>
      )}
    </div>
  );
});

function SliderRow({
  label,
  value,
  defaultValue,
  min,
  max,
  step,
  display,
  onChange,
}: {
  label: string;
  value: number;
  defaultValue: number;
  min: number;
  max: number;
  step: number;
  display: string;
  onChange: (v: number) => void;
}) {
  const isModified = Math.abs(value - defaultValue) > 0.005;
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between text-xs">
        <span className="text-[#9299A6]">{label}</span>
        <div className="flex items-center gap-2">
          <span className="tabular-nums text-[#F1F2F5]">{display}</span>
          {isModified && (
            <button
              type="button"
              onClick={() => onChange(defaultValue)}
              title={`Reset ${label}`}
              aria-label={`Reset ${label}`}
              className="text-[#626B79] transition-colors hover:text-[#269FD6]"
            >
              <RotateCcw className="h-3 w-3" />
            </button>
          )}
        </div>
      </div>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className="sv-slider w-full"
      />
    </div>
  );
}
