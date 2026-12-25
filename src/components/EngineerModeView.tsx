import {
  Activity,
  Copy,
  Disc3,
  Gauge,
  RotateCcw,
  Save,
  Sliders,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Undo2,
  Waves,
  X,
} from "lucide-react";
import { memo, useEffect, useState } from "react";
import {
  createDefaultDjControls,
  createDefaultEngineerParams,
} from "../lib/defaults";
import { formatFreq } from "../lib/eq-curve";
import { usePlaybackTelemetry } from "../lib/playback-store";
import {
  isTauriRuntime,
  sanjeVibeApi,
  type DjDeckControls,
  type EngineerParams,
  type PlaybackStateEvent,
  type StudioPreset,
} from "../lib/sanjevibe-api";

type StudioTab =
  | "eq"
  | "console"
  | "dj"
  | "fx"
  | "analysis"
  | "master";

interface EngineerModeViewProps {
  params: EngineerParams;
  djControls: DjDeckControls;
  studioPresets: StudioPreset[];
  activePresetId: string | null;
  hasPreviousNormalProfile: boolean;
  playback: PlaybackStateEvent;
  onChangeParams: (next: EngineerParams) => void;
  onChangeDj: (next: DjDeckControls) => void;
  onApplyPreset: (id: string) => void;
  onSavePreset: (preset: StudioPreset) => void;
  onDeletePreset: (id: string) => void;
  onRevertToNormal: () => void;
  onClose: () => void;
}

const STUDIO_TABS: { id: StudioTab; label: string; icon: typeof Sliders }[] = [
  { id: "eq", label: "Equalizer Studio", icon: SlidersHorizontal },
  { id: "console", label: "Mixing Console", icon: Sliders },
  { id: "dj", label: "DJ Deck", icon: Disc3 },
  { id: "fx", label: "Effects Rack", icon: Waves },
  { id: "analysis", label: "Sound Analysis", icon: Activity },
  { id: "master", label: "Master Control", icon: Gauge },
];

export const EngineerModeView = memo(function EngineerModeView({
  params,
  djControls,
  studioPresets,
  activePresetId,
  hasPreviousNormalProfile,
  playback,
  onChangeParams,
  onChangeDj,
  onApplyPreset,
  onSavePreset,
  onDeletePreset,
  onRevertToNormal,
  onClose,
}: EngineerModeViewProps) {
  const [tab, setTab] = useState<StudioTab>("eq");
  const [saveName, setSaveName] = useState("");
  const [saveDesc, setSaveDesc] = useState("");
  const [renameDrafts, setRenameDrafts] = useState<Record<string, string>>({});

  const activePreset =
    studioPresets.find((p) => p.id === activePresetId) ?? null;

  const [curveSvg, setCurveSvg] = useState({
    d: "M0,95 L820,95",
    fill: "M0,95 L820,95 L820,95 L0,95 Z",
    w: 820,
    h: 190,
  });

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    sanjeVibeApi
      .computeEqCurveSvg({
        eqBands: params.eqBands,
        eqQ: params.eqQ,
        preampDb: params.preampDb,
        extras: {
          vocalHpfHz: params.vocalHpfHz,
          bassShelfDb: params.bassShelfDb,
          vocalPresenceDb: params.vocalPresenceDb,
          spatialAirDb: params.spatialAirDb,
        },
        width: 820,
        height: 190,
        rangeDb: 16,
        numPoints: 140,
      })
      .then((svg) => {
        if (active) {
          setCurveSvg({ d: svg.linePath, fill: svg.fillPath, w: svg.width, h: svg.height });
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [params]);

  const setBand = (idx: number, gain: number, q: number) => {
    const eqBands = [...params.eqBands];
    const eqQ = [...params.eqQ];
    eqBands[idx] = gain;
    eqQ[idx] = q;
    onChangeParams({ ...params, mode: "engineer", eqBands, eqQ });
  };

  const resetEngineerFlat = () => {
    onChangeParams({ ...createDefaultEngineerParams(), mode: "engineer" });
    onChangeDj(createDefaultDjControls());
  };

  const buildPresetPayload = (
    id: string,
    name: string,
    description: string
  ): StudioPreset => ({
    id,
    name,
    description,
    isBuiltin: false,
    eqBands: [...params.eqBands],
    eqQ: [...params.eqQ],
    preampDb: params.preampDb,
    gainDb: params.gainDb,
    stereoWidth: params.stereoWidth,
    balance: params.balance,
    bassShelfDb: params.bassShelfDb,
    vocalPresenceDb: params.vocalPresenceDb,
    vocalHpfHz: params.vocalHpfHz,
    spatialAirDb: params.spatialAirDb,
    tapeDrive: params.tapeDrive,
    compThresholdDb: params.compThresholdDb,
    compRatio: params.compRatio,
    compAttackMs: params.compAttackMs,
    compReleaseMs: params.compReleaseMs,
    limiterCeilingDb: params.limiterCeilingDb,
    crossfadeSec: params.crossfadeSec,
    bassSwapHz: params.bassSwapHz,
    automixEnabled: params.automixEnabled,
    mode: "engineer",
  });

  const handleDuplicate = (preset: StudioPreset) => {
    const dup: StudioPreset = {
      ...preset,
      id: `custom-${Date.now()}`,
      name: `${preset.name} Copy`,
      isBuiltin: false,
    };
    onSavePreset(dup);
  };

  return (
    <div className="mx-auto max-w-[1360px] space-y-5">
      {/* Studio header */}
      <header className="flex flex-wrap items-center justify-between gap-4 rounded-[10px] border border-[#272D38] bg-[#0C0E13] px-5 py-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="font-display text-2xl font-semibold tracking-tight text-[#F1F2F5]">
              Sound Engineer Studio
            </h1>
            <span className="rounded bg-[#269FD6]/15 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wide text-[#269FD6]">
              SeqLock · Lock-Free DSP
            </span>
          </div>
          <p className="mt-1 text-xs text-[#9299A6]">
            {activePreset
              ? `Active preset: ${activePreset.name}`
              : "Direct real-time mastering chain & dual-deck DJ controls"}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {hasPreviousNormalProfile && (
            <button
              type="button"
              onClick={onRevertToNormal}
              className="flex items-center gap-1.5 rounded-[5px] border border-[#FF3D87]/40 bg-[#FF3D87]/10 px-3 py-1.5 text-xs font-medium text-[#FF3D87] hover:bg-[#FF3D87]/20"
            >
              <Undo2 className="h-3.5 w-3.5" />
              Return to Normal
            </button>
          )}
          <button
            type="button"
            onClick={resetEngineerFlat}
            title="Reset all Sound Engineer & DJ controls to defaults"
            className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] px-3 py-1.5 text-xs text-[#9299A6] hover:text-[#F1F2F5]"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset All Studio
          </button>
          <button
            type="button"
            onClick={onClose}
            className="flex items-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-xs font-medium text-[#F1F2F5] hover:bg-[#202633]"
          >
            <X className="h-3.5 w-3.5" />
            Exit Studio
          </button>
        </div>
      </header>

      {/* Studio preset strip */}
      <div className="flex flex-wrap items-center gap-2 rounded-[10px] border border-[#272D38] bg-[#12151C] px-4 py-3">
        <Sparkles className="mr-1 h-4 w-4 text-[#269FD6]" />
        {studioPresets.map((p) => {
          const active = activePresetId === p.id;
          return (
            <button
              key={p.id}
              type="button"
              onClick={() => onApplyPreset(p.id)}
              title={p.description}
              className={`rounded-[5px] border px-3 py-1.5 text-xs font-medium transition-colors ${
                active
                  ? "border-[#269FD6] bg-[#202633] text-[#269FD6]"
                  : "border-[#272D38] bg-[#191E28] text-[#9299A6] hover:border-[#269FD6]/40 hover:text-[#F1F2F5]"
              }`}
            >
              {p.name}
            </button>
          );
        })}
      </div>

      {/* 6 Studio workspace tabs */}
      <nav className="flex flex-wrap gap-1.5 border-b border-[#272D38] pb-3">
        {STUDIO_TABS.map((t) => {
          const Icon = t.icon;
          const active = tab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab(t.id)}
              className={`flex items-center gap-2 rounded-[5px] px-3.5 py-2 text-xs font-medium transition-colors ${
                active
                  ? "bg-[#202633] text-[#F1F2F5] ring-1 ring-[#269FD6]/50"
                  : "text-[#9299A6] hover:bg-[#12151C] hover:text-[#F1F2F5]"
              }`}
            >
              <Icon
                className={`h-3.5 w-3.5 ${
                  active ? "text-[#269FD6]" : "text-[#626B79]"
                }`}
              />
              {t.label}
            </button>
          );
        })}
      </nav>

      {/* Tab 1: Equalizer Studio (10-band gain + Q + analytic response curve) */}
      {tab === "eq" && (
        <section className="space-y-5 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-sm font-semibold text-[#F1F2F5]">
              Parametric Frequency Response (EQ + Shelves + HPF)
            </h2>
            <div className="flex items-center gap-3">
              <span className="text-xs tabular-nums text-[#626B79]">
                Preamp {params.preampDb >= 0 ? "+" : ""}
                {params.preampDb.toFixed(1)} dB · Limiter{" "}
                {params.limiterCeilingDb.toFixed(1)} dBFS
              </span>
              <button
                type="button"
                onClick={() =>
                  onChangeParams({
                    ...params,
                    mode: "engineer",
                    eqBands: Array(10).fill(0) as number[],
                    eqQ: Array(10).fill(1) as number[],
                  })
                }
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2.5 py-1 text-xs text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset EQ
              </button>
            </div>
          </div>

          <div className="overflow-hidden rounded-[6px] border border-[#272D38] bg-[#07080B] p-2">
            <svg
              viewBox={`0 0 ${curveSvg.w} ${curveSvg.h}`}
              className="h-44 w-full"
              role="img"
              aria-label="Master parametric EQ curve"
            >
              <defs>
                <linearGradient id="engEqFill" x1="0" x2="0" y1="0" y2="1">
                  <stop offset="0%" stopColor="#269FD6" stopOpacity="0.3" />
                  <stop offset="100%" stopColor="#269FD6" stopOpacity="0.01" />
                </linearGradient>
              </defs>
              {[-12, -6, 0, 6, 12].map((db) => {
                const y =
                  curveSvg.h * 0.5 - (db / 16) * (curveSvg.h * 0.44);
                return (
                  <g key={db}>
                    <line
                      x1="0"
                      x2={curveSvg.w}
                      y1={y}
                      y2={y}
                      stroke={db === 0 ? "#384152" : "#191E28"}
                      strokeWidth={db === 0 ? 1 : 0.75}
                    />
                    <text
                      x="6"
                      y={y - 3}
                      fill="#626B79"
                      fontSize="9"
                      fontFamily="Inter, sans-serif"
                    >
                      {db > 0 ? `+${db}` : db} dB
                    </text>
                  </g>
                );
              })}
              <path d={curveSvg.fill} fill="url(#engEqFill)" />
              <path
                d={curveSvg.d}
                fill="none"
                stroke="#269FD6"
                strokeWidth="2.2"
                strokeLinecap="round"
              />
            </svg>
          </div>

          <div className="grid grid-cols-2 gap-3 sm:grid-cols-5 lg:grid-cols-10">
            {[31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000].map(
              (freq, i) => (
                <div
                  key={freq}
                  className="flex flex-col items-center gap-2 rounded-[6px] border border-[#272D38] bg-[#191E28] p-2.5"
                >
                  <span className="text-[11px] font-medium tabular-nums text-[#F1F2F5]">
                    {formatFreq(freq)}
                  </span>
                  <span className="text-[11px] tabular-nums text-[#269FD6]">
                    {params.eqBands[i] >= 0 ? "+" : ""}
                    {params.eqBands[i].toFixed(1)}
                  </span>
                  <input
                    type="range"
                    min={-12}
                    max={12}
                    step={0.25}
                    value={params.eqBands[i]}
                    onChange={(e) =>
                      setBand(i, Number(e.target.value), params.eqQ[i])
                    }
                    aria-label={`${formatFreq(freq)} Hz gain`}
                    className="sv-slider h-24 w-1 cursor-pointer [writing-mode:vertical-lr] [direction:rtl]"
                  />
                  <div className="w-full space-y-1 border-t border-[#272D38] pt-2">
                    <div className="flex items-center justify-between text-[10px] tabular-nums text-[#626B79]">
                      <span>Q</span>
                      <span>{params.eqQ[i].toFixed(2)}</span>
                    </div>
                    <input
                      type="range"
                      min={0.3}
                      max={6}
                      step={0.05}
                      value={params.eqQ[i]}
                      onChange={(e) =>
                        setBand(i, params.eqBands[i], Number(e.target.value))
                      }
                      aria-label={`${formatFreq(freq)} Hz Q`}
                      className="sv-slider w-full"
                    />
                    {(Math.abs(params.eqBands[i]) > 0.05 ||
                      Math.abs(params.eqQ[i] - 1) > 0.02) && (
                      <button
                        type="button"
                        onClick={() => setBand(i, 0, 1)}
                        className="w-full pt-0.5 text-center text-[10px] text-[#626B79] hover:text-[#269FD6]"
                      >
                        Reset
                      </button>
                    )}
                  </div>
                </div>
              )
            )}
          </div>
        </section>
      )}

      {/* Tab 2: Mixing Console */}
      {tab === "console" && (
        <section className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Input &amp; Tone Shaping
              </h2>
              <button
                type="button"
                onClick={() =>
                  onChangeParams({
                    ...params,
                    mode: "engineer",
                    preampDb: 0,
                    vocalHpfHz: 0,
                    bassShelfDb: 0,
                    vocalPresenceDb: 0,
                    spatialAirDb: 0,
                  })
                }
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2 py-1 text-[11px] text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset
              </button>
            </div>
            <ParamSlider
              label="Preamp Trim"
              value={params.preampDb}
              defaultValue={0}
              min={-12}
              max={12}
              step={0.25}
              display={`${params.preampDb >= 0 ? "+" : ""}${params.preampDb.toFixed(2)} dB`}
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", preampDb: v })
              }
            />
            <ParamSlider
              label="Rumble High-Pass Filter"
              value={params.vocalHpfHz}
              defaultValue={0}
              min={0}
              max={200}
              step={2}
              display={
                params.vocalHpfHz < 20
                  ? "Off"
                  : `${Math.round(params.vocalHpfHz)} Hz`
              }
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", vocalHpfHz: v })
              }
            />
            <ParamSlider
              label="Sub / Bass Shelf (95 Hz)"
              value={params.bassShelfDb}
              defaultValue={0}
              min={-12}
              max={12}
              step={0.25}
              display={`${params.bassShelfDb >= 0 ? "+" : ""}${params.bassShelfDb.toFixed(2)} dB`}
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", bassShelfDb: v })
              }
            />
            <ParamSlider
              label="Vocal Presence (2.2 kHz)"
              value={params.vocalPresenceDb}
              defaultValue={0}
              min={-12}
              max={12}
              step={0.25}
              display={`${params.vocalPresenceDb >= 0 ? "+" : ""}${params.vocalPresenceDb.toFixed(2)} dB`}
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  vocalPresenceDb: v,
                })
              }
            />
            <ParamSlider
              label="Air Shelf (10 kHz+)"
              value={params.spatialAirDb}
              defaultValue={0}
              min={-12}
              max={12}
              step={0.25}
              display={`${params.spatialAirDb >= 0 ? "+" : ""}${params.spatialAirDb.toFixed(2)} dB`}
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  spatialAirDb: v,
                })
              }
            />
          </div>

          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Stereo Field &amp; Output Bus
              </h2>
              <button
                type="button"
                onClick={() =>
                  onChangeParams({
                    ...params,
                    mode: "engineer",
                    stereoWidth: 1,
                    balance: 0,
                    gainDb: 0,
                    limiterCeilingDb: -0.2,
                  })
                }
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2 py-1 text-[11px] text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset
              </button>
            </div>
            <ParamSlider
              label="Stereo Width (M/S)"
              value={params.stereoWidth}
              defaultValue={1}
              min={0}
              max={2}
              step={0.02}
              display={`${Math.round(params.stereoWidth * 100)}%`}
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", stereoWidth: v })
              }
            />
            <ParamSlider
              label="Stereo Balance"
              value={params.balance}
              defaultValue={0}
              min={-1}
              max={1}
              step={0.02}
              display={
                Math.abs(params.balance) < 0.02
                  ? "Center"
                  : params.balance < 0
                  ? `L ${Math.round(Math.abs(params.balance) * 100)}%`
                  : `R ${Math.round(params.balance * 100)}%`
              }
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", balance: v })
              }
            />
            <ParamSlider
              label="Master Output Gain"
              value={params.gainDb}
              defaultValue={0}
              min={-12}
              max={12}
              step={0.25}
              display={`${params.gainDb >= 0 ? "+" : ""}${params.gainDb.toFixed(2)} dB`}
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", gainDb: v })
              }
            />
            <ParamSlider
              label="Soft-Clip Limiter Ceiling"
              value={params.limiterCeilingDb}
              defaultValue={-0.2}
              min={-12}
              max={-0.1}
              step={0.1}
              display={`${params.limiterCeilingDb.toFixed(1)} dBFS`}
              rose
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  limiterCeilingDb: v,
                })
              }
            />
          </div>
        </section>
      )}

      {/* Tab 3: Dual-Deck DJ Tuner */}
      {tab === "dj" && (
        <section className="space-y-5 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Dual-Deck DJ Tuner
              </h2>
              <p className="mt-0.5 text-xs text-[#9299A6]">
                Manual crossfader curve, LR4 bass-swap crossover (100–350 Hz),
                independent deck gains, and ±8% WSOLA tempo nudge.
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => onChangeDj(createDefaultDjControls())}
                className="flex items-center gap-1 rounded-full border border-[#272D38] bg-[#191E28] px-3 py-1 text-xs font-medium text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset DJ Deck
              </button>
              <button
                type="button"
                onClick={() =>
                  onChangeDj({
                    ...djControls,
                    manualActive: !djControls.manualActive,
                  })
                }
                className={`rounded-full px-3.5 py-1 text-xs font-semibold transition-colors ${
                  djControls.manualActive
                    ? "bg-[#269FD6] text-[#07080B]"
                    : "border border-[#272D38] bg-[#191E28] text-[#9299A6]"
                }`}
              >
                {djControls.manualActive ? "Manual Override ON" : "AutoMix Active"}
              </button>
              <button
                type="button"
                onClick={() =>
                  onChangeDj({
                    ...djControls,
                    manualActive: true,
                    bassSwapEnabled: !djControls.bassSwapEnabled,
                  })
                }
                className={`rounded-full px-3.5 py-1 text-xs font-semibold transition-colors ${
                  djControls.bassSwapEnabled
                    ? "bg-[#FF3D87]/20 text-[#FF3D87] ring-1 ring-[#FF3D87]/40"
                    : "border border-[#272D38] bg-[#191E28] text-[#9299A6]"
                }`}
              >
                Bass-Swap: {djControls.bassSwapEnabled ? "ON" : "OFF"}
              </button>
            </div>
          </div>

          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            {/* Deck A */}
            <div className="space-y-3 rounded-[8px] border border-[#272D38] bg-[#191E28] p-4">
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold uppercase tracking-wider text-[#269FD6]">
                  Deck A
                </span>
                <span className="text-xs tabular-nums text-[#9299A6]">
                  {playback.bpm ? `${playback.bpm.toFixed(1)} BPM` : "No BPM"}
                </span>
              </div>
              <div className="truncate text-sm font-medium text-[#F1F2F5]">
                {playback.track?.title ?? "No track loaded"}
              </div>
              <ParamSlider
                label="Deck A Gain"
                value={djControls.deckAGain}
                defaultValue={1}
                min={0}
                max={1.5}
                step={0.02}
                display={`${Math.round(djControls.deckAGain * 100)}%`}
                onChange={(v) =>
                  onChangeDj({ ...djControls, manualActive: true, deckAGain: v })
                }
              />
            </div>

            {/* Deck B */}
            <div className="space-y-3 rounded-[8px] border border-[#272D38] bg-[#191E28] p-4">
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold uppercase tracking-wider text-[#FF3D87]">
                  Deck B
                </span>
                <span className="text-xs text-[#9299A6]">
                  {playback.isMixing ? "Blending" : "Queued / Standby"}
                </span>
              </div>
              <div className="truncate text-sm font-medium text-[#F1F2F5]">
                {playback.queue[playback.queueIndex + 1]?.title ??
                  "Awaiting next track"}
              </div>
              <ParamSlider
                label="Deck B Gain"
                value={djControls.deckBGain}
                defaultValue={1}
                min={0}
                max={1.5}
                step={0.02}
                display={`${Math.round(djControls.deckBGain * 100)}%`}
                rose
                onChange={(v) =>
                  onChangeDj({ ...djControls, manualActive: true, deckBGain: v })
                }
              />
            </div>
          </div>

          {/* Center Crossfader + Bass-Swap Crossover + Tempo Nudge */}
          <div className="grid grid-cols-1 gap-4 rounded-[8px] border border-[#272D38] bg-[#0C0E13] p-4 md:grid-cols-3">
            <ParamSlider
              label="Crossfader (A ↔ B)"
              value={djControls.crossfade}
              defaultValue={0}
              min={0}
              max={1}
              step={0.01}
              display={
                djControls.crossfade < 0.05
                  ? "Deck A"
                  : djControls.crossfade > 0.95
                  ? "Deck B"
                  : `${Math.round((1 - djControls.crossfade) * 100)} / ${Math.round(djControls.crossfade * 100)}`
              }
              onChange={(v) =>
                onChangeDj({ ...djControls, manualActive: true, crossfade: v })
              }
            />
            <ParamSlider
              label="LR4 Bass-Swap Hz"
              value={djControls.bassSwapHz}
              defaultValue={200}
              min={100}
              max={350}
              step={5}
              display={`${Math.round(djControls.bassSwapHz)} Hz`}
              rose
              onChange={(v) =>
                onChangeDj({
                  ...djControls,
                  manualActive: true,
                  bassSwapHz: v,
                })
              }
            />
            <div className="space-y-1.5">
              <ParamSlider
                label="Pitch / Tempo Nudge"
                value={djControls.tempoNudge}
                defaultValue={0}
                min={-0.08}
                max={0.08}
                step={0.0025}
                display={`${djControls.tempoNudge >= 0 ? "+" : ""}${(djControls.tempoNudge * 100).toFixed(2)}%`}
                onChange={(v) =>
                  onChangeDj({
                    ...djControls,
                    manualActive: true,
                    tempoNudge: v,
                  })
                }
              />
              <button
                type="button"
                onClick={() => onChangeDj({ ...djControls, tempoNudge: 0 })}
                className="text-[11px] text-[#269FD6] hover:underline"
              >
                Zero pitch
              </button>
            </div>
          </div>
        </section>
      )}

      {/* Tab 4: Effects Rack (live Dynamics Compressor + Tape Saturation + Limiter) */}
      {tab === "fx" && (
        <section className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Stereo-Linked Dynamics Compressor
              </h2>
              <button
                type="button"
                onClick={() =>
                  onChangeParams({
                    ...params,
                    mode: "engineer",
                    compThresholdDb: -18,
                    compRatio: 1,
                    compAttackMs: 10,
                    compReleaseMs: 120,
                  })
                }
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2 py-1 text-[11px] text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset
              </button>
            </div>
            <ParamSlider
              label="Threshold"
              value={params.compThresholdDb}
              defaultValue={-18}
              min={-48}
              max={0}
              step={0.5}
              display={`${params.compThresholdDb.toFixed(1)} dB`}
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  compThresholdDb: v,
                })
              }
            />
            <ParamSlider
              label="Ratio"
              value={params.compRatio}
              defaultValue={1}
              min={1}
              max={12}
              step={0.1}
              display={
                params.compRatio <= 1.05
                  ? "Bypass (1:1)"
                  : `${params.compRatio.toFixed(1)}:1`
              }
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", compRatio: v })
              }
            />
            <ParamSlider
              label="Attack"
              value={params.compAttackMs}
              defaultValue={10}
              min={1}
              max={150}
              step={1}
              display={`${Math.round(params.compAttackMs)} ms`}
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  compAttackMs: v,
                })
              }
            />
            <ParamSlider
              label="Release"
              value={params.compReleaseMs}
              defaultValue={120}
              min={10}
              max={600}
              step={5}
              display={`${Math.round(params.compReleaseMs)} ms`}
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  compReleaseMs: v,
                })
              }
            />
          </div>

          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold text-[#F1F2F5]">
                Analog Saturation &amp; Safety Limiter
              </h2>
              <button
                type="button"
                onClick={() =>
                  onChangeParams({
                    ...params,
                    mode: "engineer",
                    tapeDrive: 0,
                    limiterCeilingDb: -0.2,
                  })
                }
                className="flex items-center gap-1 rounded-[5px] border border-[#272D38] bg-[#191E28] px-2 py-1 text-[11px] text-[#9299A6] hover:text-[#F1F2F5]"
              >
                <RotateCcw className="h-3 w-3" />
                Reset
              </button>
            </div>
            <ParamSlider
              label="Soft Tape Saturation"
              value={params.tapeDrive}
              defaultValue={0}
              min={0}
              max={1.2}
              step={0.02}
              display={
                params.tapeDrive < 0.01
                  ? "Off"
                  : `${Math.round(params.tapeDrive * 100)}%`
              }
              onChange={(v) =>
                onChangeParams({ ...params, mode: "engineer", tapeDrive: v })
              }
            />
            <ParamSlider
              label="Ceiling Limiter"
              value={params.limiterCeilingDb}
              defaultValue={-0.2}
              min={-12}
              max={-0.1}
              step={0.1}
              display={`${params.limiterCeilingDb.toFixed(1)} dBFS`}
              rose
              onChange={(v) =>
                onChangeParams({
                  ...params,
                  mode: "engineer",
                  limiterCeilingDb: v,
                })
              }
            />
            <div className="rounded-[6px] border border-[#272D38] bg-[#0C0E13] p-3 text-xs leading-relaxed text-[#626B79]">
              Reverb and Delay racks from the Stitch visual reference are not
              yet implemented in <code className="text-[#9299A6]">sanjevibe-core</code>{" "}
              and are omitted here so every control maps strictly to live audio
              DSP.
            </div>
          </div>
        </section>
      )}

      {/* Tab 5: Sound Analysis (isolated live RMS + beat pulse telemetry) */}
      {tab === "analysis" && (
        <LiveAnalysisMeters
          bpm={playback.bpm}
          beatConfidence={playback.beatConfidence}
        />
      )}

      {/* Tab 6: Master Control & Studio Presets CRUD */}
      {tab === "master" && (
        <section className="grid grid-cols-1 gap-4 lg:grid-cols-3">
          <div className="space-y-4 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
            <h2 className="text-sm font-semibold text-[#F1F2F5]">
              Save Current Chain as Studio Preset
            </h2>
            <input
              type="text"
              value={saveName}
              onChange={(e) => setSaveName(e.target.value)}
              placeholder="Preset name (e.g. Late Night Studio)"
              className="w-full rounded-[5px] border border-[#272D38] bg-[#07080B] px-3 py-2 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            />
            <textarea
              rows={2}
              value={saveDesc}
              onChange={(e) => setSaveDesc(e.target.value)}
              placeholder="Optional description..."
              className="w-full rounded-[5px] border border-[#272D38] bg-[#07080B] px-3 py-2 text-xs text-[#F1F2F5] placeholder-[#626B79] focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-[#269FD6]"
            />
            <button
              type="button"
              onClick={() => {
                const name = saveName.trim();
                if (!name) return;
                onSavePreset(
                  buildPresetPayload(
                    `custom-${Date.now()}`,
                    name,
                    saveDesc.trim() || "Custom Studio Preset"
                  )
                );
                setSaveName("");
                setSaveDesc("");
              }}
              className="flex w-full items-center justify-center gap-1.5 rounded-[5px] bg-[#269FD6] py-2 text-xs font-semibold text-[#07080B] hover:bg-[#3AB2E8]"
            >
              <Save className="h-3.5 w-3.5" />
              Save Studio Preset
            </button>
          </div>

          <div className="space-y-3 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5 lg:col-span-2">
            <h2 className="text-sm font-semibold text-[#F1F2F5]">
              All Studio Presets ({studioPresets.length})
            </h2>
            <div className="space-y-2">
              {studioPresets.map((p) => {
                const active = activePresetId === p.id;
                const draft = renameDrafts[p.id] ?? p.name;
                return (
                  <div
                    key={p.id}
                    className={`flex flex-wrap items-center justify-between gap-3 rounded-[8px] border p-3 ${
                      active
                        ? "border-[#269FD6]/60 bg-[#191E28]"
                        : "border-[#272D38] bg-[#0C0E13]"
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        {p.isBuiltin ? (
                          <span className="text-sm font-medium text-[#F1F2F5]">
                            {p.name}
                          </span>
                        ) : (
                          <input
                            type="text"
                            value={draft}
                            onChange={(e) =>
                              setRenameDrafts((prev) => ({
                                ...prev,
                                [p.id]: e.target.value,
                              }))
                            }
                            onBlur={() => {
                              const trimmed = draft.trim();
                              if (trimmed && trimmed !== p.name) {
                                onSavePreset({ ...p, name: trimmed });
                              }
                            }}
                            className="rounded border border-transparent bg-transparent px-1 py-0.5 text-sm font-medium text-[#F1F2F5] hover:border-[#272D38] focus:border-[#269FD6] focus:outline-none"
                          />
                        )}
                        <span className="rounded bg-[#191E28] px-1.5 py-0.5 text-[10px] text-[#626B79]">
                          {p.isBuiltin ? "Built-in" : "Custom"}
                        </span>
                      </div>
                      <p className="mt-0.5 truncate text-xs text-[#9299A6]">
                        {p.description}
                      </p>
                    </div>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => onApplyPreset(p.id)}
                        className={`rounded-[5px] px-3 py-1 text-xs font-medium ${
                          active
                            ? "bg-[#269FD6] text-[#07080B]"
                            : "border border-[#272D38] bg-[#191E28] text-[#F1F2F5] hover:border-[#269FD6]/50"
                        }`}
                      >
                        {active ? "Active" : "Apply"}
                      </button>
                      <button
                        type="button"
                        onClick={() => handleDuplicate(p)}
                        title="Duplicate as custom preset"
                        aria-label={`Duplicate ${p.name}`}
                        className="rounded-[5px] border border-[#272D38] bg-[#191E28] p-1.5 text-[#9299A6] hover:text-[#F1F2F5]"
                      >
                        <Copy className="h-3.5 w-3.5" />
                      </button>
                      {!p.isBuiltin && (
                        <button
                          type="button"
                          onClick={() => onDeletePreset(p.id)}
                          title="Delete custom preset"
                          aria-label={`Delete ${p.name}`}
                          className="rounded-[5px] border border-[#272D38] bg-[#191E28] p-1.5 text-[#9299A6] hover:text-[#EF4444]"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        </section>
      )}
    </div>
  );
});

const LiveAnalysisMeters = memo(function LiveAnalysisMeters({
  bpm,
  beatConfidence,
}: {
  bpm: number | null;
  beatConfidence: number;
}) {
  const { rmsAmplitude, beatPulse } = usePlaybackTelemetry();
  return (
    <section className="grid grid-cols-1 gap-4 lg:grid-cols-3">
      <div className="space-y-3 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
        <h2 className="text-sm font-semibold text-[#F1F2F5]">
          Live Output RMS
        </h2>
        <div className="text-3xl font-semibold tabular-nums text-[#269FD6]">
          {Math.round(rmsAmplitude * 100)}%
        </div>
        <div className="h-3 overflow-hidden rounded-full bg-[#191E28]">
          <div
            className="h-full bg-[#269FD6] transition-[width] duration-75"
            style={{
              width: `${Math.min(100, Math.round(rmsAmplitude * 100))}%`,
            }}
          />
        </div>
        <p className="text-xs text-[#626B79]">
          Measured lock-free inside the real-time cpal audio callback.
        </p>
      </div>

      <div className="space-y-3 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
        <h2 className="text-sm font-semibold text-[#F1F2F5]">
          Beat Pulse &amp; Tempo
        </h2>
        <div className="text-3xl font-semibold tabular-nums text-[#FF3D87]">
          {bpm ? `${bpm.toFixed(1)} BPM` : "—"}
        </div>
        <div className="h-3 overflow-hidden rounded-full bg-[#191E28]">
          <div
            className="h-full bg-[#FF3D87] transition-[width] duration-75"
            style={{
              width: `${Math.min(100, Math.round(beatPulse * 100))}%`,
            }}
          />
        </div>
        <p className="text-xs tabular-nums text-[#626B79]">
          Beat confidence: {Math.round(beatConfidence * 100)}%
        </p>
      </div>

      <div className="space-y-3 rounded-[10px] border border-[#272D38] bg-[#12151C] p-5">
        <h2 className="text-sm font-semibold text-[#F1F2F5]">
          Pending Analyzers
        </h2>
        <p className="text-xs leading-relaxed text-[#9299A6]">
          Real-time FFT 4096 spectrum, stereo vectorscope, and stereo waveform
          displays are not yet streamed from the Rust audio thread (deferred to
          keep the callback strictly lean and zero-allocation).
        </p>
      </div>
    </section>
  );
});

function ParamSlider({
  label,
  value,
  defaultValue,
  min,
  max,
  step,
  display,
  rose = false,
  onChange,
}: {
  label: string;
  value: number;
  defaultValue: number;
  min: number;
  max: number;
  step: number;
  display: string;
  rose?: boolean;
  onChange: (v: number) => void;
}) {
  const isModified = Math.abs(value - defaultValue) > 0.002;
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between text-xs">
        <span className="text-[#9299A6]">{label}</span>
        <div className="flex items-center gap-2">
          <span
            className={`tabular-nums ${
              rose ? "text-[#FF3D87]" : "text-[#F1F2F5]"
            }`}
          >
            {display}
          </span>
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
        className={`sv-slider w-full ${rose ? "sv-slider-rose" : ""}`}
      />
    </div>
  );
}
