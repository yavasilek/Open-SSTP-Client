package kittoku.osc

import android.content.DialogInterface
import android.content.Intent
import android.os.Looper
import android.view.View
import android.widget.EditText
import android.widget.Switch
import android.widget.TextView
import kittoku.osc.activity.MainActivity
import kittoku.osc.control.LiveConnection
import kittoku.osc.preference.appPreferences
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowVpnService
import org.robolectric.RuntimeEnvironment
import android.app.job.JobScheduler
import android.content.pm.PackageInfo
import android.content.pm.Signature
import android.content.pm.SigningInfo
import kittoku.osc.io.NativeClient
import kittoku.osc.io.TestClient
import kittoku.osc.preference.ProfileStore
import kittoku.osc.preference.exportProfile
import kittoku.osc.service.ACTION_VPN_CONNECT
import kittoku.osc.service.ACTION_VPN_DISCONNECT
import kittoku.osc.io.UpdatePlatform
import java.io.File
import kittoku.osc.update.ReleaseFiles
import kittoku.osc.update.Updates
import org.json.JSONObject

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "ru-rRU-w360dp-h800dp")
class NativeUiTest {
    private val controller = Robolectric.buildActivity(MainActivity::class.java)
    private val activity get() = controller.get()
    private val prefs get() = appPreferences(activity)
    private fun settle() = shadowOf(Looper.getMainLooper()).idle()
    private fun find(key: String) = activity.window.decorView.findViewWithTag<View>(key)
    private fun view(key: String) = requireNotNull(find(key)) { "Missing view $key" }
    private fun checked(key: String) = (view("value:$key") as Switch).isChecked
    private fun click(key: String) {
        assertTrue(view(key).performClick())
        settle()
    }
    private fun dialog() = requireNotNull(ShadowAlertDialog.getLatestAlertDialog())
    private fun confirm(button: Int = DialogInterface.BUTTON_POSITIVE) {
        dialog().getButton(button).performClick()
        settle()
    }
    private fun edit(key: String, text: String) {
        click(key)
        dialog().findViewById<EditText>(0x5102).setText(text)
        confirm()
    }

    @Before fun launch() {
        kittoku.osc.preference.installTestKey()
        appPreferences(RuntimeEnvironment.getApplication()).edit().putBoolean(Updates.AUTO, false).apply()
        controller.setup()
        settle()
    }

    @After fun close() {
        controller.pause().stop().destroy()
    }

    private fun createProfile() {
        click("profiles")
        click("new")
        edit("rename", "Дом:1")
        edit("HOME_HOSTNAME", "vpn.example")
        edit("HOME_USERNAME", "Тест")
        edit("HOME_PASSWORD", "pass word")
        click("save")
    }

    @Test fun createCopyEditDiscardRenameAndDelete() {
        assertTrue(ProfileStore(prefs).names.isEmpty())
        assertNull(find("menu"))
        assertNull(find("HOME_HOSTNAME"))
        assertNull(find("import"))
        createProfile()
        assertTrue(prefs.contains("PROFILE.Дом:1"))
        assertNull(find("HOME_USERNAME"))
        click("profile:Дом:1")
        edit("HOME_USERNAME", "edited")
        assertEquals("Тест", prefs.getString("HOME_USERNAME", null))
        click("back")
        confirm()
        click("profile:Дом:1")
        edit("copy", "Офис")
        assertEquals("Тест", ProfileStore(prefs).load("Офис")!!.getString("HOME_USERNAME"))
        click("profile:Офис")
        edit("rename", "Дача")
        edit("HOME_PASSWORD", "other")
        click("save")
        assertFalse(prefs.contains("PROFILE.Офис"))
        assertEquals("pass word", String(kittoku.osc.preference.Vault.open("HOME_PASSWORD", prefs.getString("HOME_PASSWORD","")!!)))
        click("home")
        assertFalse(checked("power:Дом:1"))
        assertFalse(checked("power:Дача"))
        assertNull(find("HOME_PASSWORD"))
        click("profiles")
        click("profile:Дом:1")
        click("delete")
        assertTrue(prefs.contains("PROFILE.Дом:1"))
        confirm()
        assertNull(find("profile:Дом:1"))
        assertEquals("Дача", ProfileStore(prefs).selected)
        assertEquals("other", String(kittoku.osc.preference.Vault.open("HOME_PASSWORD", prefs.getString("HOME_PASSWORD","")!!)))
    }

    @Test fun draftSurvivesRotationWithoutChangingTheActiveProfile() {
        createProfile()
        click("profile:Дом:1")
        edit("HOME_HOSTNAME", "unsaved.example")
        val handle = activity.onRetainNonConfigurationInstance() as Long
        assertTrue(handle > 0)
        val exported = JSONObject(String(requireNotNull(NativeClient.exportDraft(handle))))
        assertEquals("unsaved.example", exported.getJSONObject("stringSetting").getString("HOME_HOSTNAME"))
        controller.recreate()
        settle()
        assertEquals("vpn.example", prefs.getString("HOME_HOSTNAME", ""))
        click("save")
        assertEquals("unsaved.example", prefs.getString("HOME_HOSTNAME", ""))
        assertNull(NativeClient.exportDraft(handle))
    }

    @Test fun tileRequiresPermissionAndAValidProfileToConnect() {
        prefs.edit().putBoolean("ROOT_STATE", true).apply()
        assertEquals(2, NativeClient.tileState(prefs, false))
        prefs.edit().putBoolean("ROOT_STATE", false).apply()
        assertEquals(0, NativeClient.tileState(prefs, false))
        assertEquals(0, NativeClient.tileState(prefs, true))
        createProfile()
        assertEquals(1, NativeClient.tileState(prefs, true))
    }

    @Test fun nativeImportStreamsShortReadsAndRejectsOversizeDocuments() {
        val raw = ByteArray(32771) { it.toByte() }
        val chunks = object : java.io.ByteArrayInputStream(raw) {
            override fun read(bytes: ByteArray, off: Int, len: Int) =
                super.read(bytes, off, minOf(701, len))
        }
        assertArrayEquals(raw, TestClient.readProfile(chunks))
        val endless = object : java.io.InputStream() {
            override fun read() = error("expected buffered reads")
            override fun read(bytes: ByteArray, off: Int, len: Int) = len
        }
        assertNull(TestClient.readProfile(endless))
    }

    @Test fun nativeSnapshotPreservesAppSetsAndExcludesOtherRecords() {
        val apps = (1..1500).map { "app.$it" }.toSet()
        prefs.edit().putStringSet("ROUTE_SELECTED_APPS", apps)
            .putString("PROFILE.unrelated", "secret").putString("HOME_USERNAME", "тест").apply()
        val raw = TestClient.snapshot(prefs)
        val data = JSONObject(String(raw))
        assertEquals("тест", data.getString("HOME_USERNAME"))
        assertFalse(data.has("PROFILE.unrelated"))
        assertEquals(1500, data.getJSONArray("ROUTE_SELECTED_APPS").length())
    }

    @Test fun serviceReconcilesStaleFlagsAndRetainsFailureDetails() {
        prefs.edit().putBoolean("ROOT_STATE", true).putBoolean("TUNNEL_ESTABLISHED", true)
            .putString("HOME_STATUS", "stale").apply()
        NativeClient.service(prefs, "reconcile", "")
        assertFalse(prefs.getBoolean("ROOT_STATE", true))
        assertFalse(prefs.getBoolean("TUNNEL_ESTABLISHED", true))
        assertFalse(prefs.contains("HOME_STATUS"))
        assertNull(NativeClient.service(prefs, "start", ""))
        NativeClient.service(prefs, "error", "TLS failed")
        NativeClient.service(prefs, "stop", "")
        NativeClient.service(prefs, "reconcile", "")
        assertEquals("TLS failed", prefs.getString("HOME_STATUS", ""))
        assertTrue(NativeClient.log(null).matches(Regex("log_osc_[0-9]{14}[.]txt")))
        assertEquals(1, NativeClient.log("line\nline").count { it == '\n' })
    }

    @Test fun switchDisconnectsBeforeApplyingSecondProfile() {
        createProfile()
        click("profile:Дом:1")
        edit("HOME_HOSTNAME", "second.example")
        edit("copy", "Офис")
        click("home")
        ShadowVpnService.setPrepareResult(null)
        click("power:Дом:1")
        assertEquals(ACTION_VPN_CONNECT, shadowOf(activity).nextStartedService.action)
        prefs.edit().putBoolean("ROOT_STATE", true).apply()
        settle()
        assertTrue(checked("power:Дом:1"))
        click("power:Офис")
        assertEquals(ACTION_VPN_DISCONNECT, shadowOf(activity).nextStartedService.action)
        assertEquals("vpn.example", prefs.getString("HOME_HOSTNAME", ""))
        assertNull(shadowOf(activity).nextStartedService)
        val cache = File(activity.cacheDir, "switch").apply { mkdirs() }
        File(cache, "1.10.5.apk").writeText("pending")
        prefs.edit().putBoolean("ROOT_STATE", false).putBoolean("AUTO_UPDATE", true)
            .putBoolean("AUTO_INSTALL", true).putString("UPDATE_DEFERRED", "1.10.5")
            .putInt("UPDATE_FROM_BUILD", 56).putString("UPDATE_VERSION","1.10.5").apply()
        fun update(command: String) = NativeClient.update(prefs, null, command, "1.10.4", 56, 34,
            false, cache.absolutePath)
        assertEquals("1.10.5", update("ready"))
        assertEquals("", update("submit"))
        assertEquals("", update("resume"))
        settle()
        assertEquals("", update("submit"))
        assertEquals(ACTION_VPN_CONNECT, shadowOf(activity).nextStartedService.action)
        assertEquals("second.example", prefs.getString("HOME_HOSTNAME", ""))
        NativeClient.service(prefs, "start", "")
        assertEquals("", update("submit"))
        NativeClient.service(prefs, "stop", "")
        assertEquals("1.10.5", update("submit"))
        assertTrue(JSONObject(update("schedule")).getBoolean("resume"))
    }

    @Test fun connectionDetailsFollowLiveStateAndVisibilitySurvivesReconnect() {
        val toggle = "show_connection_details"
        fun session(up: Boolean, status: String) {
            prefs.edit().putBoolean("ROOT_STATE", up).putBoolean("TUNNEL_ESTABLISHED", up)
                .putString("HOME_STATUS", status).apply()
            settle()
        }
        fun summary() = (view("HOME_STATUS") as TextView).text.toString()

        createProfile()
        click("home")
        assertNull(find(toggle))
        prefs.edit().putBoolean("ROOT_STATE", true).apply()
        settle()
        assertNull(find(toggle))
        val link = """{"ru":true,"protocol":"TLSv1.3","suite":"AES","addresses":["10.0.0.2"],"dns":["10.0.0.1"],"routes":["0.0.0.0/0"],"apps":[]}"""
        session(true, checkNotNull(TestClient.status(link.toByteArray())))
        assertTrue(checked(toggle))
        assertTrue(summary().contains("IP-адрес  10.0.0.2"))
        assertTrue(summary().contains("TLSv1.3"))
        assertEquals("00:00:00", (view("elapsed") as TextView).text)
        assertEquals("0 Б", (view("total_bytes") as TextView).text)
        assertEquals("—", (view("public_ip") as TextView).text)
        assertFalse(summary().contains("pass word"))
        click("settings")
        assertNull(find("HOME_STATUS"))
        click("home")
        click(toggle)
        assertFalse(checked(toggle))
        assertNull(find("elapsed"))
        assertNull(find("public_ip"))
        assertTrue(checked("power:Дом:1"))
        assertNull(find("HOME_STATUS"))
        assertFalse(String(exportProfile(prefs)).contains(toggle))
        session(true, "10.0.0.3")
        assertNull(find("HOME_STATUS"))
        session(false, "VPN permission denied")
        assertEquals("VPN permission denied", summary())
        assertNull(find(toggle))
        controller.recreate()
        settle()
        session(true, "10.0.0.4")
        assertFalse(checked(toggle))
        assertNull(find("HOME_STATUS"))
        click(toggle)
        assertEquals("10.0.0.4", summary())
        session(false, "")
        assertNull(find(toggle))
        assertNull(find("HOME_STATUS"))
        assertNull(find("rx_rate"))
    }

    @Test fun timerOnlyUpdatesVisibleLabelsAndIpLookupIsOptional() {
        val session = LiveConnection()
        LiveConnection.current.set(session)
        try {
            val main = shadowOf(Looper.getMainLooper())
            // The service can establish a tunnel before the first UI frame.
            main.idleFor(java.time.Duration.ofMillis(650))
            prefs.edit().putBoolean("ROOT_STATE", true).putBoolean("TUNNEL_ESTABLISHED", true).apply()
            settle()
            val timer = view("elapsed") as TextView
            main.idleFor(java.time.Duration.ofMillis(1500))
            assertSame(timer, view("elapsed"))
            assertEquals("00:00:02", timer.text.toString())
            assertEquals("0 бит/с", (view("rx_rate") as TextView).text)
            assertEquals("0 бит/с", (view("tx_rate") as TextView).text)
            click("settings")
            assertNull(find("elapsed"))
            assertTrue(checked("lookup_public_ip"))
            click("lookup_public_ip")
            main.idleFor(java.time.Duration.ofSeconds(2))
            assertEquals("00:00:02", timer.text.toString())
            click("home")
            assertNull(find("public_ip"))
            assertEquals("00:00:04", (view("elapsed") as TextView).text)
            assertNotNull(find("rx_bytes"))
            assertNotNull(find("tx_bytes"))
            assertFalse(String(exportProfile(prefs)).contains("lookup_public_ip"))
        } finally {
            LiveConnection.current.compareAndSet(session, null)
        }
    }

    @Test fun migrateWorkingCopyByAllSettingsAndKeepBothAccounts() {
        val store = ProfileStore(prefs)
        prefs.edit().clear().putString("HOME_HOSTNAME","vpn.example").putString("HOME_PASSWORD","one").apply()
        val data = String(exportProfile(prefs))
        prefs.edit().putString("PROFILE.Старый", data).apply()
        store.migrate("Профиль")
        assertEquals(listOf("Старый"), store.names)
        assertEquals("Старый", store.selected)
        prefs.edit().remove("CURRENT_PROFILE").remove("sealed.v1/HOME_PASSWORD").putString("HOME_PASSWORD","two").apply()
        store.migrate("Профиль")
        store.migrate("Профиль")
        assertEquals(2, store.names.size)
        assertEquals("one", store.load("Старый")!!.getString("HOME_PASSWORD"))
        assertEquals("two", store.load(store.selected)!!.getString("HOME_PASSWORD"))
    }

    @Test fun reconcilePreservesAnActiveService() {
        NativeClient.service(prefs,"created","")
        try {
            NativeClient.service(prefs,"start","")
            NativeClient.service(prefs,"reconcile","")
            assertTrue(prefs.getBoolean("ROOT_STATE",false))
        } finally { NativeClient.service(prefs,"stop","") }
        assertFalse(prefs.getBoolean("ROOT_STATE",true))
    }

    @Test fun failedEncryptionLeavesLegacyPreferencesIntact() {
        val field = kittoku.osc.preference.Vault::class.java.getDeclaredField("cached").apply { isAccessible = true }
        val original = field.get(null)
        prefs.edit().clear().putString("HOME_HOSTNAME","vpn.example")
            .putString("HOME_PASSWORD","legacy").putString("PROXY_PASSWORD","proxy").apply()
        val before = prefs.all
        try {
            field.set(null, javax.crypto.spec.SecretKeySpec(ByteArray(3), "AES"))
            assertThrows(kittoku.osc.preference.StorageFailure::class.java) { NativeClient.migrate(prefs, "Home") }
            assertEquals(before, prefs.all)
        } finally { field.set(null, original) }
    }

    @Test fun migrationProtectsBothPasswordsAndRejectsRecordSwaps() {
        val secret = "private-密🔐"
        val profile = """{"stringSetting":{"HOME_HOSTNAME":"vpn.example","HOME_PASSWORD":"$secret"}}"""
        prefs.edit().putString("PROFILE.Home",profile).putString("CURRENT_PROFILE","Home")
            .putString("HOME_PASSWORD",secret).putString("PROXY_PASSWORD","proxy-secret").apply()
        NativeClient.migrate(prefs, "Home")
        val sealed = prefs.all
        assertFalse(sealed.toString().contains(secret))
        assertFalse(sealed.toString().contains("proxy-secret"))
        assertEquals(secret, ProfileStore(prefs).load("Home")!!.getString("HOME_PASSWORD"))
        NativeClient.migrate(prefs, "Home")
        assertEquals(sealed, prefs.all)
        val proxy = prefs.getString("PROXY_PASSWORD", "")!!
        prefs.edit().putString("HOME_PASSWORD",proxy).apply()
        assertThrows(kittoku.osc.preference.StorageFailure::class.java) { TestClient.snapshot(prefs) }
        assertEquals(proxy,prefs.getString("HOME_PASSWORD",""))
    }

    @Test fun settingsDialogsAndAppNavigation() {
        click("profiles")
        click("new")
        edit("HOME_HOSTNAME", "vpn.example")
        assertTrue(checked("ROUTE_DO_ADD_DEFAULT_ROUTE"))
        assertNull(find("SSL_DO_VERIFY"))
        assertFalse(view("ROUTE_SELECTED_APPS").isEnabled)
        edit("SSL_PORT", "8443")
        click("PPP_AUTH_PROTOCOLS")
        assertTrue(dialog().listView.isItemChecked(0))
        dialog().listView.setItemChecked(0, false)
        confirm()
        click("show_advanced_settings")
        assertTrue(checked("SSL_DO_VERIFY"))
        assertFalse(view("SSL_CERT_DIR").isEnabled)
        click("SSL_DO_SPECIFY_CERT")
        assertTrue(view("SSL_CERT_DIR").isEnabled)
        click("SSL_CERT_DIR")
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, shadowOf(activity).nextStartedActivityForResult.intent.action)
        click("SSL_DO_SPECIFY_CERT")
        click("SSL_VERSION")
        dialog().listView.setItemChecked(1, true)
        confirm()
        click("ROUTE_DO_ENABLE_APP_BASED_RULE")
        click("ROUTE_SELECTED_APPS")
        edit("search", "Android")
        click("back")
        assertTrue(checked("show_advanced_settings"))
        click("ROUTE_DO_ENABLE_APP_BASED_RULE")
        click("save")
        assertEquals("8443", prefs.getString("SSL_PORT", null))
        assertEquals(setOf("MSCHAPv2"), prefs.getStringSet("PPP_AUTH_PROTOCOLS", null))
        assertTrue(prefs.getString("SSL_VERSION", null)!!.startsWith("TLSv1."))
    }

    @Test fun settingsSchedulerAndFileIntents() {
        click("settings")
        assertNotNull(find("tile"))
        assertNotNull(find("check_update"))
        assertNull(find("unattended"))
        prefs.edit().putLong("UPDATE_LAST",System.currentTimeMillis()).apply()
        click("automatic")
        assertTrue(checked("automatic"))
        assertFalse(checked("unattended"))
        val scheduler = activity.getSystemService(JobScheduler::class.java)
        assertTrue(scheduler.allPendingJobs.single().isPersisted)
        click("automatic")
        assertTrue(scheduler.allPendingJobs.isEmpty())
        createProfile()
        click("profile:Дом:1")
        click("export")
        confirm()
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, shadowOf(activity).nextStartedActivityForResult.intent.action)
        click("back")
        click("import")
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, shadowOf(activity).nextStartedActivityForResult.intent.action)
    }

    @Test fun projectAndDownloadsFollowTheRenamedRepository() {
        click("settings")
        click("project")
        val link = shadowOf(activity).nextStartedActivity
        val repo = "yavasilek/Open-SSTP-Client-Rust"
        assertEquals(Intent.ACTION_VIEW, link.action)
        assertEquals("https://github.com/$repo", link.dataString)
        val release = """{"tag_name":"v1.10.5","draft":false,"prerelease":false,"html_url":"https://github.com/$repo/releases/tag/v1.10.5"}"""
        val plan = JSONObject(String(TestClient.updatePlan(release.toByteArray(), "1.10.4", true)!!))
        assertEquals("https://raw.githubusercontent.com/$repo/v1.10.5/downloads/", plan.getString("base"))
        assertEquals("Open-SSTP-1.10.5-arm64.apk", plan.getString("name"))
        assertEquals("SHA256SUMS-1.10.5.txt", plan.getString("sums"))
    }

    @Test fun installationReusesOneBufferAndWritesExactlyTheVerifiedBytes() {
        val bytes = ByteArray(65537) { it.toByte() }
        val file = File(activity.cacheDir, "stage.apk").apply { writeBytes(bytes) }
        val hash = java.security.MessageDigest.getInstance("SHA-256").digest(bytes)
            .joinToString("") { "%02x".format(it) }
        prefs.edit().putString("UPDATE_SHA256", hash).apply()
        val session = object : java.io.ByteArrayOutputStream() {
            var previous: ByteArray? = null
            var writes = 0
            override fun write(data: ByteArray, offset: Int, length: Int) {
                if (previous != null) assertSame(previous, data)
                previous = data
                writes++
                super.write(data, offset, length)
            }
        }
        assertTrue(NativeClient.stage(prefs, file.absolutePath, session))
        assertTrue(session.writes > 1)
        assertTrue(session.previous!!.size <= 16384)
        assertArrayEquals(bytes, session.toByteArray())
    }

    @Test fun updateRejectsMismatchedSignersPackageVersionAndChecksum() {
        val directory = File(activity.cacheDir, "checks").apply { mkdirs() }
        val target = File(directory, "1.10.5.apk")
        val sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  Open-SSTP-1.10.5.apk"
        val release = """{"tag_name":"v1.10.5","draft":false,"prerelease":false,
            "html_url":"https://github.com/yavasilek/Open-SSTP-Client-Rust/releases/tag/v1.10.5"}"""
        fun info(code: Long, cert: String = "abcd", name: String = "kittoku.osc") = PackageInfo().apply {
            packageName = name
            versionName = "1.10.5"
            longVersionCode = code
            signingInfo = SigningInfo().also { shadowOf(it).setSignatures(arrayOf(Signature(cert))) }
        }
        val platform = object : UpdatePlatform {
            var candidate = info(57)
            var manifest = sums
            var payload = "abc"
            var network = true
            override fun download(url: String, path: String, limit: Int): ByteArray {
                assertTrue(network)
                if (path.isEmpty()) {
                    if (url.endsWith("SHA256SUMS-1.10.5.txt")) return manifest.toByteArray()
                    assertEquals("https://api.github.com/repositories/1487729565/releases/latest", url)
                    return release.toByteArray()
                }
                assertTrue(url.endsWith("/Open-SSTP-1.10.5.apk"))
                File(path).writeText(payload)
                return byteArrayOf()
            }
            override fun metadata(path: String) = ReleaseFiles.packages(info(56), candidate)
        }
        fun run(action: String = "check") = NativeClient.update(prefs, platform, action,
            "1.10.4", 56, 34, false, directory.absolutePath)
        for (bad in listOf("00  Open-SSTP-1.10.5.apk", "$sums\n$sums", "$sums.old")) {
            platform.manifest = bad
            assertEquals("invalid", run())
        }
        platform.manifest = sums
        for (bad in listOf(info(57,"abcd","other"),info(57,"1234"),info(56),
            info(55),info(57).apply { versionName = "1.10.6" },info(57).apply { signingInfo = null })) {
            platform.candidate = bad
            assertEquals("invalid", run())
            assertTrue(directory.listFiles()!!.isEmpty())
        }
        platform.candidate = info(57)
        platform.payload = "bad"
        assertEquals("invalid", run())
        assertFalse(target.exists())
        platform.payload = "abc"
        val result = run()
        assertEquals("ready", result)
        assertEquals("abc", target.readText())
        assertEquals("notify", run("work:check"))
        run("cleanup")
        assertTrue(target.isFile)
        platform.network = false
        assertEquals("verified", run("verify"))
        assertEquals("1.10.5", run("ready"))
        assertEquals("", run("submit"))
        run("enable")
        run("unattended")
        assertEquals("1.10.5", run("submit"))
        prefs.edit().putBoolean("ROOT_STATE", true).apply()
        assertEquals("", run("manual"))
        assertEquals("", run("submit"))
        assertEquals("", run("deliver"))
        assertEquals("", run("resume"))
        NativeClient.service(prefs, "stop", "")
        // Offline revalidation on disconnect. The platform forbids any network operation.
        assertEquals("verified", run("resume"))
        assertEquals("1.10.5", run("work:resume"))
        prefs.edit().putBoolean("ROOT_STATE", true).apply()
        assertEquals("", run("work:resume"))
        NativeClient.service(prefs, "stop", "")
        assertEquals("1.10.5", run("deliver"))
        run("submitted")
        assertEquals("", run("resume"))
        run("deliver")
        run("confirm")
        assertEquals("", run("resume"))
        run("unattended")
        run("deliver")
        run("disable")
        assertEquals("", run("resume"))
        val session = java.io.ByteArrayOutputStream()
        assertTrue(NativeClient.stage(prefs, target.absolutePath, session))
        assertEquals("abc", session.toString())
        target.writeText("changed")
        assertFalse(NativeClient.stage(prefs, target.absolutePath, java.io.ByteArrayOutputStream()))
        assertEquals("invalid", run("verify"))
        assertEquals("", run("ready"))
        prefs.edit().putString("UPDATE_VERSION", "../1.10.5").putInt("UPDATE_FROM_BUILD", 56).apply()
        assertEquals("invalid", run("verify"))
    }
}
