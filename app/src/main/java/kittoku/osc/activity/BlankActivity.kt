package kittoku.osc.activity

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import kittoku.osc.R

internal const val EXTRA_KEY_CERT = "CERT"
internal const val EXTRA_KEY_FILENAME = "FILENAME"

// Notification entry point for saving the peer certificate via the system picker.
class BlankActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState != null) return
        val picker = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/x-x509-ca-cert")
            .putExtra(Intent.EXTRA_TITLE, intent.getStringExtra(EXTRA_KEY_FILENAME))
        try {
            startActivityForResult(picker, 1)
        } catch (_: android.content.ActivityNotFoundException) {
            Toast.makeText(this, R.string.unavailable, Toast.LENGTH_LONG).show()
            finish()
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data
        val bytes = intent.getByteArrayExtra(EXTRA_KEY_CERT)
        if (resultCode == RESULT_OK && uri != null && bytes != null) {
            runCatching {
                checkNotNull(contentResolver.openOutputStream(uri)).use { it.write(bytes) }
            }.onFailure { Toast.makeText(this, R.string.document_error, Toast.LENGTH_LONG).show() }
        }
        finish()
    }
}
