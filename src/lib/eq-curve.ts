import { ISO_EQ_FREQUENCIES, type EqBandConfig } from "./sanjevibe-api";

export interface EqCurvePoint {
  freqHz: number;
  db: number;
}

export function buildEqBandsFromArrays(gains: number[], qs?: number[]): EqBandConfig[] {
  return ISO_EQ_FREQUENCIES.map((freqHz, idx) => ({
    freqHz,
    q: qs?.[idx] ?? 1.0,
    gainDb: gains[idx] ?? 0.0,
    filterType: idx === 0 ? "lowShelf" : idx === 9 ? "highShelf" : "peaking",
    enabled: true,
  }));
}

export function formatFreq(hz: number): string {
  return hz >= 1000 ? `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)}k` : `${Math.round(hz)}`;
}
