import {
  Disc3,
  Download,
  KeyRound,
  Shield,
  Wrench,
} from "lucide-react";
import type { LocalAuthState } from "../lib/sanjevibe-api";

interface SettingsViewProps {
  authState: LocalAuthState;
  trackCount: number;
  downloadCount: number;
  playlistCount: number;
  onOpenAuthModal: () => void;
  onExportBackup: () => void;
  onOpenEngineerMode: () => void;
  onOpenExternalDisplay: () => void;
}

export function SettingsView({
  authState,
  trackCount,
  downloadCount,
  playlistCount,
  onOpenAuthModal,
  onExportBackup,
  onOpenEngineerMode,
  onOpenExternalDisplay,
}: SettingsViewProps) {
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
            SanjeVibe v0.1.0
          </h2>
          <p className="mt-0.5 text-sm text-[#9299A6]">
            Local-first Rust audio engine, privacy controls, and backup archives.
          </p>
        </div>
      </div>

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
            title="Optional Local Google Session"
            desc={
              authState.cookie
                ? `Connected locally as ${authState.accountName ?? "Local Session"}. Tokens stay strictly inside local SQLite.`
                : "Currently browsing in anonymous local guest mode. Zero tracking or telemetry."
            }
            actionLabel={authState.cookie ? "Manage" : "Connect"}
            onAction={onOpenAuthModal}
          />
          <SettingCard
            icon={Download}
            title="Backup & Restore (JSON)"
            desc={`${trackCount} tracks, ${playlistCount} playlists, and ${downloadCount} offline items indexed locally. Export a portable JSON archive compatible across platforms.`}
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
                  LyricsPlus/LRCLIB, and Google search suggestions. Zero
                  analytics, ads, or remote profiling.
                </p>
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}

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
