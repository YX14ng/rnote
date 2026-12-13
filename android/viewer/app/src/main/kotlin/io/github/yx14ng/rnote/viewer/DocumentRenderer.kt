package io.github.yx14ng.rnote.viewer

import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/** A rendered region of the document, and the last edit it includes. */
class Frame(val bitmap: Bitmap, val viewport: Viewport, val editSequence: Int)

/** A freshly opened or created document; [startAt] is where its view was when saved. */
class DocumentInfo(
    val bounds: DocumentBounds,
    val backgroundColor: Int,
    val editState: EditState,
    val settings: DocumentSettings,
    val startAt: DocumentPoint?,
)

/** The outcome of an edit; [bounds] is only set when they changed. */
class EditResult(val state: EditState, val bounds: DocumentBounds?)

/**
 * Owns the [NativeDocument] on a dedicated thread.
 *
 * All native calls happen on that single thread, in submission order, as [NativeDocument]
 * requires. So a render submitted after an edit always includes it. Results are delivered
 * on the main thread.
 */
internal class DocumentRenderer : AutoCloseable {
    private val executor: ExecutorService =
        Executors.newSingleThreadExecutor { runnable -> Thread(runnable, "rnote-document") }
    private val mainHandler = Handler(Looper.getMainLooper())

    /** Makes and writes the bytes of saves, so drawing goes on meanwhile. */
    private val writer: ExecutorService =
        Executors.newSingleThreadExecutor { runnable -> Thread(runnable, "rnote-save") }

    // Only accessed on the executor thread.
    private var document: NativeDocument? = null

    /** Replaces the current document with the one whose bytes [load] reads. */
    fun open(load: () -> ByteArray, brush: Brush?, onResult: (Result<DocumentInfo>) -> Unit) =
        replaceDocument({ NativeDocument.open(load()) }, { it.savedViewOrigin }, brush, onResult)

    /** Replaces the current document with an empty one. */
    fun createEmpty(brush: Brush?, onResult: (Result<DocumentInfo>) -> Unit) =
        replaceDocument(NativeDocument::createEmpty, { null }, brush, onResult)

    /** Runs [operation] on the document and reports the new editing state. */
    fun edit(operation: (NativeDocument) -> EditState, onResult: (Result<EditResult>) -> Unit) =
        submit(onResult) { current ->
            val state = operation(current)
            EditResult(state, if (state.boundsChanged) current.bounds else null)
        }

    /** Reads something from the document, after every operation submitted before. */
    fun <T> query(task: (NativeDocument) -> T, onResult: (Result<T>) -> Unit) = submit(onResult, task)

    /** Lets go of what the document keeps between frames, if one is open. */
    fun trimCaches() = submit<Unit>({}) { current -> current.trimCaches() }

    /** Applies [brush] to the strokes drawn from now on. */
    fun setBrush(brush: Brush) = submit<Unit>({}) { current -> current.setBrush(brush) }

    /**
     * Saves the document: takes it as it is now on its thread, makes the bytes and hands them
     * to [write] on another one, so drawing goes on meanwhile, then marks it as saved unless
     * it changed since.
     */
    fun save(fileName: String, write: (ByteArray) -> Unit, onResult: (Result<EditState>) -> Unit) {
        onDocumentThread(onResult) {
            val begun = runCatching {
                val current = checkNotNull(document) { "No document is open" }
                current to current.beginSave(fileName)
            }
            val (saved, pending) = begun.getOrElse { error ->
                mainHandler.post { onResult(Result.failure(error)) }
                return@onDocumentThread
            }
            writer.executeOrElse({
                val written = runCatching { write(pending.bytes()) }
                executor.executeOrElse({
                    val result = written.mapCatching {
                        val current = checkNotNull(document) { "No document is open" }
                        // Another document may be open by now: it isn't the one saved.
                        if (current === saved) current.markSavedAsOf(pending)
                        current.editState
                    }
                    mainHandler.post { onResult(result) }
                }) {
                    // The editor closed meanwhile: a written save is done, a failed one is told.
                    written.onFailure { error -> mainHandler.post { onResult(Result.failure(error)) } }
                }
            }) { mainHandler.post { onResult(Result.failure(closed())) } }
        }
    }

    /**
     * Serializes the document and hands the bytes to [write] without marking it as saved,
     * e.g. for a recovery copy. Like [save], the bytes are made and written off the document
     * thread, so drawing goes on meanwhile.
     */
    fun saveCopy(fileName: String, write: (ByteArray) -> Unit, onResult: (Result<Unit>) -> Unit) {
        onDocumentThread(onResult) {
            val pending = runCatching { checkNotNull(document) { "No document is open" }.beginSave(fileName) }
                .getOrElse { error ->
                    mainHandler.post { onResult(Result.failure(error)) }
                    return@onDocumentThread
                }
            writer.executeOrElse({
                val written = runCatching { write(pending.bytes()) }
                mainHandler.post { onResult(written) }
            }) { mainHandler.post { onResult(Result.failure(closed())) } }
        }
    }

    /**
     * Renders [viewport] at [width] x [height] pixels.
     *
     * [reuse] is drawn into when it has the right size; it must not be displayed anymore.
     */
    fun render(
        viewport: Viewport,
        width: Int,
        height: Int,
        reuse: Bitmap?,
        editSequence: Int,
        onFrame: (Result<Frame>) -> Unit,
    ) = submit(onFrame) { current ->
        val bitmap =
            reuse?.takeIf { it.width == width && it.height == height && !it.isRecycled }
                ?: Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        current.render(bitmap, viewport)
        Frame(bitmap, viewport, editSequence)
    }

    /**
     * Closes the document once everything submitted before ran. Saves under way still write
     * their file: the writer stops taking work only after the document thread handed it all.
     */
    override fun close() {
        executor.executeOrElse({
            document?.close()
            document = null
            writer.shutdown()
        }) {}
        executor.shutdown()
    }

    private fun replaceDocument(
        create: () -> NativeDocument,
        startAt: (NativeDocument) -> DocumentPoint?,
        brush: Brush?,
        onResult: (Result<DocumentInfo>) -> Unit,
    ) {
        onDocumentThread(onResult) {
            val result = runCatching {
                val created = create()
                document?.close()
                document = created
                brush?.let(created::setBrush)
                DocumentInfo(
                    created.bounds,
                    created.backgroundColor,
                    created.editState,
                    created.settings,
                    startAt(created),
                )
            }
            mainHandler.post { onResult(result) }
        }
    }

    private fun <T> submit(onResult: (Result<T>) -> Unit, task: (NativeDocument) -> T) {
        onDocumentThread(onResult) {
            val result = runCatching { task(checkNotNull(document) { "No document is open" }) }
            mainHandler.post { onResult(result) }
        }
    }

    /** Runs [task] on the document thread; once closed, [onResult] hears so instead. */
    private fun <T> onDocumentThread(onResult: (Result<T>) -> Unit, task: () -> Unit) =
        executor.executeOrElse(task) { mainHandler.post { onResult(Result.failure(closed())) } }

    private fun closed() = IllegalStateException("The document is closed")
}
