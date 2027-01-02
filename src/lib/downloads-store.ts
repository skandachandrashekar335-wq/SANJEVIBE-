import { useSyncExternalStore } from "react";
import type {
  DownloadProgressEvent,
  DownloadRecord,
  DownloadStatus,
} from "./sanjevibe-api";

export interface DownloadEntry {
  status: DownloadStatus;
  bytesDownloaded: number;
  totalBytes: number;
  record: DownloadRecord | null;
  error: string | null;
}

interface DownloadsSnapshot {
  records: DownloadRecord[];
  byId: Map<string, DownloadEntry>;
  downloadedIds: Set<string>;
  totalBytes: number;
}

let state: DownloadsSnapshot = {
  records: [],
  byId: new Map(),
  downloadedIds: new Set(),
  totalBytes: 0,
};

const listeners = new Set<() => void>();

function notify() {
  for (const fn of listeners) fn();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function rebuildFromRecords(records: DownloadRecord[], preserveActive = true) {
  const byId = new Map<string, DownloadEntry>();
  const downloadedIds = new Set<string>();
  let totalBytes = 0;

  if (preserveActive) {
    for (const [id, entry] of state.byId.entries()) {
      if (entry.status === "queued" || entry.status === "downloading") {
        byId.set(id, entry);
      }
    }
  }

  for (const rec of records) {
    const id = rec.song.id;
    downloadedIds.add(id);
    totalBytes += rec.byteSize;
    byId.set(id, {
      status: "completed",
      bytesDownloaded: rec.byteSize,
      totalBytes: rec.byteSize,
      record: rec,
      error: null,
    });
  }

  state = { records, byId, downloadedIds, totalBytes };
  notify();
}

export function setDownloadRecords(records: DownloadRecord[]) {
  rebuildFromRecords(records, true);
}

export function upsertDownloadRecord(record: DownloadRecord) {
  const nextRecords = [
    record,
    ...state.records.filter((r) => r.song.id !== record.song.id),
  ];
  rebuildFromRecords(nextRecords, true);
}

export function removeDownloadFromStore(videoId: string) {
  const nextRecords = state.records.filter((r) => r.song.id !== videoId);
  const byId = new Map(state.byId);
  byId.delete(videoId);
  const downloadedIds = new Set(state.downloadedIds);
  downloadedIds.delete(videoId);
  const totalBytes = nextRecords.reduce((acc, r) => acc + r.byteSize, 0);
  state = { records: nextRecords, byId, downloadedIds, totalBytes };
  notify();
}

export function publishDownloadProgress(ev: DownloadProgressEvent) {
  const byId = new Map(state.byId);
  const prev = byId.get(ev.videoId);
  byId.set(ev.videoId, {
    status: ev.status,
    bytesDownloaded: ev.bytesDownloaded,
    totalBytes: ev.totalBytes,
    record: ev.status === "completed" ? prev?.record ?? null : null,
    error: ev.error,
  });
  state = { ...state, byId };
  notify();
}

const EMPTY_ENTRY: DownloadEntry | null = null;

export function useDownloadEntry(videoId: string | null | undefined): DownloadEntry | null {
  return useSyncExternalStore(
    subscribe,
    () => (videoId ? state.byId.get(videoId) ?? EMPTY_ENTRY : EMPTY_ENTRY),
    () => EMPTY_ENTRY
  );
}

export function getDownloadSnapshot(): DownloadsSnapshot {
  return state;
}

export function useDownloadStore(): DownloadsSnapshot {
  return useSyncExternalStore(
    subscribe,
    () => state,
    () => state
  );
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value >= 100 || idx === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}
