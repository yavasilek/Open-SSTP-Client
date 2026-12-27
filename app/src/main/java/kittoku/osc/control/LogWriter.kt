package kittoku.osc.control

import java.io.IOException
import java.io.OutputStream
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

internal class LogWriter(stream: OutputStream) {
    private val output = stream.buffered()
    private val format = SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.getDefault())

    @Synchronized
    fun write(message: String) {
        try {
            output.write(("[" + format.format(Date()) + "] $message\n").toByteArray())
        } catch (_: IOException) {
            // Revoking document permissions must not terminate a VPN session.
        }
    }

    @Synchronized
    fun close() = output.close()
}
