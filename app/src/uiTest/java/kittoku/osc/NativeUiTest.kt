package kittoku.osc

import android.content.DialogInterface
import android.content.Intent
import android.os.Looper
import android.view.View
import android.widget.EditText
import android.widget.Switch
import kittoku.osc.activity.MainActivity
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
import org.robolectric.shadows.ShadowPopupMenu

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
        controller.setup()
        settle()
    }

    @After fun close() {
        controller.pause().stop().destroy()
    }

    @Test fun saveLoadReplaceAndDelete() {
        assertFalse(checked("power"))
        edit("HOME_HOSTNAME", "vpn.example")
        edit("HOME_USERNAME", "Тест")
        edit("HOME_PASSWORD", "pass word")
        click("profiles")
        edit("save", "Дом:1")
        assertTrue(prefs.contains("PROFILE.Дом:1"))
        edit("save", "Дом:1")
        confirm()
        click("home")
        edit("HOME_USERNAME", "edited")
        click("profiles")
        click("profile:Дом:1")
        confirm()
        assertEquals("Тест", prefs.getString("HOME_USERNAME", null))
        assertEquals("pass word", prefs.getString("HOME_PASSWORD", null))
        click("profiles")
        click("profile:Дом:1")
        confirm(DialogInterface.BUTTON_NEUTRAL)
        confirm()
        assertFalse(prefs.contains("PROFILE.Дом:1"))
        assertNull(find("profile:Дом:1"))
    }

    @Test fun settingsDialogsAndAppNavigation() {
        click("settings")
        assertTrue(checked("ROUTE_DO_ADD_DEFAULT_ROUTE"))
        assertNull(find("SSL_DO_VERIFY"))
        assertFalse(view("ROUTE_SELECTED_APPS").isEnabled)
        edit("SSL_PORT", "8443")
        assertEquals("8443", prefs.getString("SSL_PORT", null))
        click("PPP_AUTH_PROTOCOLS")
        assertTrue(dialog().listView.isItemChecked(0))
        dialog().listView.setItemChecked(0, false)
        confirm()
        assertEquals(setOf("MSCHAPv2"), prefs.getStringSet("PPP_AUTH_PROTOCOLS", null))
        click("show_advanced_settings")
        assertTrue(checked("SSL_DO_VERIFY"))
        assertFalse(view("SSL_CERT_DIR").isEnabled)
        click("SSL_DO_SPECIFY_CERT")
        assertTrue(view("SSL_CERT_DIR").isEnabled)
        click("SSL_CERT_DIR")
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, shadowOf(activity).nextStartedActivityForResult.intent.action)
        click("SSL_VERSION")
        dialog().listView.setItemChecked(1, true)
        confirm()
        assertTrue(prefs.getString("SSL_VERSION", null)!!.startsWith("TLSv1."))
        click("ROUTE_DO_ENABLE_APP_BASED_RULE")
        click("ROUTE_SELECTED_APPS")
        edit("search", "Android")
        click("back")
        assertTrue(checked("show_advanced_settings"))
    }

    @Test fun menuAndFileIntents() {
        click("menu")
        assertEquals(6, ShadowPopupMenu.getLatestPopupMenu().menu.size())
        ShadowPopupMenu.getLatestPopupMenu().dismiss()
        click("profiles")
        click("export")
        confirm()
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, shadowOf(activity).nextStartedActivityForResult.intent.action)
        click("import")
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, shadowOf(activity).nextStartedActivityForResult.intent.action)
    }
}
