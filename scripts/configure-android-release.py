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
                '    webView.addJavascriptInterface(NativeAuthBridge(), "SanjeVibeAndroidAuth")\n'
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
        perms = audit_manifest(m)
        assert perms == ["android.permission.INTERNET", "android.permission.WAKE_LOCK"]
        assert 'allowBackup="false"' in m.read_text(encoding="utf-8")

        kt_dir = p / "app" / "src" / "main" / "java" / "com" / "sanjevibe" / "app"
        kt_dir.mkdir(parents=True)
        kt = kt_dir / "MainActivity.kt"
        kt.write_text(
            "package com.sanjevibe.app\n\nimport android.os.Bundle\n\nclass MainActivity : TauriActivity() {\n  override fun onCreate(savedInstanceState: Bundle?) {\n    super.onCreate(savedInstanceState)\n  }\n}\n",
            encoding="utf-8",
        )
        patch_themes_and_activity(p)
        patch_themes_and_activity(p)  # idempotency check
        kt_out = kt.read_text(encoding="utf-8")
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
    perms = audit_manifest(manifest_path)
    print(f"Patched {gradle_path} (compileSdk=36, targetSdk=35, versionCode={args.version_code}, versionName={args.version_name})")
    print(f"Audited {manifest_path} permissions: {perms}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
