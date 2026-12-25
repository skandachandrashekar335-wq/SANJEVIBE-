// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

import { CheckCircle2, LogOut, RefreshCw, Shield, X } from "lucide-react";
import type { FirebaseTasteUser } from "../lib/firebase";

interface AuthModalProps {
  open: boolean;
  firebaseUser: FirebaseTasteUser | null;
  firebaseSigningIn: boolean;
  ytMusicSignedIn?: boolean;
  ytMusicAccountLabel?: string | null;
  ytMusicSigningIn?: boolean;
  tasteSyncing: boolean;
  lastTasteSyncAt: string | null;
  authError: string | null;
  isTauri: boolean;
  onClose: () => void;
  onSignInYouTubeMusic?: () => void;
  onSignOutYouTubeMusic?: () => void;
  onSignInGoogle: () => void;
  onCancelSignIn: () => void;
  onSignOut: () => void;
  onSyncNow: () => void;
}

/**
 * Clean one-tap sign-in modal shared across Desktop and Mobile (< 768px).
 * Primary: Sign in with YouTube Music (in-app WebView cookie handoff straight to Rust Keychain / 0600 storage — zero manual cookie paste).
 * Optional secondary: Firebase Google Sign-In for cross-device DSP & settings sync.
 */
export function AuthModal({
  open,
  firebaseUser,
  firebaseSigningIn,
  ytMusicSignedIn = false,
  ytMusicAccountLabel = null,
  ytMusicSigningIn = false,
  tasteSyncing,
  lastTasteSyncAt,
  authError,
  isTauri,
  onClose,
  onSignInYouTubeMusic,
  onSignOutYouTubeMusic,
  onSignInGoogle,
  onCancelSignIn,
  onSignOut,
  onSyncNow,
}: AuthModalProps) {
  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="auth-dialog-title"
    >
      <div className="w-full max-w-md rounded-[14px] border border-[#272D38] bg-[#12151C] p-5 shadow-2xl">
        <div className="flex items-start justify-between gap-3 border-b border-[#272D38] pb-3.5">
          <div className="flex items-center gap-3">
            <img
              src="/logo.png"
              alt="SanjeVibe"
              className="h-9 w-9 rounded-full object-cover ring-1 ring-[#272D38]"
            />
            <div>
              <h2
                id="auth-dialog-title"
                className="font-display text-base font-semibold text-[#F1F2F5]"
              >
                {ytMusicSignedIn
                  ? "SanjeVibe Account"
                  : firebaseUser
                    ? "Connect YouTube Music"
                    : "Sign in to SanjeVibe"}
              </h2>
              <p className="text-xs text-[#9299A6]">
                {ytMusicSignedIn
                  ? "YouTube Music library & recommendations synced"
                  : firebaseUser
                    ? "Preferences backup active · YouTube Music not linked"
                    : "Sync your likes, history & recommendations"}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close sign-in dialog"
            className="rounded-full p-1.5 text-[#9299A6] hover:bg-[#191E28] hover:text-[#F1F2F5]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-4 flex items-start gap-2.5 rounded-[10px] border border-[#22C55E]/25 bg-[#22C55E]/5 px-3 py-2.5 text-[12px] leading-relaxed text-[#D1D5DB]">
          <Shield className="mt-0.5 h-4 w-4 shrink-0 text-[#22C55E]" />
          <p className="text-[#9299A6]">
            Your YouTube Music session stays strictly on-device (OS Keychain /
            app-private storage). Optional cloud sync backs up only EQ presets,
            language/era preferences, and SanjeVibe library metadata.
          </p>
        </div>

        <div className="mt-4 space-y-3">
          {/* Primary: One-tap YouTube Music Account Sign-In (History, Likes, Playlists & Exact Recs) */}
          {onSignInYouTubeMusic && (
            <div className="rounded-[10px] border border-[#272D38] bg-[#0C0E13] p-3">
              {ytMusicSignedIn ? (
                <div className="flex items-center justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <p className="flex items-center gap-1.5 text-xs font-semibold text-[#22C55E]">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      YouTube Music Connected
                    </p>
                    <p className="truncate text-[11px] text-[#9299A6]">
                      {ytMusicAccountLabel || "Pulling real history, likes & recs"}
                    </p>
                  </div>
                  {onSignOutYouTubeMusic && (
                    <button
                      type="button"
                      onClick={onSignOutYouTubeMusic}
                      className="rounded-[6px] border border-[#272D38] bg-[#191E28] px-3 py-1.5 text-[11px] font-medium text-[#F1F2F5] hover:border-[#EF4444]/50"
                    >
                      Disconnect
                    </button>
                  )}
                </div>
              ) : (
                <button
                  type="button"
                  disabled={ytMusicSigningIn || !isTauri}
                  onClick={onSignInYouTubeMusic}
                  className="flex min-h-[44px] w-full items-center justify-center gap-2 rounded-[8px] bg-[#269FD6] px-4 text-sm font-semibold text-[#07080B] transition-opacity hover:opacity-90 disabled:opacity-60"
                >
                  {ytMusicSigningIn
                    ? "Waiting for YouTube Music login…"
                    : "Connect YouTube Music"}
                </button>
              )}
              <p className="mt-2 text-[11px] leading-relaxed text-[#626B79]">
                Sync your Likes, History &amp; YouTube recommendations via
                Google&apos;s own sign-in page. Stored only in OS Keychain /
                app-private storage.
              </p>
            </div>
          )}

          {/* Secondary: Optional Cloud Preferences Sync (Firebase) */}
          <div className="rounded-[10px] border border-[#272D38]/70 bg-[#0C0E13]/60 p-3">
            <p className="mb-2 text-[11px] font-semibold uppercase tracking-wide text-[#9299A6]">
              Cloud Preferences Sync (Optional)
            </p>
            <p className="mb-2.5 text-[11px] leading-relaxed text-[#626B79]">
              Does not sync YouTube Music library or history — backs up EQ
              presets and taste preferences across devices.
            </p>

            {firebaseUser ? (
              <div className="space-y-2.5">
                <div className="flex items-center gap-3 rounded-[8px] border border-[#272D38] bg-[#12151C] p-2.5">
                  {firebaseUser.photoURL ? (
                    <img
                      src={firebaseUser.photoURL}
                      alt={firebaseUser.displayName ?? "Account"}
                      className="h-9 w-9 rounded-full object-cover"
                    />
                  ) : (
                    <span className="flex h-9 w-9 items-center justify-center rounded-full bg-[#191E28] text-xs font-semibold text-[#9299A6]">
                      {(firebaseUser.displayName || firebaseUser.email || "U")
                        .slice(0, 1)
                        .toUpperCase()}
                    </span>
                  )}
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-xs font-semibold text-[#F1F2F5]">
                      {firebaseUser.displayName ?? "Google Account"}
                    </p>
                    <p className="truncate text-[11px] text-[#9299A6]">
                      {firebaseUser.email}
                    </p>
                    {lastTasteSyncAt && (
                      <p className="mt-0.5 text-[10px] text-[#9299A6]">
                        Preferences backed up{" "}
                        {new Date(lastTasteSyncAt).toLocaleTimeString()}
                      </p>
                    )}
                  </div>
                </div>

                <div className="flex gap-2">
                  <button
                    type="button"
                    disabled={tasteSyncing || !isTauri}
                    onClick={onSyncNow}
                    className="inline-flex min-h-[38px] flex-1 items-center justify-center gap-2 rounded-[8px] border border-[#272D38] bg-[#191E28] px-3 text-xs font-medium text-[#F1F2F5] hover:border-[#269FD6]/50 disabled:opacity-50"
                  >
                    <RefreshCw
                      className={`h-3.5 w-3.5 ${tasteSyncing ? "animate-spin" : ""}`}
                    />
                    {tasteSyncing ? "Syncing…" : "Sync Now"}
                  </button>
                  <button
                    type="button"
                    onClick={onSignOut}
                    className="inline-flex min-h-[38px] items-center justify-center gap-1.5 rounded-[8px] border border-[#272D38] bg-[#191E28] px-3 text-xs font-medium text-[#F1F2F5] hover:border-[#EF4444]/50"
                  >
                    <LogOut className="h-3.5 w-3.5" />
                    Sign Out
                  </button>
                </div>
              </div>
            ) : (
              <div className="space-y-2">
                <button
                  type="button"
                  disabled={firebaseSigningIn}
                  onClick={onSignInGoogle}
                  className="flex min-h-[40px] w-full items-center justify-center gap-2.5 rounded-[8px] border border-[#272D38] bg-[#191E28] px-4 text-xs font-semibold text-[#F4F6F9] transition-colors hover:border-[#3B82F6]/50 disabled:opacity-60"
                >
                  {firebaseSigningIn
                    ? "Waiting for Google…"
                    : "Continue with Google (Preferences)"}
                </button>
                {firebaseSigningIn && (
                  <button
                    type="button"
                    onClick={onCancelSignIn}
                    className="min-h-[34px] w-full rounded-[8px] border border-[#272D38] text-xs text-[#9299A6] hover:text-[#F1F2F5]"
                  >
                    Cancel
                  </button>
                )}
              </div>
            )}
          </div>

          {authError && (
            <div className="rounded-[8px] border border-[#EF4444]/40 bg-[#1A1014] px-3 py-2 text-xs text-[#FCA5A5]">
              {authError}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
