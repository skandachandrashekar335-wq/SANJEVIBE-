import { invoke } from "@tauri-apps/api/core";
import { initializeApp, type FirebaseApp } from "firebase/app";
import {
  getAuth,
  getRedirectResult,
  GoogleAuthProvider,
  onAuthStateChanged,
  signInWithCredential,
  signInWithPopup,
  signInWithRedirect,
  signOut,
  type Auth,
  type User,
} from "firebase/auth";
import {
  deleteDoc,
  doc,
  getDoc,
  getFirestore,
  setDoc,
  type Firestore,
} from "firebase/firestore";
import { withSilentIdTokenRefresh } from "./auth-refresh";

/**
 * SanjeVibe Firebase configuration (`sanjevibe` project).
 * Note: Intentionally does NOT initialize Firebase Analytics — zero tracking or telemetry.
 * OAuth scopes are restricted to basic identity (`openid email profile`) only.
 */
const FIREBASE_CONFIG = {
  apiKey: "AIzaSyDvOX5Db4Tk4e2hdpHdNb2LfTmGb_YLZso",
  authDomain: "sanjevibe.firebaseapp.com",
  projectId: "sanjevibe",
  storageBucket: "sanjevibe.firebasestorage.app",
  messagingSenderId: "572664807218",
  appId: "1:572664807218:web:df3d9383524bdcb89b612b",
};

export interface FirebaseTasteUser {
  uid: string;
  email: string | null;
  displayName: string | null;
  photoURL: string | null;
}

export interface TasteSyncMetadata {
  version: number;
  updatedAt: string;
  trackCount: number;
  likedCount: number;
  playlistCount: number;
  presetCount: number;
  /** Portable SanjeVibe `LibraryBackupFile` JSON containing music taste only. */
  backupJson: string;
  /** Optional language/era Taste Engine preferences synced across devices. */
  tastePreferencesJson?: string;
}

let cachedApp: FirebaseApp | null = null;
let cachedAuth: Auth | null = null;
let cachedDb: Firestore | null = null;

function getFirebaseInstances(): { auth: Auth; db: Firestore } {
  if (!cachedApp) {
    cachedApp = initializeApp(FIREBASE_CONFIG);
  }
  if (!cachedAuth) {
    cachedAuth = getAuth(cachedApp);
  }
  if (!cachedDb) {
    cachedDb = getFirestore(cachedApp);
  }
  return { auth: cachedAuth, db: cachedDb };
}

function toTasteUser(user: User | null): FirebaseTasteUser | null {
  if (!user) return null;
  return {
    uid: user.uid,
    email: user.email,
    displayName: user.displayName,
    photoURL: user.photoURL,
  };
}

export function subscribeFirebaseAuth(
  onChange: (user: FirebaseTasteUser | null) => void
): () => void {
  try {
    const { auth } = getFirebaseInstances();
    return onAuthStateChanged(auth, (user) => {
      onChange(toTasteUser(user));
    });
  } catch {
    onChange(null);
    return () => {};
  }
}

/**
 * Exchanges a native Google ID token (from Android Credential Manager or Desktop system-browser
 * loopback OAuth with PKCE) for a Firebase Auth session.
 */
export async function signInWithGoogleIdToken(
  idToken: string
): Promise<FirebaseTasteUser> {
  const { auth } = getFirebaseInstances();
  const credential = GoogleAuthProvider.credential(idToken);
  const result = await signInWithCredential(auth, credential);
  const mapped = toTasteUser(result.user);
  if (!mapped) {
    throw new Error("Firebase credential exchange returned no user profile.");
  }
  return mapped;
}

/**
 * Signs in with Google using only basic identity scopes (`openid email profile`).
 * NEVER uses embedded WebView popup/redirect inside packaged Android or Desktop Tauri shells
 * (where Google blocks `disallowed_useragent` / `tauri.localhost` referers).
 */
export async function signInWithGoogleFirebase(): Promise<FirebaseTasteUser | null> {
  const isTauri =
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);
  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  const isAndroid = /Android/i.test(ua);
  const isIOS = /iPhone|iPad|iPod/i.test(ua);

  // Android native Credential Manager bridge (if plugin is attached)
  const nativeBridge = (
    window as unknown as {
      __SANJEVIBE_NATIVE_AUTH__?: {
        signInWithGoogle: () => Promise<{ idToken: string }>;
      };
    }
  ).__SANJEVIBE_NATIVE_AUTH__;

  if (isAndroid) {
    if (nativeBridge) {
      const { idToken } = await nativeBridge.signInWithGoogle();
      return signInWithGoogleIdToken(idToken);
    }
    const rawAndroid = (
      window as unknown as {
        SanjeVibeAndroidAuth?: { signIn?: () => void };
        __svAuthResolve?: (v: { idToken: string }) => void;
        __svAuthReject?: (err: Error) => void;
      }
    );
    if (rawAndroid.SanjeVibeAndroidAuth?.signIn) {
      const { idToken } = await new Promise<{ idToken: string }>(
        (resolve, reject) => {
          rawAndroid.__svAuthResolve = resolve;
          rawAndroid.__svAuthReject = reject;
          rawAndroid.SanjeVibeAndroidAuth!.signIn!();
        }
      );
      return signInWithGoogleIdToken(idToken);
    }
    throw new Error(
      "Android native Google Sign-In requires google-services.json + Credential Manager plugin in this build."
    );
  }

  if (isIOS) {
    throw new Error(
      "Google Sign-In is not yet enabled on the experimental unsigned iOS build. Library & playback work fully offline/guest."
    );
  }

  if (isTauri) {
    // Packaged Desktop Tauri: system browser + 127.0.0.1 loopback OAuth with PKCE (S256)
    const idToken = await invoke<string>("desktop_google_sign_in");
    return signInWithGoogleIdToken(idToken);
  }

  // Plain browser preview / dev origin (localhost) only
  const { auth } = getFirebaseInstances();
  const provider = new GoogleAuthProvider();
  provider.setCustomParameters({ prompt: "select_account" });

  try {
    const result = await signInWithPopup(auth, provider);
    const mapped = toTasteUser(result.user);
    if (!mapped) {
      throw new Error("Google sign-in completed without user profile.");
    }
    return mapped;
  } catch (err: unknown) {
    const code =
      typeof err === "object" && err !== null && "code" in err
        ? String((err as { code?: unknown }).code)
        : "";
    if (
      code === "auth/popup-blocked" ||
      code === "auth/operation-not-supported-in-this-environment"
    ) {
      await signInWithRedirect(auth, provider);
      return null;
    }
    if (code === "auth/popup-closed-by-user") {
      throw new Error("Google sign-in window was closed before completing.");
    }
    throw err instanceof Error
      ? err
      : new Error("Failed to sign in with Google.");
  }
}

export async function completeFirebaseRedirect(): Promise<FirebaseTasteUser | null> {
  try {
    const { auth } = getFirebaseInstances();
    const result = await getRedirectResult(auth);
    return toTasteUser(result?.user ?? null);
  } catch {
    return null;
  }
}

export async function signOutFirebase(): Promise<void> {
  const { auth } = getFirebaseInstances();
  await signOut(auth);
}

/**
 * Strips local filesystem fields and stores strictly the user's music taste payload
 * under `users/{uid}/taste/profile` in Cloud Firestore.
 */
function sanitizeThumbnailUrl(raw: string | null | undefined): string | null {
  if (!raw || typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 1024) return null;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

function utf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

function sanitizeTastePayload(backupJson: string): TasteSyncMetadata {
  if (utf8ByteLength(backupJson) > 5_000_000) {
    throw new Error("Music taste backup exceeds 5 MB safety limit.");
  }
  const parsed = JSON.parse(backupJson) as {
    version?: number;
    exported?: string;
    tracks?: Array<{
      song: {
        id: string;
        title: string;
        artist: string;
        thumbnail: string | null;
        duration: number;
      };
      liked?: boolean;
      likedAt?: string | null;
      playCount?: number;
      skipCount?: number;
      lastPlayed?: string | null;
      disliked?: boolean;
      listenedSeconds?: number;
      downloaded?: boolean;
    }>;
    playlists?: Array<{
      name: string;
      createdAt: string;
      trackIds: string[];
    }>;
    mixerPresets?: unknown[];
    studioPresets?: unknown[];
  };

  const tracks = (parsed.tracks ?? []).slice(0, 50_000).map((t) => ({
    song: {
      id: t.song.id,
      title: t.song.title,
      artist: t.song.artist,
      thumbnail: sanitizeThumbnailUrl(t.song.thumbnail),
      duration: t.song.duration ?? 0,
    },
    liked: Boolean(t.liked),
    likedAt: t.likedAt ?? null,
    playCount: Math.max(0, Math.floor(t.playCount ?? 0)),
    skipCount: Math.max(0, Math.floor(t.skipCount ?? 0)),
    lastPlayed: t.lastPlayed ?? null,
    disliked: Boolean(t.disliked),
    listenedSeconds: Math.max(0, Number.isFinite(t.listenedSeconds) ? (t.listenedSeconds ?? 0) : 0),
    // Offline audio files stay strictly local on device, never uploaded to Firestore
    downloaded: false,
  }));

  const playlists = (parsed.playlists ?? []).slice(0, 1_000).map((p) => ({
    name: p.name,
    createdAt: p.createdAt,
    trackIds: p.trackIds,
  }));

  const mixerPresets = (parsed.mixerPresets ?? []).slice(0, 250);
  const studioPresets = (parsed.studioPresets ?? []).slice(0, 250);

  const sanitizedJson = JSON.stringify({
    version: parsed.version ?? 1,
    exported: new Date().toISOString(),
    tracks,
    playlists,
    mixerPresets,
    studioPresets,
  });

  if (utf8ByteLength(sanitizedJson) > 900_000) {
    throw new Error(
      "Music taste snapshot exceeds Firestore 1 MiB document limit. Trim old tracks or export locally."
    );
  }

  return {
    version: 1,
    updatedAt: new Date().toISOString(),
    trackCount: tracks.length,
    likedCount: tracks.filter((t) => t.liked).length,
    playlistCount: playlists.length,
    presetCount: mixerPresets.length + studioPresets.length,
    backupJson: sanitizedJson,
  };
}

export async function pushTasteToCloud(
  uid: string,
  backupJson: string,
  tastePreferencesJson?: string
): Promise<TasteSyncMetadata> {
  const { auth, db } = getFirebaseInstances();
  const payload = sanitizeTastePayload(backupJson);
  if (tastePreferencesJson) {
    if (utf8ByteLength(tastePreferencesJson) > 16_384) {
      throw new Error("Taste preferences payload exceeds 16 KiB safety limit.");
    }
    payload.tastePreferencesJson = tastePreferencesJson;
  }
  await withSilentIdTokenRefresh({
    getIdToken: async (force) =>
      auth.currentUser ? auth.currentUser.getIdToken(force) : null,
    operation: async () => {
      await setDoc(doc(db, "users", uid, "taste", "profile"), payload, {
        merge: false,
      });
    },
    onRevoked: async () => {
      await signOut(auth).catch(() => {});
    },
  });
  return payload;
}

export async function pullTasteFromCloud(
  uid: string
): Promise<TasteSyncMetadata | null> {
  const { auth, db } = getFirebaseInstances();
  return withSilentIdTokenRefresh({
    getIdToken: async (force) =>
      auth.currentUser ? auth.currentUser.getIdToken(force) : null,
    operation: async () => {
      const snap = await getDoc(doc(db, "users", uid, "taste", "profile"));
      if (!snap.exists()) return null;
      const data = snap.data() as Partial<TasteSyncMetadata>;
      if (typeof data.backupJson !== "string" || !data.backupJson.trim()) {
        return null;
      }
      return {
        version: data.version ?? 1,
        updatedAt: data.updatedAt ?? new Date().toISOString(),
        trackCount: data.trackCount ?? 0,
        likedCount: data.likedCount ?? 0,
        playlistCount: data.playlistCount ?? 0,
        presetCount: data.presetCount ?? 0,
        backupJson: data.backupJson,
        ...(typeof data.tastePreferencesJson === "string"
          ? { tastePreferencesJson: data.tastePreferencesJson }
          : {}),
      };
    },
    onRevoked: async () => {
      await signOut(auth).catch(() => {});
    },
  });
}

export async function deleteCloudTaste(uid: string): Promise<void> {
  const { auth, db } = getFirebaseInstances();
  await withSilentIdTokenRefresh({
    getIdToken: async (force) =>
      auth.currentUser ? auth.currentUser.getIdToken(force) : null,
    operation: async () => {
      await deleteDoc(doc(db, "users", uid, "taste", "profile"));
    },
    onRevoked: async () => {
      await signOut(auth).catch(() => {});
    },
  });
}
