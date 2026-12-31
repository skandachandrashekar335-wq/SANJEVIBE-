#!/usr/bin/env python3
"""Configure fail-closed Android release signing, SDK levels, and manifest permissions."""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import sys
import tempfile
import xml.etree.ElementTree as ET

FORBIDDEN_PERMISSIONS = {
    "android.permission.READ_SMS",
    "android.permission.SEND_SMS",
    "android.permission.RECEIVE_SMS",
    "android.permission.READ_CALL_LOG",
    "android.permission.WRITE_CALL_LOG",
    "android.permission.PROCESS_OUTGOING_CALLS",
    "android.permission.BIND_ACCESSIBILITY_SERVICE",
    "android.permission.MANAGE_EXTERNAL_STORAGE",
    "android.permission.READ_EXTERNAL_STORAGE",
    "android.permission.WRITE_EXTERNAL_STORAGE",
    "android.permission.REQUEST_INSTALL_PACKAGES",
    "android.permission.SYSTEM_ALERT_WINDOW",
}

SIGNING_IMPORTS = (
    "import java.util.Properties\n"
)

SIGNING_BLOCK = """
    signingConfigs {
        create("release") {
            val propsFile = rootProject.file("keystore.properties")
            require(propsFile.exists()) { "Missing keystore.properties for fail-closed release signing" }
            val props = Properties().apply {
                propsFile.inputStream().use { stream -> load(stream) }
            }
            val storeFilePath = props.getProperty("storeFile")?.trim().orEmpty()
            val keyAliasVal = props.getProperty("keyAlias")?.trim().orEmpty()
            val storePassVal = props.getProperty("storePassword")?.trim().orEmpty()
            val keyPassVal = props.getProperty("keyPassword")?.trim().orEmpty()
            require(storeFilePath.isNotEmpty() && keyAliasVal.isNotEmpty() && storePassVal.isNotEmpty() && keyPassVal.isNotEmpty()) {
                "Incomplete keystore.properties"
            }
            storeFile = file(storeFilePath)
            keyAlias = keyAliasVal
            storePassword = storePassVal
            keyPassword = keyPassVal
            enableV1Signing = true
            enableV2Signing = true
            enableV3Signing = true
        }
    }
"""


def patch_gradle(gradle_path: pathlib.Path, version_code: int, version_name: str) -> None:
    text = gradle_path.read_text(encoding="utf-8")

    if "import java.util.Properties" not in text:
        text = SIGNING_IMPORTS + text

    # Ensure modern compileSdk >= 36 (required by :tauri-android) & targetSdk >= 35
    text = re.sub(r"compileSdk\s*=\s*\d+", "compileSdk = 36", text)
    text = re.sub(r"targetSdk\s*=\s*\d+", "targetSdk = 35", text)
    if "targetSdk =" not in text and "defaultConfig {" in text:
        text = text.replace("defaultConfig {", "defaultConfig {\n        targetSdk = 35", 1)

    # Ensure versionCode & versionName increment cleanly
    if re.search(r"\bversionCode\s*=", text):
        text = re.sub(r"\bversionCode\s*=\s*[^\n]+", f"versionCode = {version_code}", text)
    elif "defaultConfig {" in text:
        text = text.replace("defaultConfig {", f"defaultConfig {{\n        versionCode = {version_code}", 1)

    if re.search(r"\bversionName\s*=", text):
        text = re.sub(r'\bversionName\s*=\s*[^\n]+', f'versionName = "{version_name}"', text)
    elif "defaultConfig {" in text:
        text = text.replace("defaultConfig {", f'defaultConfig {{\n        versionName = "{version_name}"', 1)

    # Ensure uncompressed 16 KB aligned jniLibs packaging
    if "useLegacyPackaging" not in text:
        text = text.replace(
            "android {",
            "android {\n    packaging {\n        jniLibs {\n            useLegacyPackaging = false\n        }\n    }",
            1,
        )

    # Inject release signingConfig inside android { ... }
    if 'signingConfigs' not in text:
        assert "android {" in text, "Expected android { block in build.gradle.kts"
        text = text.replace("android {", "android {" + SIGNING_BLOCK, 1)

    # Wire signingConfig into release buildType (fail-closed, never debug) and disable R8 stripping of Tauri JNI classes
    if 'getByName("release")' in text:
        if "isMinifyEnabled" in text:
            text = re.sub(r"isMinifyEnabled\s*=\s*true", "isMinifyEnabled = false", text)
        if "isShrinkResources" in text:
            text = re.sub(r"isShrinkResources\s*=\s*true", "isShrinkResources = false", text)
        if "signingConfig =" not in text:
            text = text.replace(
                'getByName("release") {',
                'getByName("release") {\n            signingConfig = signingConfigs.getByName("release")\n            isMinifyEnabled = false',
                1,
            )
    elif "buildTypes {" in text:
        text = text.replace(
            "buildTypes {",
            'buildTypes {\n        getByName("release") {\n            signingConfig = signingConfigs.getByName("release")\n            isMinifyEnabled = false\n        }',
            1,
        )

    # Wire com.google.gms.google-services plugin & pure Kotlin Credential Manager deps (no native .so)
    if 'id("com.google.gms.google-services")' not in text and "plugins {" in text:
        text = text.replace(
            "plugins {",
            'plugins {\n    id("com.google.gms.google-services")',
            1,
        )
    if "androidx.credentials:credentials:" not in text:
        deps_lines = (
            '    implementation("androidx.credentials:credentials:1.5.0")\n'
            '    implementation("androidx.credentials:credentials-play-services-auth:1.5.0")\n'
            '    implementation("com.google.android.libraries.identity.googleid:googleid:1.1.1")\n'
            '    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")\n'
        )
        if "dependencies {" in text:
            text = text.replace("dependencies {", "dependencies {\n" + deps_lines, 1)
        else:
            text = text.rstrip() + "\n\ndependencies {\n" + deps_lines + "}\n"

    gradle_path.write_text(text, encoding="utf-8")


def patch_root_gradle(root_gradle_path: pathlib.Path) -> None:
    """Adds Google Services Gradle plugin classpath idempotently to root build.gradle.kts."""
    if not root_gradle_path.exists():
        return
    text = root_gradle_path.read_text(encoding="utf-8")
    if "com.google.gms:google-services" in text:
        return
    if "dependencies {" in text:
        text = text.replace(
            "dependencies {",
            'dependencies {\n        classpath("com.google.gms:google-services:4.4.2")',
            1,
        )
    elif "plugins {" in text:
        text = text.replace(
            "plugins {",
            'plugins {\n    id("com.google.gms.google-services") version "4.4.2" apply false',
            1,
        )
    root_gradle_path.write_text(text, encoding="utf-8")


def patch_themes_and_activity(android_dir: pathlib.Path) -> None:
    """Configure edge-to-edge dark Nocturnal Sonic status/nav bars so there is zero black top band."""
    res_dir = android_dir / "app" / "src" / "main" / "res"
    for xml_name in ("values/themes.xml", "values-night/themes.xml"):
        theme_path = res_dir / xml_name
        if not theme_path.exists():
            continue
        text = theme_path.read_text(encoding="utf-8")
        if "android:statusBarColor" not in text and "</style>" in text:
            inject = (
                '        <item name="android:statusBarColor">#0B0F14</item>\n'
                '        <item name="android:navigationBarColor">#0B0F14</item>\n'
                '        <item name="android:windowBackground">#0B0F14</item>\n'
                '        <item name="android:windowLightStatusBar">false</item>\n'
                '        <item name="android:windowLightNavigationBar">false</item>\n'
                "    </style>"
            )
            text = text.replace("</style>", inject, 1)
            theme_path.write_text(text, encoding="utf-8")

    kt_files = list((android_dir / "app" / "src" / "main" / "java").rglob("MainActivity.kt"))
    for kt in kt_files:
        text = kt.read_text(encoding="utf-8")
        # Ensure required imports without duplicating existing ones
        extra_imports = []
        for imp in (
            "import android.app.Dialog",
            "import android.content.Context",
            "import android.graphics.Bitmap",
            "import android.graphics.Color",
            "import android.net.http.SslError",
            "import android.os.Build",
            "import android.os.Bundle",
            "import android.security.keystore.KeyGenParameterSpec",
            "import android.security.keystore.KeyProperties",
            "import android.util.Base64",
            "import android.view.Gravity",
            "import android.view.ViewGroup",
            "import android.webkit.CookieManager",
            "import android.webkit.JavascriptInterface",
            "import android.webkit.SslErrorHandler",
            "import android.webkit.WebResourceError",
            "import android.webkit.WebResourceRequest",
            "import android.webkit.WebResourceResponse",
            "import android.webkit.WebSettings",
            "import android.webkit.WebView",
            "import android.webkit.WebViewClient",
            "import android.widget.Button",
            "import android.widget.LinearLayout",
            "import android.widget.TextView",
            "import androidx.activity.OnBackPressedCallback",
            "import androidx.core.view.WindowCompat",
            "import androidx.credentials.CredentialManager",
            "import androidx.credentials.CustomCredential",
            "import androidx.credentials.GetCredentialRequest",
            "import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption",
            "import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential",
            "import java.io.File",
            "import java.security.KeyStore",
            "import javax.crypto.Cipher",
            "import javax.crypto.KeyGenerator",
            "import javax.crypto.SecretKey",
            "import javax.crypto.spec.GCMParameterSpec",
            "import kotlinx.coroutines.CoroutineScope",
            "import kotlinx.coroutines.Dispatchers",
            "import kotlinx.coroutines.launch",
            "import org.json.JSONObject",
        ):
            if imp not in text:
                extra_imports.append(imp)
        if extra_imports and "package " in text:
            lines = text.splitlines(keepends=True)
            out = []
            inserted = False
            for line in lines:
                out.append(line)
                if not inserted and line.startswith("package "):
                    out.append("\n".join(extra_imports) + "\n")
                    inserted = True
            text = "".join(out)

        status_snippet = (
            '    val bg = Color.parseColor("#0B0F14")\n'
            '    window.decorView.setBackgroundColor(bg)\n'
            '    if (Build.VERSION.SDK_INT >= 35) {\n'
            '      WindowCompat.setDecorFitsSystemWindows(window, false)\n'
            '    } else {\n'
            '      WindowCompat.setDecorFitsSystemWindows(window, true)\n'
            '      @Suppress("DEPRECATION")\n'
            '      window.statusBarColor = Color.parseColor("#0B0F14")\n'
            '      @Suppress("DEPRECATION")\n'
            '      window.navigationBarColor = bg\n'
            '    }\n'
            '    val controller = WindowCompat.getInsetsController(window, window.decorView)\n'
            '    controller.isAppearanceLightStatusBars = false\n'
            '    controller.isAppearanceLightNavigationBars = false\n'
            '    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {\n'
            '      override fun handleOnBackPressed() {\n'
            '        val wv = svWebView\n'
            '        if (wv == null) {\n'
            '          isEnabled = false\n'
            '          onBackPressedDispatcher.onBackPressed()\n'
            '          isEnabled = true\n'
            '          return\n'
            '        }\n'
            '        wv.evaluateJavascript(\n'
            '          "(function(){return window.__SANJEVIBE_ON_BACK__?Boolean(window.__SANJEVIBE_ON_BACK__()):false;})()"\n'
            '        ) { result ->\n'
            '          if (result != "true") {\n'
            '            runOnUiThread {\n'
            '              isEnabled = false\n'
            '              onBackPressedDispatcher.onBackPressed()\n'
            '              isEnabled = true\n'
            '            }\n'
            '          }\n'
            '        }\n'
            '      }\n'
            '    })\n'
        )
        # If Tauri v2 already generated override fun onCreate(...), inject right after super.onCreate(...)
        if "statusBarColor" not in text:
            if "override fun onCreate(" in text and "super.onCreate(" in text:
                text = re.sub(
                    r"(super\.onCreate\([^\n]*\)\n)",
                    r"\1" + status_snippet,
                    text,
                    count=1,
                )
            elif "override fun onCreate(" not in text and text.rstrip().endswith("}"):
                override_block = (
                    "\n  override fun onCreate(savedInstanceState: Bundle?) {\n"
                    "    super.onCreate(savedInstanceState)\n"
                    + status_snippet
                    + "  }\n"
                )
                idx = text.rfind("}")
                text = text[:idx] + override_block + "}\n"

        # Inject pure-Kotlin Credential Manager bridge exposed as window.__SANJEVIBE_NATIVE_AUTH__
        # (never logs tokens, always JSONObject.quote()-escapes strings before evaluateJavascript)
        if "onWebViewCreate(" not in text and "NativeAuthBridge" not in text and text.rstrip().endswith("}"):
            bridge_block = (
                "\n  private var svWebView: WebView? = null\n"
                '  private val SESSION_KEY_ALIAS = "sanjevibe_ytmusic_session_key_v1"\n'
                '  private val SECURE_PREFS_NAME = "sanjevibe_secure_session"\n\n'
                "  private fun getOrCreateSessionKey(): SecretKey {\n"
                '    val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }\n'
                "    val existing = ks.getKey(SESSION_KEY_ALIAS, null)\n"
                "    if (existing is SecretKey) return existing\n"
                '    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")\n'
                "    val spec = KeyGenParameterSpec.Builder(\n"
                "      SESSION_KEY_ALIAS,\n"
                "      KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT\n"
                "    )\n"
                "      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)\n"
                "      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)\n"
                "      .setKeySize(256)\n"
                "      .setRandomizedEncryptionRequired(true)\n"
                "      .build()\n"
                "    gen.init(spec)\n"
                "    return gen.generateKey()\n"
                "  }\n\n"
                "  private fun saveEncryptedSession(cookie: String, authUser: String?): Boolean {\n"
                "    return try {\n"
                "      val payload = JSONObject().apply {\n"
                '        put("cookie", cookie)\n'
                '        if (!authUser.isNullOrBlank()) put("authUser", authUser)\n'
                "      }.toString()\n"
                '      val cipher = Cipher.getInstance("AES/GCM/NoPadding")\n'
                "      cipher.init(Cipher.ENCRYPT_MODE, getOrCreateSessionKey())\n"
                "      val ct = cipher.doFinal(payload.toByteArray(Charsets.UTF_8))\n"
                "      val ivB64 = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)\n"
                "      val ctB64 = Base64.encodeToString(ct, Base64.NO_WRAP)\n"
                "      getSharedPreferences(SECURE_PREFS_NAME, Context.MODE_PRIVATE)\n"
                "        .edit()\n"
                '        .putString("iv", ivB64)\n'
                '        .putString("ct", ctB64)\n'
                "        .commit()\n"
                "    } catch (_: Exception) {\n"
                "      false\n"
                "    }\n"
                "  }\n\n"
                "  private fun loadEncryptedSession(): JSONObject? {\n"
                "    return try {\n"
                "      val prefs = getSharedPreferences(SECURE_PREFS_NAME, Context.MODE_PRIVATE)\n"
                '      val ivB64 = prefs.getString("iv", null) ?: return null\n'
                '      val ctB64 = prefs.getString("ct", null) ?: return null\n'
                '      val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }\n'
                "      val key = ks.getKey(SESSION_KEY_ALIAS, null) as? SecretKey ?: return null\n"
                "      val iv = Base64.decode(ivB64, Base64.NO_WRAP)\n"
                "      val ct = Base64.decode(ctB64, Base64.NO_WRAP)\n"
                '      val cipher = Cipher.getInstance("AES/GCM/NoPadding")\n'
                "      cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))\n"
                "      val plain = String(cipher.doFinal(ct), Charsets.UTF_8)\n"
                "      JSONObject(plain)\n"
                "    } catch (_: Exception) {\n"
                "      null\n"
                "    }\n"
                "  }\n\n"
                "  private fun deleteLegacyPlaintextSession() {\n"
                "    try {\n"
                '      File(filesDir, ".ytmusic_session.json").delete()\n'
                '      File(filesDir, ".ytmusic_session.json.tmp").delete()\n'
                "    } catch (_: Exception) {}\n"
                "  }\n\n"
                "  private fun migrateLegacyPlaintextSession() {\n"
                "    try {\n"
                '      val legacy = File(filesDir, ".ytmusic_session.json")\n'
                "      if (!legacy.exists()) return\n"
                "      val obj = JSONObject(legacy.readText(Charsets.UTF_8))\n"
                '      val cookie = obj.optString("cookie", "")\n'
                '      val authUser = if (obj.isNull("authUser")) null else obj.optString("authUser", "")\n'
                "      if (cookie.isNotBlank() && saveEncryptedSession(cookie, authUser)) {\n"
                "        deleteLegacyPlaintextSession()\n"
                "      }\n"
                "    } catch (_: Exception) {}\n"
                "  }\n\n"
                "  private fun clearEncryptedSession() {\n"
                "    try {\n"
                "      getSharedPreferences(SECURE_PREFS_NAME, Context.MODE_PRIVATE).edit().clear().commit()\n"
                '      val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }\n'
                "      if (ks.containsAlias(SESSION_KEY_ALIAS)) ks.deleteEntry(SESSION_KEY_ALIAS)\n"
                "    } catch (_: Exception) {}\n"
                "    deleteLegacyPlaintextSession()\n"
                "    try {\n"
                "      CookieManager.getInstance().removeAllCookies(null)\n"
                "      CookieManager.getInstance().flush()\n"
                "    } catch (_: Exception) {}\n"
                "  }\n\n"
                "  private fun isTrustedOriginUrl(rawUrl: String?): Boolean {\n"
                '    val cur = rawUrl ?: return false\n'
                '    return cur.startsWith("http://tauri.localhost") || cur.startsWith("https://tauri.localhost") || cur.startsWith("tauri://localhost")\n'
                "  }\n\n"
                "  private fun injectNativeAuth(wv: WebView?) {\n"
                "    wv ?: return\n"
                "    wv.post {\n"
                "      wv.evaluateJavascript(\n"
                '        "window.__SANJEVIBE_NATIVE_AUTH__={signInWithGoogle:function(){return new Promise(function(res,rej){window.__svAuthResolve=res;window.__svAuthReject=rej;window.SanjeVibeAndroidAuth.signIn();});},signInYouTubeMusic:function(){return new Promise(function(res,rej){window.__svYtResolve=res;window.__svYtReject=rej;window.SanjeVibeAndroidAuth.signInYouTubeMusic();});},loadSecureSession:function(){return new Promise(function(res){window.__svLoadResolve=res;window.SanjeVibeAndroidAuth.loadSecureSession();});},clearSecureSession:function(){window.SanjeVibeAndroidAuth.clearSecureSession();}};void 0;",\n'
                "        null\n"
                "      )\n"
                "    }\n"
                "  }\n\n"
                "  override fun onWebViewCreate(webView: WebView) {\n"
                "    super.onWebViewCreate(webView)\n"
                "    migrateLegacyPlaintextSession()\n"
                "    svWebView = webView\n"
                "    SanjeVibeMediaBridge.setContext(applicationContext)\n"
                "    SanjeVibeMediaBridge.attach(webView)\n"
                '    webView.addJavascriptInterface(NativeAuthBridge(), "SanjeVibeAndroidAuth")\n'
                '    webView.addJavascriptInterface(NativeMediaBridge(), "SanjeVibeAndroidMedia")\n'
                "    injectNativeAuth(webView)\n"
                "    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {\n"
                "      val existingClient = webView.webViewClient\n"
                "      webView.webViewClient = object : WebViewClient() {\n"
                "        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {\n"
                "          return existingClient.shouldOverrideUrlLoading(view, request)\n"
                "        }\n"
                "        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {\n"
                "          return existingClient.shouldInterceptRequest(view, request)\n"
                "        }\n"
                "        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {\n"
                "          existingClient.onPageStarted(view, url, favicon)\n"
                "          if (isTrustedOriginUrl(url)) injectNativeAuth(view)\n"
                "        }\n"
                "        override fun onPageFinished(view: WebView, url: String?) {\n"
                "          existingClient.onPageFinished(view, url)\n"
                "          if (isTrustedOriginUrl(url)) injectNativeAuth(view)\n"
                "        }\n"
                "        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {\n"
                "          existingClient.onReceivedError(view, request, error)\n"
                "        }\n"
                "        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) {\n"
                "          existingClient.onReceivedHttpError(view, request, errorResponse)\n"
                "        }\n"
                "        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {\n"
                "          existingClient.onReceivedSslError(view, handler, error)\n"
                "        }\n"
                "      }\n"
                "    }\n"
                "  }\n\n"
                "  override fun onResume() {\n"
                "    super.onResume()\n"
                "    svWebView?.post {\n"
                "      svWebView?.evaluateJavascript(\n"
                '        "window.__SANJEVIBE_ON_RESUME__&&window.__SANJEVIBE_ON_RESUME__();void 0;",\n'
                "        null\n"
                "      )\n"
                "    }\n"
                "  }\n\n"
                "  override fun onDestroy() {\n"
                "    SanjeVibeMediaBridge.detach(svWebView)\n"
                "    super.onDestroy()\n"
                "  }\n\n"
                "  private inner class NativeMediaBridge {\n"
                "    private fun isTrustedMediaOrigin(wv: WebView): Boolean {\n"
                '      val cur = wv.url ?: return false\n'
                '      return cur.startsWith("http://tauri.localhost") || cur.startsWith("https://tauri.localhost") || cur.startsWith("tauri://localhost")\n'
                "    }\n\n"
                "    @JavascriptInterface\n"
                "    fun updateState(rawJson: String) {\n"
                "      val wv = svWebView ?: return\n"
                "      wv.post {\n"
                "        if (!isTrustedMediaOrigin(wv)) return@post\n"
                "        val obj = try { JSONObject(rawJson) } catch (_: Exception) { return@post }\n"
                '        val trackId = obj.optString("trackId", "").take(64)\n'
                '        val title = obj.optString("title", "").take(256)\n'
                '        val artist = obj.optString("artist", "").take(256)\n'
                '        val artworkUrl = obj.optString("artworkUrl", "").take(2048)\n'
                '        val isPlaying = obj.optBoolean("isPlaying", false)\n'
                '        val isLoading = obj.optBoolean("isLoading", false)\n'
                '        val hasTrack = obj.optBoolean("hasTrack", trackId.isNotEmpty())\n'
                '        val positionMs = obj.optLong("positionMs", 0L).coerceAtLeast(0L)\n'
                '        val durationMs = obj.optLong("durationMs", 0L).coerceAtLeast(0L)\n'
                '        val generation = obj.optLong("generation", 0L).coerceAtLeast(0L)\n'
                "        if (isPlaying) {\n"
                "          SanjeVibeMediaBridge.requestNotificationPermissionIfNeeded(this@MainActivity)\n"
                "        }\n"
                "        SanjeVibeMediaBridge.applyFromNative(\n"
                "          trackId, title, artist, artworkUrl,\n"
                "          isPlaying, isLoading, hasTrack,\n"
                "          positionMs, durationMs, generation,\n"
                "          0L, true\n"
                "        )\n"
                "      }\n"
                "    }\n"
                "  }\n\n"
                "  private inner class NativeAuthBridge {\n"
                "    private fun isTrustedAppOrigin(wv: WebView): Boolean {\n"
                '      val cur = wv.url ?: return false\n'
                '      return cur.startsWith("http://tauri.localhost") || cur.startsWith("https://tauri.localhost") || cur.startsWith("tauri://localhost")\n'
                "    }\n\n"
                "    private fun isAllowedLoginUrl(rawUrl: String): Boolean {\n"
                "      val uri = try { android.net.Uri.parse(rawUrl) } catch (_: Exception) { return false }\n"
                '      if (!"https".equals(uri.scheme, ignoreCase = true)) return false\n'
                '      val host = (uri.host ?: "").trimEnd(\'.\').lowercase()\n'
                "      if (host.isEmpty()) return false\n"
                '      val okSuffix = listOf("youtube.com", "youtube-nocookie.com", "gstatic.com", "googleapis.com", "googleusercontent.com", "ggpht.com")\n'
                '        .any { host == it || host.endsWith(".$it") }\n'
                "      if (okSuffix) return true\n"
                '      val parts = host.split(".")\n'
                '      val gIdx = parts.lastIndexOf("google")\n'
                "      if (gIdx < 0) return false\n"
                "      val tail = parts.subList(gIdx + 1, parts.size)\n"
                '      return tail == listOf("com")\n'
                "        || (tail.size == 1 && tail[0].length == 2 && tail[0].all { it in 'a'..'z' })\n"
                '        || (tail.size == 2 && (tail[0] == "co" || tail[0] == "com") && tail[1].length == 2 && tail[1].all { it in \'a\'..\'z\' })\n'
                "    }\n\n"
                "    @JavascriptInterface\n"
                "    fun signIn() {\n"
                "      val wv = svWebView ?: return\n"
                "      CoroutineScope(Dispatchers.Main).launch {\n"
                "        if (!isTrustedAppOrigin(wv)) {\n"
                '          val quotedErr = JSONObject.quote("Blocked sign-in request from untrusted origin.")\n'
                '          wv.evaluateJavascript("window.__svAuthReject&&window.__svAuthReject(new Error($quotedErr))", null)\n'
                "          return@launch\n"
                "        }\n"
                "        try {\n"
                "          val webClientId = getString(R.string.default_web_client_id)\n"
                "          val option = GetSignInWithGoogleOption.Builder(webClientId).build()\n"
                "          val request = GetCredentialRequest.Builder().addCredentialOption(option).build()\n"
                "          val manager = CredentialManager.create(this@MainActivity)\n"
                "          val result = manager.getCredential(this@MainActivity, request)\n"
                "          val cred = result.credential\n"
                "          if (cred is CustomCredential && cred.type == GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_CREDENTIAL) {\n"
                "            val googleCred = GoogleIdTokenCredential.createFrom(cred.data)\n"
                "            val quoted = JSONObject.quote(googleCred.idToken)\n"
                '            wv.post { wv.evaluateJavascript("window.__svAuthResolve&&window.__svAuthResolve({idToken:$quoted})", null) }\n'
                "          } else {\n"
                '            val quotedErr = JSONObject.quote("Unexpected credential type from Google Sign-In.")\n'
                '            wv.post { wv.evaluateJavascript("window.__svAuthReject&&window.__svAuthReject(new Error($quotedErr))", null) }\n'
                "          }\n"
                "        } catch (e: Exception) {\n"
                '          val quotedErr = JSONObject.quote(e.message ?: "Google Sign-In cancelled or failed.")\n'
                '          wv.post { wv.evaluateJavascript("window.__svAuthReject&&window.__svAuthReject(new Error($quotedErr))", null) }\n'
                "        }\n"
                "      }\n"
                "    }\n\n"
                "    @JavascriptInterface\n"
                "    fun signInYouTubeMusic() {\n"
                "      val wv = svWebView ?: return\n"
                "      runOnUiThread {\n"
                "        if (!isTrustedAppOrigin(wv)) {\n"
                '          val quotedErr = JSONObject.quote("Blocked sign-in request from untrusted origin.")\n'
                '          wv.evaluateJavascript("window.__svYtReject&&window.__svYtReject(new Error($quotedErr))", null)\n'
                "          return@runOnUiThread\n"
                "        }\n"
                "        var settled = false\n"
                "        val dialog = Dialog(this@MainActivity, android.R.style.Theme_Black_NoTitleBar_Fullscreen)\n"
                "        var loginWvRef: WebView? = null\n"
                "        val cleanupLoginWv: () -> Unit = {\n"
                "          loginWvRef?.let { lwv ->\n"
                "            lwv.stopLoading()\n"
                '            lwv.loadUrl("about:blank")\n'
                "            (lwv.parent as? ViewGroup)?.removeView(lwv)\n"
                "            lwv.removeAllViews()\n"
                "            lwv.destroy()\n"
                "          }\n"
                "          loginWvRef = null\n"
                "        }\n"
                "        val root = LinearLayout(this@MainActivity).apply {\n"
                "          orientation = LinearLayout.VERTICAL\n"
                '          setBackgroundColor(Color.parseColor("#0B0F14"))\n'
                "        }\n"
                "        val bar = LinearLayout(this@MainActivity).apply {\n"
                "          orientation = LinearLayout.HORIZONTAL\n"
                "          gravity = Gravity.CENTER_VERTICAL\n"
                "          setPadding(32, 24, 32, 24)\n"
                '          setBackgroundColor(Color.parseColor("#0B0F14"))\n'
                "        }\n"
                "        val title = TextView(this@MainActivity).apply {\n"
                '          text = "Sign in to YouTube Music"\n'
                "          textSize = 16f\n"
                "          setTextColor(Color.WHITE)\n"
                "          layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)\n"
                "        }\n"
                "        val cancelBtn = Button(this@MainActivity).apply {\n"
                '          text = "Cancel"\n'
                "          setOnClickListener {\n"
                "            if (!settled) {\n"
                "              settled = true\n"
                '              val quotedErr = JSONObject.quote("YouTube Music sign-in cancelled.")\n'
                '              wv.post { wv.evaluateJavascript("window.__svYtReject&&window.__svYtReject(new Error($quotedErr))", null) }\n'
                "            }\n"
                "            cleanupLoginWv()\n"
                "            dialog.dismiss()\n"
                "          }\n"
                "        }\n"
                "        bar.addView(title)\n"
                "        bar.addView(cancelBtn)\n"
                "        val loginWv = WebView(this@MainActivity).apply {\n"
                "          layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)\n"
                "          settings.javaScriptEnabled = true\n"
                "          settings.domStorageEnabled = true\n"
                "          settings.allowFileAccess = false\n"
                "          settings.allowContentAccess = false\n"
                "          settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW\n"
                "          settings.javaScriptCanOpenWindowsAutomatically = false\n"
                "          settings.setSupportMultipleWindows(false)\n"
                '          settings.userAgentString = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"\n'
                "          CookieManager.getInstance().setAcceptCookie(true)\n"
                "          CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)\n"
                "          webViewClient = object : WebViewClient() {\n"
                "            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {\n"
                "              return !isAllowedLoginUrl(request.url.toString())\n"
                "            }\n"
                "            override fun onPageFinished(view: WebView, url: String) {\n"
                "              val parsed = try { android.net.Uri.parse(url) } catch (_: Exception) { null }\n"
                '              val onYtMusic = parsed != null && "https".equals(parsed.scheme, ignoreCase = true) && "music.youtube.com".equals(parsed.host, ignoreCase = true)\n'
                "              if (settled || !onYtMusic) return\n"
                '              val ytMusicCookie = CookieManager.getInstance().getCookie("https://music.youtube.com") ?: ""\n'
                '              val ytWwwCookie = CookieManager.getInstance().getCookie("https://www.youtube.com") ?: ""\n'
                '              val ytBareCookie = CookieManager.getInstance().getCookie("https://youtube.com") ?: ""\n'
                '              val gCookie = CookieManager.getInstance().getCookie("https://www.google.com") ?: ""\n'
                '              val aCookie = CookieManager.getInstance().getCookie("https://accounts.google.com") ?: ""\n'
                '              val cookieMap = linkedMapOf<String, String>()\n'
                '              for (part in listOf(ytMusicCookie, ytWwwCookie, ytBareCookie, gCookie, aCookie)) {\n'
                '                for (kv in part.split(";")) {\n'
                '                  val idxEq = kv.indexOf("=")\n'
                '                  if (idxEq > 0) {\n'
                '                    val k = kv.substring(0, idxEq).trim()\n'
                '                    val v = kv.substring(idxEq + 1).trim()\n'
                '                    if (k.isNotEmpty() && v.isNotEmpty() && !cookieMap.containsKey(k)) cookieMap[k] = v\n'
                '                  }\n'
                '                }\n'
                '              }\n'
                '              val hasSapi = listOf("SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID").any { cookieMap[it]?.isNotEmpty() == true }\n'
                '              val hasSid = listOf("SID", "__Secure-1PSID", "__Secure-3PSID").any { cookieMap[it]?.isNotEmpty() == true }\n'
                "              if (hasSapi && hasSid) {\n"
                "                settled = true\n"
                "                CookieManager.getInstance().flush()\n"
                '                val merged = cookieMap.entries.joinToString("; ") { "${it.key}=${it.value}" }\n'
                '                val authUserParam = try { parsed?.getQueryParameter("authuser") } catch (_: Exception) { null }\n'
                "                val persisted = saveEncryptedSession(merged, authUserParam)\n"
                "                if (persisted) deleteLegacyPlaintextSession()\n"
                "                val quoted = JSONObject.quote(merged)\n"
                '                val authUser = if (!authUserParam.isNullOrBlank()) JSONObject.quote(authUserParam) else "null"\n'
                '                if (persisted) {\n'
                '                  wv.post { wv.evaluateJavascript("window.__svYtResolve&&window.__svYtResolve({cookie:$quoted,authUser:$authUser})", null) }\n'
                "                } else {\n"
                '                  val quotedErr = JSONObject.quote("Android Keystore could not encrypt your session safely.")\n'
                '                  wv.post { wv.evaluateJavascript("window.__svYtReject&&window.__svYtReject(new Error($quotedErr))", null) }\n'
                "                }\n"
                "                cleanupLoginWv()\n"
                "                dialog.dismiss()\n"
                "              }\n"
                "            }\n"
                "          }\n"
                '          loadUrl("https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com")\n'
                "        }\n"
                "        loginWvRef = loginWv\n"
                "        dialog.setOnCancelListener {\n"
                "          if (!settled) {\n"
                "            settled = true\n"
                '            val quotedErr = JSONObject.quote("YouTube Music sign-in cancelled.")\n'
                '            wv.post { wv.evaluateJavascript("window.__svYtReject&&window.__svYtReject(new Error($quotedErr))", null) }\n'
                "          }\n"
                "          cleanupLoginWv()\n"
                "        }\n"
                "        dialog.setOnDismissListener { cleanupLoginWv() }\n"
                "        root.addView(bar)\n"
                "        root.addView(loginWv)\n"
                "        dialog.setContentView(root)\n"
                "        dialog.show()\n"
                "      }\n"
                "    }\n\n"
                "    @JavascriptInterface\n"
                "    fun loadSecureSession() {\n"
                "      val wv = svWebView ?: return\n"
                "      runOnUiThread {\n"
                "        if (!isTrustedAppOrigin(wv)) {\n"
                '          wv.evaluateJavascript("window.__svLoadResolve&&window.__svLoadResolve(null)", null)\n'
                "          return@runOnUiThread\n"
                "        }\n"
                "        val obj = loadEncryptedSession()\n"
                '        val cookie = obj?.optString("cookie", "") ?: ""\n'
                "        if (cookie.isBlank()) {\n"
                '          wv.evaluateJavascript("window.__svLoadResolve&&window.__svLoadResolve(null)", null)\n'
                "          return@runOnUiThread\n"
                "        }\n"
                '        val authUserStr = if (obj != null && !obj.isNull("authUser")) obj.optString("authUser", "") else ""\n'
                "        val quotedCookie = JSONObject.quote(cookie)\n"
                '        val quotedAuthUser = if (authUserStr.isNotBlank()) JSONObject.quote(authUserStr) else "null"\n'
                '        wv.evaluateJavascript("window.__svLoadResolve&&window.__svLoadResolve({cookie:$quotedCookie,authUser:$quotedAuthUser})", null)\n'
                "      }\n"
                "    }\n\n"
                "    @JavascriptInterface\n"
                "    fun clearSecureSession() {\n"
                "      val wv = svWebView ?: return\n"
                "      runOnUiThread {\n"
                "        if (!isTrustedAppOrigin(wv)) return@runOnUiThread\n"
                "        clearEncryptedSession()\n"
                "      }\n"
                "    }\n"
                "  }\n"
            )
            idx = text.rfind("}")
            text = text[:idx] + bridge_block + "}\n"
        kt.write_text(text, encoding="utf-8")


def write_media_drawables(android_dir: pathlib.Path) -> None:
    res_dir = android_dir / "app" / "src" / "main" / "res" / "drawable"
    res_dir.mkdir(parents=True, exist_ok=True)
    icons = {
        "ic_sv_media_notify.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M12,3v10.55c-0.59,-0.34 -1.27,-0.55 -2,-0.55 -2.21,0 -4,1.79 -4,4s1.79,4 4,4 4,-1.79 4,-4V7h4V3h-6z"/>',
        "ic_sv_play.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M8,5v14l11,-7z"/>',
        "ic_sv_pause.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M6,19h4V5H6v14zm8,-14v14h4V5h-4z"/>',
        "ic_sv_prev.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M6,6h2v12H6zm3.5,6l8.5,6V6z"/>',
        "ic_sv_next.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M6,18l8.5,-6L6,6v12zM16,6v12h2V6h-2z"/>',
        "ic_sv_stop.xml": '<path android:fillColor="#FFFFFFFF" android:pathData="M6,6h12v12H6z"/>',
    }
    for name, path_tag in icons.items():
        content = (
            '<?xml version="1.0" encoding="utf-8"?>\n'
            '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
            '    android:width="24dp"\n'
            '    android:height="24dp"\n'
            '    android:viewportWidth="24"\n'
            '    android:viewportHeight="24">\n'
            f"    {path_tag}\n"
            "</vector>\n"
        )
        (res_dir / name).write_text(content, encoding="utf-8")


def write_media_service_files(android_dir: pathlib.Path) -> None:
    write_media_drawables(android_dir)
    main_candidates = list(android_dir.glob("app/src/main/java/**/MainActivity.kt"))
    if not main_candidates:
        return
    kt = main_candidates[0]
    text = kt.read_text(encoding="utf-8")
    m = re.search(r"^package\s+([A-Za-z0-9_.]+)", text, re.M)
    pkg = m.group(1) if m else "com.sanjevibe.app"

    bridge_kt = f"""package {pkg}

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import org.json.JSONObject
import java.lang.ref.WeakReference

data class MediaPlaybackSnapshot(
  val trackId: String,
  val title: String,
  val artist: String,
  val artworkUrl: String,
  val isPlaying: Boolean,
  val isLoading: Boolean,
  val hasTrack: Boolean,
  val positionMs: Long,
  val durationMs: Long,
  val generation: Long
)

object SanjeVibeMediaBridge {{
  @Volatile private var webViewRef: WeakReference<WebView>? = null
  @Volatile private var appContext: Context? = null
  @Volatile var lastState: MediaPlaybackSnapshot? = null
  @Volatile private var notifPermissionAsked: Boolean = false
  private var lastAcceptedGen: Long = 0L
  private var lastAcceptedSeq: Long = 0L
  private val mainHandler = Handler(Looper.getMainLooper())

  @JvmStatic
  private external fun nativeDispatchAction(action: String, value: Double): Boolean

  fun setContext(context: Context) {{
    appContext = context.applicationContext
  }}

  fun attach(webView: WebView) {{
    webViewRef = WeakReference(webView)
    appContext = webView.context.applicationContext
  }}

  fun detach(webView: WebView?) {{
    val cur = webViewRef?.get()
    if (cur == null || cur === webView) {{
      webViewRef = null
    }}
  }}

  @JvmStatic
  fun applyFromNative(
    trackId: String,
    title: String,
    artist: String,
    artworkUrl: String,
    isPlaying: Boolean,
    isLoading: Boolean,
    hasTrack: Boolean,
    positionMs: Long,
    durationMs: Long,
    generation: Long,
    seq: Long,
    fromWebView: Boolean
  ) {{
    val safeGen = generation.coerceAtLeast(0L)
    val safeSeq = seq.coerceAtLeast(0L)
    val accepted = synchronized(this) {{
      if (fromWebView) {{
        if (lastAcceptedSeq > 0L && safeGen <= lastAcceptedGen) {{
          false
        }} else {{
          lastAcceptedGen = maxOf(lastAcceptedGen, safeGen)
          true
        }}
      }} else {{
        if (lastAcceptedSeq > 0L && (safeGen < lastAcceptedGen || (safeGen == lastAcceptedGen && safeSeq <= lastAcceptedSeq))) {{
          false
        }} else {{
          lastAcceptedGen = safeGen
          lastAcceptedSeq = safeSeq
          true
        }}
      }}
    }}
    if (!accepted) return

    val snap = MediaPlaybackSnapshot(
      trackId = trackId.take(64),
      title = title.take(256),
      artist = artist.take(256),
      artworkUrl = artworkUrl.take(2048),
      isPlaying = isPlaying,
      isLoading = isLoading,
      hasTrack = hasTrack,
      positionMs = positionMs.coerceAtLeast(0L),
      durationMs = durationMs.coerceAtLeast(0L),
      generation = safeGen
    )
    lastState = snap

    mainHandler.post {{
      val latest = lastState ?: return@post
      val act = webViewRef?.get()?.context as? Activity
      if (latest.isPlaying && act != null) {{
        requestNotificationPermissionIfNeeded(act)
      }}
      val svc = SanjeVibeMediaService.activeInstance
      if (svc != null) {{
        svc.applySnapshotFromBridge(latest)
        return@post
      }}
      val ctx = appContext ?: return@post
      val intent = Intent(ctx, SanjeVibeMediaService::class.java).apply {{
        action = SanjeVibeMediaService.ACTION_UPDATE
      }}
      if (latest.isPlaying && !SanjeVibeMediaService.isRunning) {{
        try {{
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {{
            ctx.startForegroundService(intent)
          }} else {{
            ctx.startService(intent)
          }}
        }} catch (_: Exception) {{}}
      }} else if (SanjeVibeMediaService.isRunning) {{
        try {{ ctx.startService(intent) }} catch (_: Exception) {{}}
      }}
    }}
  }}

  fun dispatchAction(payload: JSONObject) {{
    val actionType = payload.optString("type", "")
    if (actionType.isNotEmpty()) {{
      val value = when (actionType) {{
        "seek" -> payload.optDouble("positionSec", Double.NaN)
        "duck" -> payload.optDouble("factor", 0.25)
        else -> 0.0
      }}
      val handledByRust = try {{
        nativeDispatchAction(actionType, value)
      }} catch (_: UnsatisfiedLinkError) {{
        false
      }}
      if (handledByRust) return
    }}
    val wv = webViewRef?.get() ?: return
    val encoded = payload.toString()
    wv.post {{
      wv.evaluateJavascript(
        "window.__SANJEVIBE_MEDIA_ACTION__&&window.__SANJEVIBE_MEDIA_ACTION__(${{encoded}});void 0;",
        null
      )
    }}
  }}

  fun requestNotificationPermissionIfNeeded(activity: Activity) {{
    if (Build.VERSION.SDK_INT < 33 || notifPermissionAsked) return
    notifPermissionAsked = true
    try {{
      if (activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {{
        activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 4002)
      }}
    }} catch (_: Exception) {{}}
  }}
}}
"""

    service_kt = f"""package {pkg}

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.Uri
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL

class SanjeVibeMediaService : Service() {{
  companion object {{
    const val CHANNEL_ID = "sanjevibe_playback"
    const val NOTIFICATION_ID = 4001
    const val ACTION_UPDATE = "com.sanjevibe.app.media.UPDATE"
    const val ACTION_PLAY_PAUSE = "com.sanjevibe.app.media.PLAY_PAUSE"
    const val ACTION_NEXT = "com.sanjevibe.app.media.NEXT"
    const val ACTION_PREV = "com.sanjevibe.app.media.PREV"
    const val ACTION_STOP = "com.sanjevibe.app.media.STOP"
    private const val MAX_ARTWORK_BYTES = 2 * 1024 * 1024
    private const val MAX_ARTWORK_DIM = 512
    private const val WAKELOCK_TIMEOUT_MS = 15L * 60L * 1000L
    @Volatile var isRunning: Boolean = false
    @Volatile var activeInstance: SanjeVibeMediaService? = null
  }}

  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
  private lateinit var mediaSession: MediaSession
  private lateinit var audioManager: AudioManager
  private lateinit var notifManager: NotificationManager
  private var wakeLock: PowerManager.WakeLock? = null
  private var audioFocusRequest: AudioFocusRequest? = null
  private var hasAudioFocus = false
  private var pausedByFocusLoss = false
  private var ducked = false
  private var noisyRegistered = false
  private var isForeground = false
  private val timer = android.os.Handler(android.os.Looper.getMainLooper())
  private var bridging = false
  private val bridgeTimeout = Runnable {{
    bridging = false
    val current = SanjeVibeMediaBridge.lastState
    if (isForeground && current?.isPlaying != true) {{
      unregisterNoisy()
      releaseWakeLock()
      isForeground = false
      stopForeground(STOP_FOREGROUND_DETACH)
    }}
  }}

  private fun cancelBridge() {{
    timer.removeCallbacks(bridgeTimeout)
    bridging = false
  }}
  private var lastArtUrl: String = ""
  private var lastArtBitmap: Bitmap? = null

  private val focusListener = AudioManager.OnAudioFocusChangeListener {{ focusChange ->
    when (focusChange) {{
      AudioManager.AUDIOFOCUS_LOSS -> {{
        pausedByFocusLoss = false
        ducked = false
        abandonFocus()
        releaseWakeLock()
        SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "pause"))
      }}
      AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {{
        val playing = SanjeVibeMediaBridge.lastState?.isPlaying == true
        if (playing) pausedByFocusLoss = true
        releaseWakeLock()
        SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "pause"))
      }}
      AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {{
        ducked = true
        SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "duck").put("factor", 0.25))
      }}
      AudioManager.AUDIOFOCUS_GAIN -> {{
        if (ducked) {{
          ducked = false
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "unduck"))
        }}
        if (pausedByFocusLoss) {{
          pausedByFocusLoss = false
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "play"))
        }}
      }}
    }}
  }}

  private val noisyReceiver = object : BroadcastReceiver() {{
    override fun onReceive(context: Context?, intent: Intent?) {{
      if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {{
        if (bridging || SanjeVibeMediaBridge.lastState?.isPlaying == true) {{
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "pause"))
        }}
      }}
    }}
  }}

  override fun onCreate() {{
    super.onCreate()
    isRunning = true
    activeInstance = this
    SanjeVibeMediaBridge.setContext(applicationContext)
    audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
    notifManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "SanjeVibe::PlaybackWakeLock").apply {{
      setReferenceCounted(false)
    }}
    ensureChannel()
    mediaSession = MediaSession(this, "SanjeVibe").apply {{
      setCallback(object : MediaSession.Callback() {{
        override fun onPlay() {{
          pausedByFocusLoss = false
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "play"))
        }}
        override fun onPause() {{
          pausedByFocusLoss = false
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "pause"))
        }}
        override fun onSkipToNext() {{
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "next"))
        }}
        override fun onSkipToPrevious() {{
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "previous"))
        }}
        override fun onStop() {{
          pausedByFocusLoss = false
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "stop"))
          shutdownService()
        }}
        override fun onSeekTo(pos: Long) {{
          SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "seek").put("positionSec", pos / 1000.0))
        }}
      }})
    }}
  }}

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {{
    when (intent?.action) {{
      ACTION_PLAY_PAUSE -> SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "toggle"))
      ACTION_NEXT -> SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "next"))
      ACTION_PREV -> SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "previous"))
      ACTION_STOP -> {{
        pausedByFocusLoss = false
        SanjeVibeMediaBridge.dispatchAction(JSONObject().put("type", "stop"))
        shutdownService()
      }}
      else -> applySnapshot(SanjeVibeMediaBridge.lastState)
    }}
    return START_NOT_STICKY
  }}

  override fun onTaskRemoved(rootIntent: Intent?) {{
    if (SanjeVibeMediaBridge.lastState?.isPlaying != true) {{
      shutdownService()
    }}
    super.onTaskRemoved(rootIntent)
  }}

  override fun onDestroy() {{
    isRunning = false
    if (activeInstance === this) activeInstance = null
    cancelBridge()
    scope.cancel()
    unregisterNoisy()
    releaseWakeLock()
    abandonFocus()
    try {{
      mediaSession.isActive = false
      mediaSession.release()
    }} catch (_: Exception) {{}}
    super.onDestroy()
  }}

  override fun onBind(intent: Intent?): IBinder? = null

  private fun ensureChannel() {{
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {{
      val channel = NotificationChannel(CHANNEL_ID, "Playback", NotificationManager.IMPORTANCE_LOW).apply {{
        description = "SanjeVibe playback controls"
        setShowBadge(false)
        setSound(null, null)
        enableVibration(false)
      }}
      notifManager.createNotificationChannel(channel)
    }}
  }}

  fun applySnapshotFromBridge(snap: MediaPlaybackSnapshot?) {{
    applySnapshot(snap)
  }}

  private fun applySnapshot(snap: MediaPlaybackSnapshot?) {{
    if (snap == null || !snap.hasTrack) {{
      shutdownService()
      return
    }}
    // Buffering between tracks is not a user pause. Keep an existing
    // foreground service alive briefly, never start one from the background.
    val handoff = isForeground && snap.isLoading && !snap.isPlaying
    if (!handoff) cancelBridge()
    if (handoff && !bridging) {{
      bridging = true
      timer.postDelayed(bridgeTimeout, 30000L)
    }}
    if (snap.isPlaying) {{
      requestFocus()
      registerNoisy()
      acquireWakeLock()
    }} else if (handoff) {{
      acquireWakeLock()
    }} else {{
      unregisterNoisy()
      releaseWakeLock()
    }}

    val pbState = when {{
      snap.isLoading && snap.hasTrack -> PlaybackState.STATE_BUFFERING
      snap.isPlaying -> PlaybackState.STATE_PLAYING
      else -> PlaybackState.STATE_PAUSED
    }}
    val actions = PlaybackState.ACTION_PLAY or
      PlaybackState.ACTION_PAUSE or
      PlaybackState.ACTION_PLAY_PAUSE or
      PlaybackState.ACTION_SKIP_TO_NEXT or
      PlaybackState.ACTION_SKIP_TO_PREVIOUS or
      PlaybackState.ACTION_STOP or
      PlaybackState.ACTION_SEEK_TO
    val speed = if (snap.isPlaying) 1.0f else 0.0f
    mediaSession.setPlaybackState(
      PlaybackState.Builder()
        .setActions(actions)
        .setState(pbState, snap.positionMs, speed)
        .build()
    )
    mediaSession.isActive = true
    updateMetadata(snap, if (snap.artworkUrl == lastArtUrl) lastArtBitmap else null)

    val notif = buildNotification(snap, if (snap.artworkUrl == lastArtUrl) lastArtBitmap else null)
    if (snap.isPlaying || handoff) {{
      startForegroundCompat(notif)
    }} else if (isForeground) {{
      isForeground = false
      stopForeground(STOP_FOREGROUND_DETACH)
      notifManager.notify(NOTIFICATION_ID, notif)
    }} else {{
      notifManager.notify(NOTIFICATION_ID, notif)
    }}

    if (snap.artworkUrl.isNotEmpty() && snap.artworkUrl != lastArtUrl && isAllowedArtworkUrl(snap.artworkUrl)) {{
      val targetUrl = snap.artworkUrl
      scope.launch {{
        val bmp = fetchArtworkBounded(targetUrl) ?: return@launch
        val cur = SanjeVibeMediaBridge.lastState ?: return@launch
        if (cur.artworkUrl != targetUrl || !cur.hasTrack) return@launch
        lastArtUrl = targetUrl
        lastArtBitmap = bmp
        updateMetadata(cur, bmp)
        val refreshed = buildNotification(cur, bmp)
        notifManager.notify(NOTIFICATION_ID, refreshed)
      }}
    }}
  }}

  private fun updateMetadata(snap: MediaPlaybackSnapshot, art: Bitmap?) {{
    val mb = MediaMetadata.Builder()
      .putString(MediaMetadata.METADATA_KEY_TITLE, snap.title)
      .putString(MediaMetadata.METADATA_KEY_ARTIST, snap.artist)
      .putString(MediaMetadata.METADATA_KEY_ALBUM, "SanjeVibe")
      .putLong(MediaMetadata.METADATA_KEY_DURATION, snap.durationMs)
    if (art != null) {{
      mb.putBitmap(MediaMetadata.METADATA_KEY_ART, art)
      mb.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, art)
    }}
    mediaSession.setMetadata(mb.build())
  }}

  private fun servicePendingIntent(action: String, reqCode: Int): PendingIntent {{
    val i = Intent(this, SanjeVibeMediaService::class.java).apply {{ this.action = action }}
    return PendingIntent.getService(this, reqCode, i, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
  }}

  private fun buildNotification(snap: MediaPlaybackSnapshot, art: Bitmap?): Notification {{
    val openIntent = Intent(this, MainActivity::class.java).apply {{
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }}
    val contentPi = PendingIntent.getActivity(this, 0, openIntent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {{
      Notification.Builder(this, CHANNEL_ID)
    }} else {{
      @Suppress("DEPRECATION")
      Notification.Builder(this).setPriority(Notification.PRIORITY_LOW)
    }}
    builder
      .setSmallIcon(R.drawable.ic_sv_media_notify)
      .setContentTitle(snap.title.ifBlank {{ "SanjeVibe" }})
      .setContentText(snap.artist)
      .setContentIntent(contentPi)
      .setVisibility(Notification.VISIBILITY_PUBLIC)
      .setOnlyAlertOnce(true)
      .setOngoing(snap.isPlaying)
      .setStyle(
        Notification.MediaStyle()
          .setMediaSession(mediaSession.sessionToken)
          .setShowActionsInCompactView(0, 1, 2)
      )
      .addAction(Notification.Action.Builder(R.drawable.ic_sv_prev, "Previous", servicePendingIntent(ACTION_PREV, 1)).build())
      .addAction(
        Notification.Action.Builder(
          if (snap.isPlaying) R.drawable.ic_sv_pause else R.drawable.ic_sv_play,
          if (snap.isPlaying) "Pause" else "Play",
          servicePendingIntent(ACTION_PLAY_PAUSE, 2)
        ).build()
      )
      .addAction(Notification.Action.Builder(R.drawable.ic_sv_next, "Next", servicePendingIntent(ACTION_NEXT, 3)).build())
      .addAction(Notification.Action.Builder(R.drawable.ic_sv_stop, "Stop", servicePendingIntent(ACTION_STOP, 4)).build())
    if (art != null) {{
      builder.setLargeIcon(art)
    }}
    return builder.build()
  }}

  private fun startForegroundCompat(notification: Notification) {{
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {{
      startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    }} else {{
      startForeground(NOTIFICATION_ID, notification)
    }}
    isForeground = true
  }}

  private fun shutdownService() {{
    cancelBridge()
    unregisterNoisy()
    releaseWakeLock()
    abandonFocus()
    try {{ mediaSession.isActive = false }} catch (_: Exception) {{}}
    isForeground = false
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
  }}

  private fun requestFocus() {{
    if (hasAudioFocus) return
    val granted = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {{
      val req = audioFocusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
          AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
            .build()
        )
        .setAcceptsDelayedFocusGain(false)
        .setWillPauseWhenDucked(false)
        .setOnAudioFocusChangeListener(focusListener)
        .build()
        .also {{ audioFocusRequest = it }}
      audioManager.requestAudioFocus(req) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
    }} else {{
      @Suppress("DEPRECATION")
      audioManager.requestAudioFocus(focusListener, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
    }}
    hasAudioFocus = granted
  }}

  private fun abandonFocus() {{
    if (!hasAudioFocus) return
    hasAudioFocus = false
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {{
      audioFocusRequest?.let {{ audioManager.abandonAudioFocusRequest(it) }}
    }} else {{
      @Suppress("DEPRECATION")
      audioManager.abandonAudioFocus(focusListener)
    }}
  }}

  private fun acquireWakeLock() {{
    try {{
      wakeLock?.let {{ wl ->
        if (!wl.isHeld) wl.acquire(WAKELOCK_TIMEOUT_MS)
      }}
    }} catch (_: Exception) {{}}
  }}

  private fun releaseWakeLock() {{
    try {{
      wakeLock?.let {{ wl ->
        if (wl.isHeld) wl.release()
      }}
    }} catch (_: Exception) {{}}
  }}

  private fun registerNoisy() {{
    if (noisyRegistered) return
    val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
    if (Build.VERSION.SDK_INT >= 33) {{
      registerReceiver(noisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
    }} else {{
      registerReceiver(noisyReceiver, filter)
    }}
    noisyRegistered = true
  }}

  private fun unregisterNoisy() {{
    if (!noisyRegistered) return
    noisyRegistered = false
    try {{ unregisterReceiver(noisyReceiver) }} catch (_: Exception) {{}}
  }}

  private fun isAllowedArtworkUrl(raw: String): Boolean {{
    val uri = try {{ Uri.parse(raw) }} catch (_: Exception) {{ return false }}
    if (!"https".equals(uri.scheme, ignoreCase = true)) return false
    val host = (uri.host ?: "").trimEnd('.').lowercase()
    return listOf("ytimg.com", "ggpht.com", "googleusercontent.com")
      .any {{ host == it || host.endsWith(".$it") }}
  }}

  private fun fetchArtworkBounded(rawUrl: String): Bitmap? {{
    var conn: HttpURLConnection? = null
    return try {{
      conn = (URL(rawUrl).openConnection() as HttpURLConnection).apply {{
        connectTimeout = 5000
        readTimeout = 5000
        instanceFollowRedirects = false
      }}
      if (conn.responseCode !in 200..299) return null
      val out = ByteArrayOutputStream()
      val buf = ByteArray(8192)
      conn.inputStream.use {{ input ->
        while (true) {{
          val n = input.read(buf)
          if (n <= 0) break
          if (out.size() + n > MAX_ARTWORK_BYTES) return null
          out.write(buf, 0, n)
        }}
      }}
      val bytes = out.toByteArray()
      val bounds = BitmapFactory.Options().apply {{ inJustDecodeBounds = true }}
      BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
      var sample = 1
      while (bounds.outWidth / sample > MAX_ARTWORK_DIM || bounds.outHeight / sample > MAX_ARTWORK_DIM) {{
        sample *= 2
      }}
      val opts = BitmapFactory.Options().apply {{ inSampleSize = sample }}
      BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
    }} catch (_: Exception) {{
      null
    }} finally {{
      conn?.disconnect()
    }}
  }}
}}
"""
    (kt.parent / "SanjeVibeMediaBridge.kt").write_text(bridge_kt, encoding="utf-8")
    (kt.parent / "SanjeVibeMediaService.kt").write_text(service_kt, encoding="utf-8")


def patch_manifest(manifest_path: pathlib.Path) -> None:
    ET.register_namespace("android", "http://schemas.android.com/apk/res/android")
    ns = "{http://schemas.android.com/apk/res/android}"
    tree = ET.parse(manifest_path)
    root = tree.getroot()
    existing_perms = {
        elem.attrib.get(f"{ns}name") or elem.attrib.get("android:name") or ""
        for elem in root.findall("uses-permission")
    }
    required_perms = [
        "android.permission.FOREGROUND_SERVICE",
        "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK",
        "android.permission.POST_NOTIFICATIONS",
        "android.permission.WAKE_LOCK",
    ]
    for perm in required_perms:
        if perm not in existing_perms:
            el = ET.Element("uses-permission")
            el.set(f"{ns}name", perm)
            root.insert(0, el)
    app_elem = root.find("application")
    if app_elem is not None:
        has_svc = any(
            (s.attrib.get(f"{ns}name") or "").endswith(".SanjeVibeMediaService")
            for s in app_elem.findall("service")
        )
        if not has_svc:
            svc = ET.SubElement(app_elem, "service")
            svc.set(f"{ns}name", ".SanjeVibeMediaService")
            svc.set(f"{ns}exported", "false")
            svc.set(f"{ns}stopWithTask", "false")
            svc.set(f"{ns}foregroundServiceType", "mediaPlayback")
    tree.write(manifest_path, encoding="utf-8", xml_declaration=True)


def audit_manifest(manifest_path: pathlib.Path) -> list[str]:
    tree = ET.parse(manifest_path)
    root = tree.getroot()
    ns = "{http://schemas.android.com/apk/res/android}"
    # Enforce android:allowBackup="false" so app-private tokens & SQLite data never leak to cloud backups
    app_elem = root.find("application")
    if app_elem is not None and app_elem.attrib.get(f"{ns}allowBackup") != "false":
        app_elem.attrib[f"{ns}allowBackup"] = "false"
        ET.register_namespace("android", "http://schemas.android.com/apk/res/android")
        tree.write(manifest_path, encoding="utf-8", xml_declaration=True)
    found: list[str] = []
    for elem in root.findall("uses-permission"):
        name = elem.attrib.get(f"{ns}name") or elem.attrib.get("android:name") or ""
        if name:
            found.append(name)
            if name in FORBIDDEN_PERMISSIONS:
                raise RuntimeError(f"Forbidden high-risk permission in AndroidManifest.xml: {name}")
    return found


def self_test() -> None:
    sample_gradle = """plugins {
    id("com.android.application")
}

android {
    compileSdk = 34
    defaultConfig {
        applicationId = "com.sanjevibe.app"
        minSdk = 24
        targetSdk = 34
        versionCode = 1
        versionName = "1.0.0"
    }
    buildTypes {
        getByName("release") {
            isMinifyEnabled = true
        }
    }
}
"""
    sample_manifest = """<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-permission android:name="android.permission.INTERNET" />
    <uses-permission android:name="android.permission.WAKE_LOCK" />
    <application android:allowBackup="true" />
</manifest>
"""
    with tempfile.TemporaryDirectory() as td:
        p = pathlib.Path(td)
        g = p / "build.gradle.kts"
        rg = p / "root.build.gradle.kts"
        m = p / "AndroidManifest.xml"
        g.write_text(sample_gradle, encoding="utf-8")
        rg.write_text("buildscript {\n    dependencies {\n    }\n}\n", encoding="utf-8")
        m.write_text(sample_manifest, encoding="utf-8")
        patch_gradle(g, version_code=2, version_name="1.1.0")
        patch_gradle(g, version_code=2, version_name="1.1.0")  # idempotency check
        patch_root_gradle(rg)
        patch_root_gradle(rg)  # idempotency check
        out = g.read_text(encoding="utf-8")
        assert "compileSdk = 36" in out
        assert "targetSdk = 35" in out
        assert "useLegacyPackaging = false" in out
        assert "versionCode = 2" in out
        assert 'versionName = "1.1.0"' in out
        assert "enableV1Signing = true" in out
        assert "enableV2Signing = true" in out
        assert "enableV3Signing = true" in out
        assert 'signingConfig = signingConfigs.getByName("release")' in out
        assert "isMinifyEnabled = false" in out
        assert out.count('id("com.google.gms.google-services")') == 1
        assert out.count("androidx.credentials:credentials:1.5.0") == 1
        assert rg.read_text(encoding="utf-8").count("com.google.gms:google-services:4.4.2") == 1
        patch_manifest(m)
        patch_manifest(m)  # idempotency check
        perms = audit_manifest(m)
        assert "android.permission.INTERNET" in perms
        assert "android.permission.FOREGROUND_SERVICE" in perms
        assert "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK" in perms
        assert "android.permission.POST_NOTIFICATIONS" in perms
        assert "android.permission.WAKE_LOCK" in perms
        m_out = m.read_text(encoding="utf-8")
        assert 'allowBackup="false"' in m_out
        assert m_out.count(".SanjeVibeMediaService") == 1
        assert 'foregroundServiceType="mediaPlayback"' in m_out
        assert 'exported="false"' in m_out

        kt_dir = p / "app" / "src" / "main" / "java" / "com" / "sanjevibe" / "app"
        kt_dir.mkdir(parents=True)
        kt = kt_dir / "MainActivity.kt"
        kt.write_text(
            "package com.sanjevibe.app\n\nimport android.os.Bundle\n\nclass MainActivity : TauriActivity() {\n  override fun onCreate(savedInstanceState: Bundle?) {\n    super.onCreate(savedInstanceState)\n  }\n}\n",
            encoding="utf-8",
        )
        patch_themes_and_activity(p)
        patch_themes_and_activity(p)  # idempotency check
        write_media_service_files(p)
        write_media_service_files(p)  # idempotency check
        kt_out = kt.read_text(encoding="utf-8")
        assert "NativeMediaBridge" in kt_out
        assert "SanjeVibeMediaBridge.attach(webView)" in kt_out
        assert "SanjeVibeMediaBridge.setContext(applicationContext)" in kt_out
        assert "SanjeVibeMediaBridge.applyFromNative(" in kt_out
        assert "SanjeVibeMediaBridge.detach(svWebView)" in kt_out
        bridge_out = (kt_dir / "SanjeVibeMediaBridge.kt").read_text(encoding="utf-8")
        assert "fun applyFromNative(" in bridge_out
        assert "private external fun nativeDispatchAction(" in bridge_out
        assert "fun setContext(context: Context)" in bridge_out
        assert "lastAcceptedGen" in bridge_out
        assert "lastAcceptedSeq" in bridge_out
        assert "if (handledByRust) return" in bridge_out
        assert "svc.applySnapshotFromBridge(latest)" in bridge_out
        svc_out = (kt_dir / "SanjeVibeMediaService.kt").read_text(encoding="utf-8")
        assert "activeInstance = this" in svc_out
        assert "SanjeVibeMediaBridge.setContext(applicationContext)" in svc_out
        assert "fun applySnapshotFromBridge(" in svc_out
        svc_out = (kt_dir / "SanjeVibeMediaService.kt").read_text(encoding="utf-8")
        assert "FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK" in svc_out
        assert "RECEIVER_NOT_EXPORTED" in svc_out
        assert "FLAG_IMMUTABLE" in svc_out
        assert "PARTIAL_WAKE_LOCK" in svc_out
        assert "ACTION_AUDIO_BECOMING_NOISY" in svc_out
        assert "WAKELOCK_TIMEOUT_MS" in svc_out
        assert "val handoff = isForeground && snap.isLoading && !snap.isPlaying" in svc_out
        assert "if (snap.isPlaying || handoff)" in svc_out
        assert "timer.postDelayed(bridgeTimeout, 30000L)" in svc_out
        assert "timer.removeCallbacks(bridgeTimeout)" in svc_out
        assert (kt_dir / "SanjeVibeMediaBridge.kt").exists()
        assert (p / "app" / "src" / "main" / "res" / "drawable" / "ic_sv_media_notify.xml").exists()
        assert kt_out.count("import android.os.Bundle") == 1
        assert kt_out.count("override fun onCreate(") == 1
        assert kt_out.count("NativeAuthBridge") == 2  # class decl + instantiation
        assert "JSONObject.quote" in kt_out
        assert 'window.statusBarColor = Color.parseColor("#0B0F14")' in kt_out
        assert "Build.VERSION.SDK_INT >= 35" in kt_out
        assert "OnBackPressedCallback" in kt_out
        assert "__SANJEVIBE_ON_BACK__" in kt_out
        assert "override fun onPageStarted(" in kt_out
        assert "override fun onPageFinished(" in kt_out
        assert "injectNativeAuth(view)" in kt_out
        # Sign-in must harvest cookies from every Google auth domain, not just YouTube Music,
        # and merge them without clobbering SAPISID/SID first.
        assert 'getCookie("https://accounts.google.com")' in kt_out
        assert 'getCookie("https://www.google.com")' in kt_out
        assert "linkedMapOf<String, String>()" in kt_out
        assert "listOf(ytMusicCookie, ytWwwCookie, ytBareCookie, gCookie, aCookie)" in kt_out
        assert "https://www.youtube.com" in kt_out
        assert "https://youtube.com" in kt_out
        assert "authUser" in kt_out
        assert kt_out.count("override fun onResume(") == 1
        assert "__SANJEVIBE_ON_RESUME__" in kt_out
        assert "!cookieMap.containsKey(k)" in kt_out
        # SAPISID/SID presence is judged on the merged cookie set (YouTube Music alone only
        # carries third-party variants), never on a single domain's jar.
        assert 'listOf("SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID").any { cookieMap[it]?.isNotEmpty() == true }' in kt_out
        assert 'listOf("SID", "__Secure-1PSID", "__Secure-3PSID").any { cookieMap[it]?.isNotEmpty() == true }' in kt_out
        # No secret material may ever be written into the generated sources.
        assert "SAPISID=" not in kt_out
        assert "isTrustedAppOrigin" in kt_out
        assert "isAllowedLoginUrl" in kt_out
        assert "shouldOverrideUrlLoading" in kt_out
        assert "allowFileAccess = false" in kt_out
        assert "MIXED_CONTENT_NEVER_ALLOW" in kt_out
        assert "cleanupLoginWv()" in kt_out
        assert '"music.youtube.com".equals(parsed.host, ignoreCase = true)' in kt_out
        assert "AndroidKeyStore" in kt_out
        assert "AES/GCM/NoPadding" in kt_out
        assert "BLOCK_MODE_GCM" in kt_out
        assert "ENCRYPTION_PADDING_NONE" in kt_out
        assert "migrateLegacyPlaintextSession()" in kt_out
        assert "clearEncryptedSession()" in kt_out
        assert "deleteLegacyPlaintextSession()" in kt_out
        assert "loadSecureSession()" in kt_out
        assert "clearSecureSession()" in kt_out
        assert "MODE_PRIVATE" in kt_out
        assert "removeAllCookies" in kt_out
    print("configure-android-release.py self-test passed")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--android-dir", default="src-tauri/gen/android")
    parser.add_argument("--version-code", type=int, default=int(os.environ.get("ANDROID_VERSION_CODE", "2")))
    parser.add_argument("--version-name", default=os.environ.get("ANDROID_VERSION_NAME", "1.1.0"))
    args = parser.parse_args()

    if args.self_test:
        self_test()
        return 0

    android_dir = pathlib.Path(args.android_dir)
    gradle_path = android_dir / "app" / "build.gradle.kts"
    manifest_path = android_dir / "app" / "src" / "main" / "AndroidManifest.xml"

    if not gradle_path.exists():
        print(f"Missing {gradle_path}", file=sys.stderr)
        return 1
    if not manifest_path.exists():
        print(f"Missing {manifest_path}", file=sys.stderr)
        return 1

    patch_gradle(gradle_path, args.version_code, args.version_name)
    patch_root_gradle(android_dir / "build.gradle.kts")
    patch_themes_and_activity(android_dir)
    write_media_service_files(android_dir)
    patch_manifest(manifest_path)
    perms = audit_manifest(manifest_path)
    print(f"Patched {gradle_path} (compileSdk=36, targetSdk=35, versionCode={args.version_code}, versionName={args.version_name})")
    print(f"Audited {manifest_path} permissions: {perms}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
