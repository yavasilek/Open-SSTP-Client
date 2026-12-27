package kittoku.osc.service

import android.content.ComponentName
import android.content.SharedPreferences
import android.net.VpnService
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import androidx.annotation.RequiresApi
import kittoku.osc.preference.appPreferences
import kittoku.osc.preference.CURRENT_PROFILE
import kittoku.osc.preference.OscPrefKey
import kittoku.osc.io.NativeClient


@RequiresApi(Build.VERSION_CODES.N)
internal class SstpTileService : TileService() {
    private val prefs by lazy {
        appPreferences(this)
    }

    private val listener by lazy {
        SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == OscPrefKey.ROOT_STATE || key == CURRENT_PROFILE) {
                updateTileState()
            }
        }
    }

    private fun tileState(): Int {
        val active = prefs.getBoolean(OscPrefKey.ROOT_STATE, false)
        if (!NativeClient.available) return if (active) Tile.STATE_ACTIVE else Tile.STATE_UNAVAILABLE
        val granted = !active && VpnService.prepare(this) == null
        return try { NativeClient.tileState(prefs, granted) }
        catch (_: kittoku.osc.preference.StorageFailure) { Tile.STATE_UNAVAILABLE }
    }

    private fun updateTileState() {
        qsTile?.apply {
            state = tileState()
            updateTile()
        }
    }

    override fun onTileAdded() {
        requestListeningState(this, ComponentName(this, SstpTileService::class.java))
    }

    override fun onStartListening() {
        SstpVpnService.reconcile(prefs)
        updateTileState()

        prefs.registerOnSharedPreferenceChangeListener(listener)
    }

    override fun onStopListening() {
        prefs.unregisterOnSharedPreferenceChangeListener(listener)
    }

    override fun onClick() {
        when (tileState()) {
            Tile.STATE_ACTIVE -> dispatchVpn(ACTION_VPN_DISCONNECT)
            Tile.STATE_INACTIVE -> dispatchVpn(ACTION_VPN_CONNECT)
        }
    }
}
