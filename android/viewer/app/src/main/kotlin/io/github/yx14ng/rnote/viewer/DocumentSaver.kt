package io.github.yx14ng.rnote.viewer

import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.widget.Toast
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/**
 * Where the open document is saved, and how: to its file, through "Save as", or to a
 * recovery copy when the app goes to the background and there is no writable file. A
 * library notebook is only written over if it's still the file the editor read: if a sync
 * changed it meanwhile, the document goes to a conflict copy beside it.
 */
internal class DocumentSaver(
    private val context: Context,
    private val renderer: DocumentRenderer,
    private val recovery: Recovery,
    /** Runs once saved, with how long the save took in milliseconds. */
    private val onSaved: (EditState, Long) -> Unit,
    private val requestSaveAs: () -> Unit,
) {
    /** The file the document was opened from or last saved to, if any. */
    var currentUri: Uri? = null

    /** The name shown in the title and stored in the file. */
    var documentName = ""

    /**
     * The open notebook's path in the library, if it is one of its notebooks. Read and changed
     * by each write on the renderer's thread, so a save queued right behind another sees it.
     */
    @Volatile var libraryPath: String? = null

    /** The SHA-256 of the library notebook as the editor last read or wrote it; like [libraryPath]. */
    @Volatile var knownSha256: String? = null

    /** Whether the recovery copy is the open document's. */
    val recoveryClaim = RecoveryClaim()

    /** Runs when the document went to the conflict copy at this library path instead. */
    var onConflictCopy: (String) -> Unit = {}

    /** Runs when the open document is somewhere else now: renamed, moved, a conflict copy. */
    var onLocationChanged: () -> Unit = {}

    /** The open document is now [path] in the library (null: not in it), at [uri], named [name]. */
    fun moveTo(path: String?, uri: Uri?, name: String) {
        libraryPath = path
        if (path == null) knownSha256 = null
        currentUri = uri
        documentName = name
        onLocationChanged()
    }

    private val library = LibraryStore.forApp(context)

    /** Saves to the current file, or asks where to save it; [onDone] runs once saved. */
    fun save(onDone: (() -> Unit)? = null) {
        val uri = currentUri
        if (uri == null) {
            requestSaveAs()
        } else {
            writeTo(uri, onDone = onDone)
        }
    }

    /**
     * Saves to the file the user picked with "Save as", which becomes the current one. A
     * library notebook stays where it is: the picked file gets a copy of it.
     */
    fun saveAs(uri: Uri) {
        if (libraryPath != null) {
            saveCopyTo(uri)
            return
        }
        currentUri = uri
        documentName = DocumentFiles.displayName(context.contentResolver, uri) ?: documentName
        writeTo(uri)
    }

    /** Saves to the current file, or keeps a recovery copy if there is none. */
    fun autosave() {
        val uri = currentUri
        if (uri != null) {
            writeTo(uri, quiet = true)
        } else {
            saveRecovery()
        }
    }

    /**
     * Saves to [uri]. When [quiet], failures fall back to a recovery copy instead of asking
     * the user, since this runs while the app goes to the background.
     */
    private fun writeTo(uri: Uri, quiet: Boolean = false, onDone: (() -> Unit)? = null) {
        // Written on the renderer's thread, read back on the main one.
        var written: JSONObject? = null
        val write = { bytes: ByteArray ->
            val path = libraryPath
            if (path == null) {
                DocumentFiles.write(context.contentResolver, uri, bytes)
            } else {
                val answer = JSONObject(NativeBridge.libraryWriteNotebook(library.root.path, path, knownSha256, Build.MODEL, bytes))
                // Right away, on this thread: the next queued save compares against it.
                knownSha256 = answer.getString("sha256")
                // A conflict copy, or the notebook's new place after a move it wasn't told of yet.
                val wrote = answer.getString("path")
                if (answer.getBoolean("conflict") || wrote != path) libraryPath = wrote
                written = answer
            }
            Unit
        }
        val started = SystemClock.uptimeMillis()
        renderer.save(documentName, write) { result ->
            result
                .onSuccess { state ->
                    written?.let(::applyLibraryWrite)
                    if (recoveryClaim.mayClear()) recovery.clear()
                    onSaved(state, SystemClock.uptimeMillis() - started)
                    if (!quiet) {
                        Toast.makeText(context, R.string.saved, Toast.LENGTH_SHORT).show()
                    }
                    onDone?.invoke()
                }
                .onFailure { error ->
                    Log.e(TAG, "Saving to $uri failed", error)
                    when {
                        quiet -> saveRecovery()
                        error is SecurityException -> {
                            // Opened read-only, e.g. from another app: ask where to save instead.
                            Toast.makeText(context, R.string.save_read_only, Toast.LENGTH_LONG).show()
                            requestSaveAs()
                        }
                        else -> {
                            val text = context.getString(R.string.save_failed, ErrorText.reason(context, error))
                            Toast.makeText(context, text, Toast.LENGTH_LONG).show()
                        }
                    }
                }
        }
    }

    /**
     * Shows what writing a library notebook did: a conflict copy became the open notebook, or
     * the notebook, moved meanwhile (renamed, or by a sync), was saved at its new place.
     */
    private fun applyLibraryWrite(written: JSONObject) {
        val path = written.getString("path")
        val file = library.file(path)
        val uri = Uri.fromFile(file)
        if (written.getBoolean("conflict")) {
            moveTo(path, uri, file.name)
            onConflictCopy(path)
        } else if (uri != currentUri) {
            currentUri?.path?.let { old -> library.relativePath(File(old)) }?.let { old ->
                InkIndexFiles.move(context, old, path)
            }
            moveTo(path, uri, file.name)
        }
    }

    /** Writes a copy of the document to [uri], leaving the open notebook as it is. */
    private fun saveCopyTo(uri: Uri) {
        val name = DocumentFiles.displayName(context.contentResolver, uri) ?: documentName
        renderer.saveCopy(name, { bytes -> DocumentFiles.write(context.contentResolver, uri, bytes) }) { result ->
            result
                .onSuccess { Toast.makeText(context, R.string.copy_saved, Toast.LENGTH_SHORT).show() }
                .onFailure { error ->
                    Log.e(TAG, "Saving a copy to $uri failed", error)
                    val text = context.getString(R.string.save_failed, ErrorText.reason(context, error))
                    Toast.makeText(context, text, Toast.LENGTH_LONG).show()
                }
        }
    }

    private fun saveRecovery() {
        if (!recoveryClaim.mayWrite(recovery.exists)) {
            // Another document's copy waits there: never replaced by this one's.
            val reason = context.getString(R.string.recovery_taken)
            Toast.makeText(context, context.getString(R.string.recovery_write_failed, reason), Toast.LENGTH_LONG).show()
            return
        }
        recoveryClaim.wrote()
        val name = documentName
        val path = libraryPath
        val sha256 = knownSha256
        renderer.saveCopy(name, { bytes -> recovery.write(bytes, name, path, sha256) }) { result ->
            result.onFailure { error ->
                Log.e(TAG, "Writing the recovery copy failed", error)
                val text = context.getString(R.string.recovery_write_failed, ErrorText.reason(context, error))
                Toast.makeText(context, text, Toast.LENGTH_LONG).show()
            }
        }
    }

    companion object {
        private const val TAG = "RnoteViewer"

        /** The SHA-256 of [bytes] in lower-case hex, as `rnote-sync` writes it. */
        fun sha256Hex(bytes: ByteArray): String =
            MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}
