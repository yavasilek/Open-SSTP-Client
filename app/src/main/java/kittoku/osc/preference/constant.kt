package kittoku.osc.preference

// Keys referenced directly by the Android components. Native settings
// define the full profile schema, defaults and import/export allowlist.
internal object OscPrefKey {
    const val TUNNEL_ESTABLISHED = "TUNNEL_ESTABLISHED"
    const val HOME_STATUS = "HOME_STATUS"
    const val LOG_DIR = "LOG_DIR"
    const val LOG_DO_SAVE_LOG = "LOG_DO_SAVE_LOG"
    const val ROOT_STATE = "ROOT_STATE"
    const val ROUTE_DO_SHOW_BACKGROUND_APPS = "ROUTE_DO_SHOW_BACKGROUND_APPS"
    const val SSL_CERT_DIR = "SSL_CERT_DIR"
}

internal const val PROFILE_KEY_HEADER = "PROFILE."
