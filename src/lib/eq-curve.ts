import { ISO_EQ_FREQUENCIES, type EqBandConfig } from "./sanjevibe-api";

export interface EqCurvePoint {
  freqHz: number;
  db: number;
}

/**
 * Computes exact analytic magnitude response (in dB) of the 10-band biquad EQ chain,
 * matching `crates/sanjevibe-core/src/dsp/biquad.rs` Direct Form II Transposed formulas.
 */
export function computeEqCurve(
  bands: EqBandConfig[],
  sampleRate = 48_000,
  numPoints = 128,
  preampDb = 0,
  extra?: {
    vocalHpfHz?: number;
    bassShelfDb?: number;
    vocalPresenceDb?: number;
    spatialAirDb?: number;
  }
): EqCurvePoint[] {
  const fMin = 20;
  const fMax = 20_000;
  const logMin = Math.log10(fMin);
  const logMax = Math.log10(fMax);

  const coeffsList: Array<[number, number, number, number, number]> = [];

  for (let i = 0; i < bands.length; i++) {
    const b = bands[i];
    if (!b || !b.enabled || Math.abs(b.gainDb) < 1e-4) continue;
    const fc = Math.max(10, Math.min(b.freqHz, sampleRate * 0.48));
    const q = Math.max(0.1, b.q);
    if (b.filterType === "lowShelf") {
      coeffsList.push(lowShelfCoeffs(sampleRate, fc, q, b.gainDb));
    } else if (b.filterType === "highShelf") {
      coeffsList.push(highShelfCoeffs(sampleRate, fc, q, b.gainDb));
    } else {
      coeffsList.push(peakingCoeffs(sampleRate, fc, q, b.gainDb));
    }
  }

  if (extra) {
    if (extra.vocalHpfHz && extra.vocalHpfHz >= 20) {
      coeffsList.push(highPassCoeffs(sampleRate, extra.vocalHpfHz, Math.SQRT1_2));
    }
    if (extra.bassShelfDb && Math.abs(extra.bassShelfDb) > 0.05) {
      coeffsList.push(lowShelfCoeffs(sampleRate, 95, Math.SQRT1_2, extra.bassShelfDb));
    }
    if (extra.vocalPresenceDb && Math.abs(extra.vocalPresenceDb) > 0.05) {
      coeffsList.push(peakingCoeffs(sampleRate, 2200, 0.7, extra.vocalPresenceDb));
    }
    if (extra.spatialAirDb && Math.abs(extra.spatialAirDb) > 0.05) {
      coeffsList.push(highShelfCoeffs(sampleRate, 10_000, Math.SQRT1_2, extra.spatialAirDb));
    }
  }

  const points: EqCurvePoint[] = [];
  for (let p = 0; p < numPoints; p++) {
    const freqHz = Math.pow(10, logMin + ((logMax - logMin) * p) / (numPoints - 1));
    let totalDb = preampDb;
    const w = (2 * Math.PI * freqHz) / sampleRate;
    const cosW = Math.cos(w);
    const sinW = Math.sin(w);
    const cos2W = Math.cos(2 * w);
    const sin2W = Math.sin(2 * w);

    for (const [b0, b1, b2, a1, a2] of coeffsList) {
      const numRe = b0 + b1 * cosW + b2 * cos2W;
      const numIm = -b1 * sinW - b2 * sin2W;
      const denRe = 1 + a1 * cosW + a2 * cos2W;
      const denIm = -a1 * sinW - a2 * sin2W;
      const numMag2 = numRe * numRe + numIm * numIm;
      const denMag2 = Math.max(denRe * denRe + denIm * denIm, 1e-24);
      totalDb += 10 * Math.log10(Math.max(numMag2 / denMag2, 1e-24));
    }
    points.push({ freqHz, db: Math.max(-18, Math.min(18, totalDb)) });
  }
  return points;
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

function normalize(
  b0: number,
  b1: number,
  b2: number,
  a0: number,
  a1: number,
  a2: number
): [number, number, number, number, number] {
  const inv = 1 / a0;
  return [b0 * inv, b1 * inv, b2 * inv, a1 * inv, a2 * inv];
}

function highPassCoeffs(sr: number, fc: number, q: number): [number, number, number, number, number] {
  const w0 = (2 * Math.PI * fc) / sr;
  const cosW0 = Math.cos(w0);
  const alpha = Math.sin(w0) / (2 * q);
  return normalize((1 + cosW0) * 0.5, -(1 + cosW0), (1 + cosW0) * 0.5, 1 + alpha, -2 * cosW0, 1 - alpha);
}

function peakingCoeffs(
  sr: number,
  fc: number,
  q: number,
  gainDb: number
): [number, number, number, number, number] {
  const a = Math.pow(10, gainDb / 40);
  const w0 = (2 * Math.PI * fc) / sr;
  const cosW0 = Math.cos(w0);
  const alpha = Math.sin(w0) / (2 * q);
  return normalize(1 + alpha * a, -2 * cosW0, 1 - alpha * a, 1 + alpha / a, -2 * cosW0, 1 - alpha / a);
}

function lowShelfCoeffs(
  sr: number,
  fc: number,
  q: number,
  gainDb: number
): [number, number, number, number, number] {
  const a = Math.pow(10, gainDb / 40);
  const w0 = (2 * Math.PI * fc) / sr;
  const cosW0 = Math.cos(w0);
  const twoSqrtAAlpha = 2 * Math.sqrt(a) * (Math.sin(w0) / (2 * q));
  return normalize(
    a * (a + 1 - (a - 1) * cosW0 + twoSqrtAAlpha),
    2 * a * (a - 1 - (a + 1) * cosW0),
    a * (a + 1 - (a - 1) * cosW0 - twoSqrtAAlpha),
    a + 1 + (a - 1) * cosW0 + twoSqrtAAlpha,
    -2 * (a - 1 + (a + 1) * cosW0),
    a + 1 + (a - 1) * cosW0 - twoSqrtAAlpha
  );
}

function highShelfCoeffs(
  sr: number,
  fc: number,
  q: number,
  gainDb: number
): [number, number, number, number, number] {
  const a = Math.pow(10, gainDb / 40);
  const w0 = (2 * Math.PI * fc) / sr;
  const cosW0 = Math.cos(w0);
  const twoSqrtAAlpha = 2 * Math.sqrt(a) * (Math.sin(w0) / (2 * q));
  return normalize(
    a * (a + 1 + (a - 1) * cosW0 + twoSqrtAAlpha),
    -2 * a * (a - 1 + (a + 1) * cosW0),
    a * (a + 1 + (a - 1) * cosW0 - twoSqrtAAlpha),
    a + 1 - (a - 1) * cosW0 + twoSqrtAAlpha,
    2 * (a - 1 - (a + 1) * cosW0),
    a + 1 - (a - 1) * cosW0 - twoSqrtAAlpha
  );
}
