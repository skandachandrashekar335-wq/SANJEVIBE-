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
            "import android.graphics.Color",
            "import android.os.Bundle",
            "import android.view.Gravity",
            "import android.view.ViewGroup",
            "import android.webkit.CookieManager",
            "import android.webkit.JavascriptInterface",
            "import android.webkit.WebView",
            "import android.webkit.WebViewClient",
            "import android.widget.Button",
            "import android.widget.LinearLayout",
            "import android.widget.TextView",
            "import androidx.core.view.WindowCompat",
            "import androidx.credentials.CredentialManager",
            "import androidx.credentials.CustomCredential",
            "import androidx.credentials.GetCredentialRequest",
            "import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption",
            "import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential",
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
            '    WindowCompat.setDecorFitsSystemWindows(window, true)\n'
            '    window.statusBarColor = Color.parseColor("#0B0F14")\n'
            '    window.navigationBarColor = Color.parseColor("#0B0F14")\n'
            '    val controller = WindowCompat.getInsetsController(window, window.decorView)\n'
            '    controller.isAppearanceLightStatusBars = false\n'
            '    controller.isAppearanceLightNavigationBars = false\n'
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
                "\n  private var svWebView: WebView? = null\n\n"
                "  override fun onWebViewCreate(webView: WebView) {\n"
                "    super.onWebViewCreate(webView)\n"
                "    svWebView = webView\n"
                '    webView.addJavascriptInterface(NativeAuthBridge(), "SanjeVibeAndroidAuth")\n'
                "    webView.post {\n"
                "      webView.evaluateJavascript(\n"
                '        "window.__SANJEVIBE_NATIVE_AUTH__={signInWithGoogle:function(){return new Promise(function(res,rej){window.__svAuthResolve=res;window.__svAuthReject=rej;window.SanjeVibeAndroidAuth.signIn();});},signInYouTubeMusic:function(){return new Promise(function(res,rej){window.__svYtResolve=res;window.__svYtReject=rej;window.SanjeVibeAndroidAuth.signInYouTubeMusic();});}};void 0;",\n'
                "        null\n"
                "      )\n"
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
                "    @JavascriptInterface\n"
                "    fun signIn() {\n"
                "      val wv = svWebView ?: return\n"
                "      CoroutineScope(Dispatchers.Main).launch {\n"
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
                "        var settled = false\n"
                "        val dialog = Dialog(this@MainActivity, android.R.style.Theme_Black_NoTitleBar_Fullscreen)\n"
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
                "            dialog.dismiss()\n"
                "          }\n"
                "        }\n"
                "        bar.addView(title)\n"
                "        bar.addView(cancelBtn)\n"
                "        val loginWv = WebView(this@MainActivity).apply {\n"
                "          layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)\n"
                "          settings.javaScriptEnabled = true\n"
                "          settings.domStorageEnabled = true\n"
                '          settings.userAgentString = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"\n'
                "          CookieManager.getInstance().setAcceptCookie(true)\n"
                "          CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)\n"
                "          webViewClient = object : WebViewClient() {\n"
                "            override fun onPageFinished(view: WebView, url: String) {\n"
                '              if (settled || !url.startsWith("https://music.youtube.com")) return\n'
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
                '                val quoted = JSONObject.quote(merged)\n'
                '                val authUserParam = try { android.net.Uri.parse(url).getQueryParameter("authuser") } catch (_: Exception) { null }\n'
                '                val authUser = if (!authUserParam.isNullOrBlank()) JSONObject.quote(authUserParam) else "null"\n'
                '                wv.post { wv.evaluateJavascript("window.__svYtResolve&&window.__svYtResolve({cookie:$quoted,authUser:$authUser})", null) }\n'
                "                dialog.dismiss()\n"
                "              }\n"
                "            }\n"
                "          }\n"
                '          loadUrl("https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com")\n'
                "        }\n"
                "        dialog.setOnCancelListener {\n"
                "          if (!settled) {\n"
                "            settled = true\n"
                '            val quotedErr = JSONObject.quote("YouTube Music sign-in cancelled.")\n'
                '            wv.post { wv.evaluateJavascript("window.__svYtReject&&window.__svYtReject(new Error($quotedErr))", null) }\n'
                "          }\n"
                "        }\n"
                "        root.addView(bar)\n"
                "        root.addView(loginWv)\n"
                "        dialog.setContentView(root)\n"
                "        dialog.show()\n"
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
