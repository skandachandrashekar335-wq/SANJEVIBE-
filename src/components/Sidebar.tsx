import {
  Activity,
  Compass,
  Disc3,
  Download,
  Heart,
  Home,
  KeyRound,
  Library,
  ListMusic,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Sparkles,
  Upload,
} from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import type { FirebaseTasteUser } from "../lib/firebase";
import type {
  AuthDiagnostics,
  LocalAuthState,
  PlaylistRecord,
} from "../lib/sanjevibe-api";

export type NavTab =
  | "home"
  | "explore"
  | "search"
  | "library"
  | "liked"
  | "playlists"
  | "downloads"
  | "queue"
  | "mixer"
  | "modes"
  | "automix"
  | "settings"
  | "engineer";

interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  playlists: PlaylistRecord[];
  selectedPlaylistId: number | null;
  onSelectPlaylist: (id: number) => void;
  onCreatePlaylist: (name: string) => void;
  onOpenExternalDisplay: () => void;
  onExportBackup: () => void;
  onImportBackup: (json: string) => void;
  onOpenCsvImport?: () => void;
  authState: LocalAuthState;
  authDiagnostics: AuthDiagnostics | null;
  firebaseUser: FirebaseTasteUser | null;
  onOpenAuthModal: () => void;
  hasActivePreset: boolean;
}

export const Sidebar = memo(function Sidebar({
  activeTab,
  onSelectTab,
  playlists,
  selectedPlaylistId,
  onSelectPlaylist,
  onCreatePlaylist,
  onOpenExternalDisplay,
  onExportBackup,
  onImportBackup,
  onOpenCsvImport,
  authState: _authState,
  authDiagnostics,
  firebaseUser,
  onOpenAuthModal,
  hasActivePreset,
}: SidebarProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem("sv_sidebar_collapsed");
      if (saved !== null) return saved === "1";
      return typeof window !== "undefined" && window.innerWidth < 768;
    } catch {
      return false;
    }
  });
  const [width, setWidth] = useState<number>(() => {
    try {
      const saved = Number(localStorage.getItem("sv_sidebar_width"));
      return Number.isFinite(saved) && saved >= 192 && saved <= 340 ? saved : 240;
    } catch {
      return 240;
    }
  });
  const resizingRef = useRef(false);

  useEffect(() => {
    try {
      localStorage.setItem("sv_sidebar_collapsed", collapsed ? "1" : "0");
    } catch {
      // ignore storage errors
    }
  }, [collapsed]);

  useEffect(() => {
    try {
      localStorage.setItem("sv_sidebar_width", String(width));
    } catch {
      // ignore storage errors
    }
  }, [width]);

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      if (!resizingRef.current) return;
      const next = Math.min(340, Math.max(192, e.clientX));
      setWidth(next);
    };
    const onUp = () => {
      resizingRef.current = false;
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, []);

  const primaryNav: { id: NavTab; label: string; icon: typeof Home }[] = [
    { id: "home", label: "Home", icon: Home },
    { id: "explore", label: "Explore", icon: Compass },
    { id: "search", label: "Search", icon: Search },
  ];

  const libraryNav: { id: NavTab; label: string; icon: typeof Library }[] = [
    { id: "library", label: "Your Library", icon: Library },
    { id: "liked", label: "Liked Songs", icon: Heart },
    { id: "playlists", label: "Playlists", icon: ListMusic },
    { id: "downloads", label: "Downloads", icon: Download },
  ];

  const audioNav: { id: NavTab; label: string; icon: typeof SlidersHorizontal }[] = [
    { id: "mixer", label: "Custom Mixer", icon: SlidersHorizontal },
    { id: "modes", label: "Audio Modes", icon: Sparkles },
    { id: "automix", label: "AutoMix", icon: Activity },
  ];

  const renderNavBtn = (item: { id: NavTab; label: string; icon: typeof Home }) => {
    const Icon = item.icon;
    const active = selectedPlaylistId === null && activeTab === item.id;
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => onSelectTab(item.id)}
        className={`flex w-full items-center gap-3 rounded-[5px] px-3 py-2 text-[13px] font-medium transition-colors ${
          active
            ? "bg-[#202633] text-[#269FD6]"
            : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
        }`}
      >
        <Icon
          className={`h-4 w-4 shrink-0 ${
            active ? "text-[#269FD6]" : "text-[#9299A6]"
          }`}
        />
        <span className={`truncate ${collapsed ? "hidden" : ""}`}>{item.label}</span>
        {!collapsed && item.id === "mixer" && hasActivePreset && (
          <span
            title="Studio Preset Active"
            className="ml-auto h-1.5 w-1.5 rounded-full bg-[#269FD6]"
          />
        )}
      </button>
    );
  };

  return (
    <aside
      style={{ width: collapsed ? 64 : width }}
      className="relative flex h-full shrink-0 flex-col border-r border-[#272D38] bg-[#0C0E13] transition-[width] duration-150"
    >
      {/* Brand header */}
      <div
        className={`flex h-16 shrink-0 items-center border-b border-[#272D38] ${
          collapsed ? "justify-center px-2" : "justify-between px-4"
        }`}
      >
        {!collapsed && (
          <button
            type="button"
            onClick={() => onSelectTab("home")}
            className="flex items-center gap-2.5 text-left"
          >
            <img
              src="/logo.png"
              alt="SanjeVibe"
              className="h-8 w-8 rounded-full object-cover ring-1 ring-[#272D38]"
            />
            <span className="font-display text-[15px] font-semibold tracking-tight text-[#F1F2F5]">
              SanjeVibe
            </span>
          </button>
        )}
        <button
          type="button"
          onClick={() => setCollapsed((c) => !c)}
          aria-label={collapsed ? "Expand Your Library" : "Collapse Your Library"}
          title={collapsed ? "Expand sidebar" : "Collapse sidebar"}
          className="rounded-[5px] p-1.5 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
        >
          {collapsed ? (
            <PanelLeftOpen className="h-4 w-4" />
          ) : (
            <PanelLeftClose className="h-4 w-4" />
          )}
        </button>
      </div>

      {/* Scrollable navigation groups */}
      <div className={`min-h-0 flex-1 space-y-5 overflow-y-auto py-4 ${collapsed ? "px-2" : "px-3"}`}>
        <nav className="space-y-0.5">{primaryNav.map(renderNavBtn)}</nav>

        <div>
          {!collapsed && (
            <h3 className="mb-1.5 px-2.5 text-[11px] font-semibold uppercase tracking-wider text-[#626B79]">
              Library
            </h3>
          )}
          <nav className="space-y-0.5">{libraryNav.map(renderNavBtn)}</nav>
        </div>

        <div>
          {!collapsed && (
            <h3 className="mb-1.5 px-2.5 text-[11px] font-semibold uppercase tracking-wider text-[#626B79]">
              Audio &amp; Mix
            </h3>
          )}
          <nav className="space-y-0.5">{audioNav.map(renderNavBtn)}</nav>
        </div>

        {/* User playlists quick list */}
        {!collapsed && (
        <div>
          <div className="mb-1.5 flex items-center justify-between px-2.5">
            <h3 className="text-[11px] font-semibold uppercase tracking-wider text-[#626B79]">
              My Playlists
            </h3>
            <button
              type="button"
              onClick={() => {
                const name = window.prompt("New playlist name:");
                if (name && name.trim()) onCreatePlaylist(name.trim());
              }}
              aria-label="Create playlist"
              className="rounded p-0.5 text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
            >
              <Plus className="h-3.5 w-3.5" />
            </button>
          </div>
          {playlists.length === 0 ? (
            <p className="px-2.5 py-1 text-xs text-[#626B79]">No playlists yet</p>
          ) : (
            <div className="space-y-0.5">
              {playlists.map((pl) => {
                const active = selectedPlaylistId === pl.id;
                return (
                  <button
                    key={pl.id}
                    type="button"
                    onClick={() => onSelectPlaylist(pl.id)}
                    className={`flex w-full items-center justify-between rounded-[5px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors ${
                      active
                        ? "bg-[#202633] text-[#F1F2F5]"
                        : "text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
                    }`}
                  >
                    <span className="truncate">{pl.name}</span>
                    <span className="ml-2 text-[11px] tabular-nums text-[#626B79]">
                      {pl.trackIds.length}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </div>
        )}
      </div>

      {/* Bottom utilities */}
      <div className="shrink-0 space-y-1 border-t border-[#272D38] p-3">
        <button
          type="button"
          onClick={onOpenExternalDisplay}
          title="Vinyl Display"
          className="flex w-full items-center gap-2.5 rounded-[5px] px-2.5 py-1.5 text-[12.5px] font-medium text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#269FD6]"
        >
          <Disc3 className="h-4 w-4 shrink-0" />
          {!collapsed && <span className="truncate">Vinyl Display</span>}
        </button>

        {!collapsed && (
        <div className="flex gap-1">
          <button
            type="button"
            onClick={onExportBackup}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] py-1.5 text-[11.5px] text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <Download className="h-3.5 w-3.5" />
            Export
          </button>
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-[5px] border border-[#272D38] bg-[#12151C] py-1.5 text-[11.5px] text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <Upload className="h-3.5 w-3.5" />
            Import
          </button>
          {onOpenCsvImport && (
            <button
              type="button"
              onClick={onOpenCsvImport}
              title="Import Spotify / CSV playlist"
              className="flex items-center justify-center rounded-[5px] border border-[#272D38] bg-[#12151C] px-2 py-1.5 text-[11px] font-medium text-[#269FD6] transition-colors hover:bg-[#191E28]"
            >
              CSV
            </button>
          )}
          <input
            ref={fileInputRef}
            type="file"
            accept="application/json"
            className="hidden"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (!file) return;
              void file.text().then((txt) => onImportBackup(txt));
              e.target.value = "";
            }}
          />
        </div>
        )}

        <div className="flex items-center gap-1 pt-0.5">
          {(() => {
            const ytValid = Boolean(
              authDiagnostics?.isSignedIn && authDiagnostics.sessionValid
            );
            const label = ytValid
              ? "YT Music Connected"
              : firebaseUser
              ? `${firebaseUser.displayName || firebaseUser.email || "Gmail"}`
              : "Guest Mode · Sign In";
            const initial = (
              authDiagnostics?.accountLabel ||
              firebaseUser?.displayName ||
              firebaseUser?.email ||
              "Y"
            )
              .trim()
              .charAt(0)
              .toUpperCase();
            return (
              <button
                type="button"
                onClick={onOpenAuthModal}
                title={
                  ytValid
                    ? `YT Music Connected (${authDiagnostics?.historyCount ?? 0} history · ${authDiagnostics?.likedSongsCount ?? 0} likes)`
                    : "Guest Mode — Not Synced. Click to connect YouTube Music."
                }
                className="flex min-w-0 flex-1 items-center gap-2 rounded-[5px] px-2 py-1.5 text-[12px] text-[#9299A6] transition-colors hover:bg-[#191E28] hover:text-[#F1F2F5]"
              >
                {ytValid ? (
                  <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-[#22C55E]/20 text-[9.5px] font-bold text-[#22C55E] ring-1 ring-[#22C55E]/40">
                    {initial}
                  </span>
                ) : (
                  <KeyRound
                    className={`h-3.5 w-3.5 shrink-0 ${
                      firebaseUser ? "text-[#F59E0B]" : "text-[#626B79]"
                    }`}
                  />
                )}
                {!collapsed && (
                  <span className={`truncate ${ytValid ? "text-[#F1F2F5]" : ""}`}>
                    {label}
                  </span>
                )}
              </button>
            );
          })()}
          <button
            type="button"
            onClick={() => onSelectTab("settings")}
            title="Settings"
            aria-label="Settings"
            className={`rounded-[5px] p-1.5 transition-colors ${
              activeTab === "settings"
                ? "bg-[#202633] text-[#269FD6]"
                : "text-[#626B79] hover:bg-[#191E28] hover:text-[#F1F2F5]"
            }`}
          >
            <Settings className="h-4 w-4" />
          </button>
        </div>
      </div>
          {!collapsed && (
          <div
            onPointerDown={() => {
              resizingRef.current = true;
            }}
            title="Drag to resize sidebar"
            className="absolute top-0 right-0 h-full w-1 cursor-col-resize hover:bg-[#269FD6]/40"
          />
          )}
    </aside>
  );
});
