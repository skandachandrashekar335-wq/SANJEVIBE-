import {
  ISO_EQ_FREQUENCIES,
  type DjDeckControls,
  type EngineerParams,
  type MixerConfig,
} from "./sanjevibe-api";

export const DEFAULT_VOLUME = 1;

export function createDefaultMixerConfig(): MixerConfig {
  return {
    presetName: "Flat Reference",
    preampDb: 0,
    gainDb: 0,
    stereoWidth: 1,
    balance: 0,
    bands: ISO_EQ_FREQUENCIES.map((freqHz, idx) => ({
      freqHz,
      q: 1,
      gainDb: 0,
      filterType:
        idx === 0 ? "lowShelf" : idx === 9 ? "highShelf" : "peaking",
      enabled: true,
    })),
    audioMode: "standard",
    automixEnabled: true,
  };
}

export function createDefaultEngineerParams(): EngineerParams {
  return {
    eqBands: Array(10).fill(0) as number[],
    eqQ: Array(10).fill(1) as number[],
    preampDb: 0,
    gainDb: 0,
    stereoWidth: 1,
    balance: 0,
    bassShelfDb: 0,
    vocalPresenceDb: 0,
    vocalHpfHz: 0,
    spatialAirDb: 0,
    tapeDrive: 0,
    compThresholdDb: -18,
    compRatio: 1,
    compAttackMs: 10,
    compReleaseMs: 120,
    limiterCeilingDb: -0.2,
    crossfadeSec: 8,
    bassSwapHz: 200,
    automixEnabled: true,
    mode: "standard",
  };
}

export function createDefaultDjControls(): DjDeckControls {
  return {
    manualActive: false,
    deckAGain: 1,
    deckBGain: 1,
    crossfade: 0,
    bassSwapHz: 200,
    bassSwapEnabled: true,
    tempoNudge: 0,
  };
}

export const INITIAL_MIXER: MixerConfig = createDefaultMixerConfig();
export const INITIAL_ENGINEER: EngineerParams = createDefaultEngineerParams();
export const INITIAL_DJ: DjDeckControls = createDefaultDjControls();
