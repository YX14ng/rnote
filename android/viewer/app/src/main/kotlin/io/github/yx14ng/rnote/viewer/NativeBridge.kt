package io.github.yx14ng.rnote.viewer

import android.graphics.Bitmap

/**
 * JNI entry points implemented in `crates/rnote-android/src/jni_bridge.rs`.
 *
 * Only [NativeDocument] calls the document functions, since it upholds the invariants the
 * native side relies on; [LibraryStore] calls the library ones.
 */
internal object NativeBridge {
    init {
        System.loadLibrary("rnote_android")
    }

    /** Loads a document and returns its handle. Throws on invalid files. */
    @JvmStatic external fun open(rnoteBytes: ByteArray): Long

    /** Creates an empty document and returns its handle. */
    @JvmStatic external fun newDocument(): Long

    /** Document bounds as `[minX, minY, maxX, maxY]`. */
    @JvmStatic external fun bounds(handle: Long): DoubleArray

    /** The top-left corner of what the view showed when the document was saved, as `[x, y]`. */
    @JvmStatic external fun savedViewOrigin(handle: Long): DoubleArray

    /** The document background as an `android.graphics.Color` int. */
    @JvmStatic external fun backgroundColor(handle: Long): Int

    /** Page size, layout and background; see [DocumentSettings.fromArray]. */
    @JvmStatic external fun documentSettings(handle: Long): DoubleArray

    /** Sets the format of new text and of the text being edited. Returns the packed state. */
    @JvmStatic external fun setTextFormat(
        handle: Long,
        fontFamily: String,
        fontSize: Double,
        bold: Boolean,
        italic: Boolean,
        alignment: Int,
    ): Int

    /** Sets the style and fill of new shapes. Returns the packed editing state. */
    @JvmStatic external fun setShapeStyle(handle: Long, rough: Boolean, filled: Boolean, fillArgb: Int): Int

    @JvmStatic external fun setPageSize(handle: Long, widthMm: Double, heightMm: Double): Int

    @JvmStatic external fun setLayout(handle: Long, layout: Int): Int

    /** Sets the background color, pattern, pattern color and pattern spacing (document units). */
    @JvmStatic external fun setBackground(
        handle: Long,
        argb: Int,
        pattern: Int,
        patternArgb: Int,
        patternSize: Double,
    ): Int

    @JvmStatic external fun setPageBorders(handle: Long, show: Boolean): Int
    @JvmStatic external fun addPage(handle: Long): Int

    // Handwriting search: the index is a file per notebook in the app's cache.
    /** The pen strokes of the document, for [inkPendingOf], which frees them; only it may use the result. */
    @JvmStatic external fun inkStrokes(handle: Long): Long

    /**
     * The fragments of writing in [strokes] (from [inkStrokes]) that [indexPath], in
     * [language], has no reading of, as JSON; on any thread. Frees [strokes].
     */
    @JvmStatic external fun inkPendingOf(strokes: Long, indexPath: String, language: String): String

    @JvmStatic external fun inkAddAll(indexPath: String, language: String, readingsJson: String)

    /** Takes the writing and the text boxes out on the document's thread, for [inkSearchRun]. */
    @JvmStatic external fun inkSearchBegin(handle: Long): Long

    /**
     * Where [query] is in what [inkSearchBegin] took, as JSON, in reading order; on any thread.
     * Frees [search], which must not be used again.
     */
    @JvmStatic external fun inkSearchRun(search: Long, indexPath: String, query: String): String
    @JvmStatic external fun inkLanguage(indexPath: String, fallback: String): String

    /** The selection's bounds as `[minX, minY, maxX, maxY]`, or empty if nothing is selected. */
    @JvmStatic external fun selectionBounds(handle: Long): DoubleArray

    /** Gives the selected strokes a color. Returns the packed editing state. */
    @JvmStatic external fun recolorSelection(handle: Long, argb: Int): Int

    /**
     * Turns the replacement of brush strokes that look like shapes on or off; strokes smaller
     * than [minSizePx] screen pixels are kept. Returns the packed editing state.
     */
    @JvmStatic external fun setShapeRecognition(handle: Long, enabled: Boolean, minSizePx: Double): Int

    /** The editing state, packed as in [EditState.fromFlags]. */
    @JvmStatic external fun editState(handle: Long): Int

    /** Renders the region at ([x], [y]) in document coordinates into [target]. */
    @JvmStatic external fun render(handle: Long, target: Bitmap, x: Double, y: Double, zoom: Double)

    /** Like [render], drawn whole without touching the frame the canvas keeps, e.g. for page thumbnails. */
    @JvmStatic external fun renderWhole(handle: Long, target: Bitmap, x: Double, y: Double, zoom: Double)

    /**
     * Feeds stylus [samples] (`x, y, pressure, time`: document coordinates and milliseconds
     * since boot) to the engine. Returns the editing state packed as in [EditState.fromFlags].
     */
    @JvmStatic external fun handlePen(
        handle: Long,
        phase: Int,
        tool: Int,
        samples: DoubleArray,
        x: Double,
        y: Double,
        zoom: Double,
        viewWidth: Int,
        viewHeight: Int,
    ): Int

    /**
     * Replaces the brush stroke being drawn with the shape it looks like, if shape recognition
     * is on and it looks like one. Returns the packed editing state.
     */
    @JvmStatic external fun snapToShape(
        handle: Long,
        x: Double,
        y: Double,
        zoom: Double,
        viewWidth: Int,
        viewHeight: Int,
    ): Int

    /** Switches the pen-side tool, see [Tool]. Returns the packed editing state. */
    @JvmStatic external fun setTool(handle: Long, tool: Int): Int

    /** Sets the shape the shaper draws, see [Shape]. Returns the packed editing state. */
    @JvmStatic external fun setShape(handle: Long, shape: Int): Int

    /** Sets the look of brush strokes, see [BrushStyle]. Returns the packed editing state. */
    @JvmStatic external fun setBrushStyle(handle: Long, style: Int, constantWidth: Boolean): Int

    /** Sets what the eraser removes, see [EraserStyle]. Returns the packed editing state. */
    @JvmStatic external fun setEraserStyle(handle: Long, style: Int): Int

    /** Runs a [SelectionAction]. Returns the packed editing state. */
    @JvmStatic external fun selection(handle: Long, action: Int): Int

    /** Feeds an [EditingKey] to the current pen. Returns the packed editing state. */
    @JvmStatic external fun handleKey(handle: Long, key: Int, shift: Boolean, ctrl: Boolean): Int

    /** Feeds a character key with modifiers, e.g. Ctrl+A in the text tool. */
    @JvmStatic external fun handleCharKey(handle: Long, codePoint: Int, shift: Boolean, ctrl: Boolean): Int

    /** Toggles a [TextEmphasis] on the selected text. Returns the packed editing state. */
    @JvmStatic external fun textEmphasis(handle: Long, emphasis: Int): Int

    /** Colors the selected text. Returns the packed editing state. */
    @JvmStatic external fun colorSelectedText(handle: Long, argb: Int): Int

    /**
     * What is selected, as `"<mime type>\n<data>"`, or null if nothing is. With [cut], it is
     * removed from the document.
     */
    @JvmStatic external fun copy(handle: Long, cut: Boolean): String?

    /** Pastes Rnote stroke content centered at ([x], [y]). Returns the packed editing state. */
    @JvmStatic external fun pasteStrokeContent(handle: Long, json: String, x: Double, y: Double): Int

    /** Pastes text in a text box starting at ([x], [y]). Returns the packed editing state. */
    @JvmStatic external fun pasteText(handle: Long, text: String, x: Double, y: Double): Int

    /** Pastes an encoded image centered at ([x], [y]). Returns the packed editing state. */
    @JvmStatic external fun pasteImage(handle: Long, bytes: ByteArray, x: Double, y: Double): Int

    /** Inserts committed text at the text tool's cursor. Returns the packed editing state. */
    @JvmStatic external fun handleText(handle: Long, text: String): Int

    /** Marks the document as having unsaved changes. Returns the packed editing state. */
    @JvmStatic external fun markModified(handle: Long): Int

    /** Lets go of the rasters and the frame kept between frames; the next one makes them again. */
    @JvmStatic external fun trimCaches(handle: Long)

    @JvmStatic external fun undo(handle: Long): Int

    @JvmStatic external fun redo(handle: Long): Int

    /** Sets the color (an `android.graphics.Color` int) and width of new brush strokes. */
    @JvmStatic external fun setBrush(handle: Long, argb: Int, width: Double)

    /**
     * Starts exporting the document as a PDF titled [title], a page per sheet; on the
     * document's thread. The export handle goes to [pdfExportFinish] or [pdfExportCancel].
     */
    /** Sets the eraser's side in document units. Returns the packed editing state. */
    @JvmStatic external fun setEraserWidth(handle: Long, width: Double): Int

    @JvmStatic external fun pdfExportBegin(
        handle: Long,
        title: String,
        onWhitePaper: Boolean,
        firstSheet: Int,
        lastSheet: Int,
    ): Long

    /** How many sheets the export has. */
    @JvmStatic external fun pdfExportTotal(job: Long): Int

    /** Draws the export's next sheet; returns how many are drawn. */
    @JvmStatic external fun pdfExportDrawNext(job: Long): Int

    /** The export's PDF; closes it. */
    @JvmStatic external fun pdfExportFinish(job: Long): ByteArray

    /** Drops the export; closes it. */
    @JvmStatic external fun pdfExportCancel(job: Long)

    /** Takes the document as it is now to save it; returns the save, for [saveWait]. */
    @JvmStatic external fun saveBegin(handle: Long, fileName: String): Long

    /** How many changes the document had when [save] began, for [markSavedAsOf]. */
    @JvmStatic external fun saveEditsOf(save: Long): Long

    /** The `.rnote` bytes of [save], once made, on any thread; [save] is done afterwards. */
    @JvmStatic external fun saveWait(save: Long): ByteArray

    /** Marks the document as saved unless it changed after the save that saw [edits] began. */
    @JvmStatic external fun markSavedAsOf(handle: Long, edits: Long)

    /** Frees the document. The handle must not be used afterwards. */
    @JvmStatic external fun close(handle: Long)

    /** Runs a JSON request on the library at [root]; returns the JSON answer, throws on errors. */
    @JvmStatic external fun libraryCall(root: String, request: String): String

    /** A PNG of the notebook's first page, at most [sizePx] wide and high, or null. */
    @JvmStatic external fun libraryThumbnail(rnoteBytes: ByteArray, sizePx: Int): ByteArray?

    /**
     * Saves the open notebook to [path] in the library at [root], or to a conflict copy beside
     * it if the file isn't the one with hash [expectedSha256] anymore; returns the JSON
     * `{"path", "sha256", "conflict"}`, throws on errors.
     */
    @JvmStatic external fun libraryWriteNotebook(
        root: String,
        path: String,
        expectedSha256: String?,
        device: String,
        bytes: ByteArray,
    ): String

    /** The `.rnote` bytes of an empty notebook set up as [setupJson] says; throws on errors. */
    @JvmStatic external fun newNotebook(setupJson: String, fileName: String): ByteArray

    /** Like [newNotebook], with [image] (PNG, JPEG, ...) across the top of the first page. */
    @JvmStatic external fun imageNotebook(setupJson: String, image: ByteArray, fileName: String): ByteArray

    /** The setup JSON last remembered in [file] for [folder] (null = outside any folder), or the default. */
    @JvmStatic external fun notebookDefaults(file: String, folder: String?): String

    /** Remembers [setupJson] in [file] for the next notebook of [folder]; throws on errors. */
    @JvmStatic external fun rememberNotebookDefaults(file: String, folder: String?, setupJson: String)

    /** The number of pages of [pdf], or -1 if it needs a (different) [password]; throws if it can't be read. */
    @JvmStatic external fun pdfPageCount(pdf: ByteArray, password: String?): Int

    /**
     * Starts importing pages [firstPage] (0-based) up to [endPage] (excluded) of [pdf] as a
     * notebook set up as [setupJson] says; returns a handle for the calls below, which
     * [pdfImportClose] must free exactly once. Throws if the PDF or the pages can't be read.
     */
    @JvmStatic external fun pdfImportBegin(
        pdf: ByteArray,
        password: String?,
        setupJson: String,
        firstPage: Int,
        endPage: Int,
        vector: Boolean,
    ): Long

    /** Imports the next page; false once every page is imported. Blocks while it works. */
    @JvmStatic external fun pdfImportNext(handle: Long): Boolean

    /** The `.rnote` bytes of the notebook with the imported pages. */
    @JvmStatic external fun pdfImportFinish(handle: Long, fileName: String): ByteArray

    /** Frees the import at [handle], finished or cancelled. */
    @JvmStatic external fun pdfImportClose(handle: Long)

    /** The number of sheets of the document, or -1 for one without sheets. */
    @JvmStatic external fun pageCount(handle: Long): Int

    /** `[width, height]` of a sheet, in document coordinates. */
    @JvmStatic external fun pageSheet(handle: Long): DoubleArray

    /** Whether each sheet has something on it. */
    @JvmStatic external fun pagesWithContent(handle: Long): BooleanArray

    /** Removes the sheets [pages] (0-based) and what is on them; undoable. */
    @JvmStatic external fun removePages(handle: Long, pages: IntArray): Int

    /** Inserts [count] blank sheets before sheet [at]; undoable. */
    @JvmStatic external fun insertBlankPages(handle: Long, at: Int, count: Int): Int

    /** Moves sheet [from] to be sheet [to], the ones between making room; undoable. */
    @JvmStatic external fun movePage(handle: Long, from: Int, to: Int): Int

    /** Puts a copy of sheet [page] right after it; undoable. */
    @JvmStatic external fun duplicatePage(handle: Long, page: Int): Int

    /**
     * Starts reading pages [firstPage] (0-based) up to [endPage] (excluded) of [pdf] as wide
     * as the sheets of the document at [handle]; returns a pages handle that goes to either
     * [insertPdfPages] or [pdfPagesClose], exactly once. Throws if the PDF can't be read.
     */
    @JvmStatic external fun pdfPagesBegin(
        handle: Long,
        pdf: ByteArray,
        password: String?,
        firstPage: Int,
        endPage: Int,
        vector: Boolean,
    ): Long

    /** Reads the next page; false once every page is read. Blocks while it works. */
    @JvmStatic external fun pdfPagesNext(pages: Long): Boolean

    /** Inserts the pages read so far before sheet [at] and frees [pages]; undoable. */
    @JvmStatic external fun insertPdfPages(handle: Long, pages: Long, at: Int): Int

    /** Frees [pages] that won't be inserted. */
    @JvmStatic external fun pdfPagesClose(pages: Long)

    /**
     * Creates the notebook [path] in the library at [root] with [bytes], whole or not at
     * all and never replacing a file, while no sync writes; throws on errors.
     */
    @JvmStatic external fun libraryCreateNotebook(root: String, path: String, bytes: ByteArray)

    /** Syncs the library at [root] with Google Drive; returns the JSON outcome. Blocks on the network. */
    @JvmStatic external fun syncRun(root: String, statePath: String, device: String, token: String): String

    /** Revokes the access [token], signing out of Google Drive; throws on errors. Blocks on the network. */
    @JvmStatic external fun syncRevoke(token: String)
}
