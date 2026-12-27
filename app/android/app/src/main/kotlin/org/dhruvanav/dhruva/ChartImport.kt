// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.database.ContentObserver
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Why a document could not be opened, without its name: Dart puts the
 * file's path in front, so the name would show twice.
 */
internal fun openFailedMessage(e: Exception): String =
    e.message?.takeIf { it.isNotBlank() } ?: "could not be opened"

/**
 * The broadcasts that say a storage volume (an SD card) came or went. The
 * receiver needs `addDataScheme("file")` or none of them arrive.
 */
internal val VOLUME_ACTIONS = listOf(
    Intent.ACTION_MEDIA_MOUNTED,
    Intent.ACTION_MEDIA_UNMOUNTED,
    Intent.ACTION_MEDIA_REMOVED,
    Intent.ACTION_MEDIA_BAD_REMOVAL,
    Intent.ACTION_MEDIA_EJECT,
)

/**
 * Channel `org.dhruvanav.dhruva/chart_import` (lib/charts/...): lists a
 * folder the user picked and opens its files. Nothing is decided here:
 * Rust plans, checks space, copies and moves into place. Every file is
 * opened read-only, so the user's own files are never written.
 *
 * Errors come back as `result.error(code, message, null)`; the message
 * starts with the name of the file or folder that failed, except for
 * `openFd`, whose caller adds the file's path itself.
 */
class ChartImport(
    private val activity: Activity,
    messenger: BinaryMessenger,
) {
    companion object {
        const val CHANNEL = "org.dhruvanav.dhruva/chart_import"

        /** One event per volume broadcast, while Dart listens. */
        const val VOLUMES = "org.dhruvanav.dhruva/volumes"
        private const val REQ_TREE = 0x4331
        private const val REQ_FILES = 0x4332

        /** Wait this long for a provider that is still loading a folder. */
        private const val LOADING_TIMEOUT_S = 60L

        /** Folders deeper than this are not walked (a link loop guard). */
        private const val MAX_DEPTH = 32

        /** Folders listed at once. */
        private const val LIST_THREADS = 8

        private val DOC_COLUMNS = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
    }

    private val main = Handler(Looper.getMainLooper())

    /** Listing and opening can block on a provider: never on the UI thread. */
    private val pool: ExecutorService = Executors.newCachedThreadPool()

    /** The picker the user is in now; one at a time. */
    private var pendingPick: MethodChannel.Result? = null

    private val resolver get() = activity.contentResolver

    private var volumeReceiver: BroadcastReceiver? = null

    private val channel = MethodChannel(messenger, CHANNEL)

    private val importListener: (String, Any?) -> Unit = { method, arg ->
        main.post { channel.invokeMethod(method, arg) }
    }

    init {
        channel.setMethodCallHandler(::onCall)
        // The import service tells Dart how a job ended, or that Android
        // refused to start it. It may call from any thread.
        ChartImportService.listener = importListener
        EventChannel(messenger, VOLUMES).setStreamHandler(
            object : EventChannel.StreamHandler {
                override fun onListen(arguments: Any?, events: EventChannel.EventSink) {
                    watchVolumes(events)
                }

                override fun onCancel(arguments: Any?) {
                    stopWatchingVolumes()
                }
            },
        )
    }

    // --- volume events (an SD card put in or taken out) ---

    private fun watchVolumes(events: EventChannel.EventSink) {
        stopWatchingVolumes()
        val receiver = object : BroadcastReceiver() {
            // Delivered on the main thread (the default handler).
            override fun onReceive(context: Context, intent: Intent) {
                events.success(intent.action)
            }
        }
        val filter = IntentFilter().apply {
            VOLUME_ACTIONS.forEach { addAction(it) }
            addDataScheme("file")
        }
        if (Build.VERSION.SDK_INT >= 33) {
            activity.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            activity.registerReceiver(receiver, filter)
        }
        volumeReceiver = receiver
    }

    private fun stopWatchingVolumes() {
        val r = volumeReceiver ?: return
        volumeReceiver = null
        try {
            activity.unregisterReceiver(r)
        } catch (e: IllegalArgumentException) {
            // Already gone.
        }
    }

    private fun onCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "libraryDirs" -> libraryDirs(result)
            "pickTree" -> pickTree(call.argument<String>("initialUri"), result)
            "pickFiles" -> pickFiles(result)
            "listTree" -> {
                val uri = call.argument<String>("uri")
                if (uri == null) result.error("bad_args", "no folder given", null)
                else listTree(uri, result)
            }
            "startImport" -> {
                val id = call.argument<String>("id")
                if (id == null) result.error("bad_args", "no import given", null)
                else {
                    ChartImportService.start(activity, id, call.argument<String>("title") ?: "charts")
                    result.success(null)
                }
            }
            "statFiles" -> {
                val uris = call.argument<List<String>>("uris")
                if (uris == null) result.error("bad_args", "no files given", null)
                else statFiles(uris, result)
            }
            "releaseGrants" -> {
                val keep = call.argument<List<String>>("keep") ?: emptyList()
                releaseGrants(keep.toSet())
                result.success(null)
            }
            "openFd" -> {
                val uri = call.argument<String>("docUri")
                if (uri == null) result.error("bad_args", "no file given", null)
                else openFd(uri, result)
            }
            else -> result.notImplemented()
        }
    }

    /** Hand the picker's answer on. True if it was one of ours. */
    fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQ_TREE && requestCode != REQ_FILES) return false
        val result = pendingPick ?: return true
        pendingPick = null
        if (resultCode != Activity.RESULT_OK || data == null) {
            result.success(null) // the user backed out
            return true
        }
        if (requestCode == REQ_TREE) finishPickTree(data, result)
        else finishPickFiles(data, result)
        return true
    }

    // --- libraryDirs ---

    /** `<app files>/Charts` on each mounted volume, internal first. */
    private fun libraryDirs(result: MethodChannel.Result) {
        try {
            val dirs = activity.getExternalFilesDirs(null)
                .filterNotNull()
                .filter { Environment.getExternalStorageState(it) == Environment.MEDIA_MOUNTED }
                .map { File(it, "Charts").also { c -> c.mkdirs() }.absolutePath }
            result.success(dirs)
        } catch (e: Exception) {
            result.error("library_dirs", "Charts folder: ${e.message}", null)
        }
    }

    // --- pickTree ---

    private fun pickTree(initialUri: String?, result: MethodChannel.Result) {
        if (!claimPicker(result)) return
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
            .addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        if (initialUri != null) {
            intent.putExtra(DocumentsContract.EXTRA_INITIAL_URI, Uri.parse(initialUri))
        }
        startPicker(intent, REQ_TREE, result)
    }

    private fun finishPickTree(data: Intent, result: MethodChannel.Result) {
        val uri = data.data
        if (uri == null) {
            result.success(null)
            return
        }
        keepGrant(uri)
        pool.execute {
            val name = try {
                val doc = DocumentsContract.buildDocumentUriUsingTree(
                    uri, DocumentsContract.getTreeDocumentId(uri),
                )
                resolver.query(
                    doc, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                    null, null, null,
                )?.use { if (it.moveToFirst()) it.getString(0) else null }
            } catch (_: Exception) {
                null
            } ?: uri.lastPathSegment?.substringAfterLast(':') ?: "Charts"
            reply {
                result.success(mapOf("uri" to uri.toString(), "name" to name))
            }
        }
    }

    // --- source permission ---

    /**
     * Keep the read permission the picker gave for [uri], so a stopped
     * import can resume and a service keeps reading after the app is
     * swiped away. A failure is ignored: the temporary grant still works
     * while the app is open.
     */
    private fun keepGrant(uri: Uri) {
        try {
            resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: Exception) {
        }
    }

    /**
     * Give back every persisted read grant whose URI is not in [keep]
     * (Android keeps only a small number of them per app).
     */
    private fun releaseGrants(keep: Set<String>) {
        for (p in resolver.persistedUriPermissions) {
            if (p.uri.toString() in keep) continue
            try {
                resolver.releasePersistableUriPermission(p.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (_: Exception) {
            }
        }
    }

    // --- pickFiles ---

    private fun pickFiles(result: MethodChannel.Result) {
        if (!claimPicker(result)) return
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            .addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
            )
        startPicker(intent, REQ_FILES, result)
    }

    private fun finishPickFiles(data: Intent, result: MethodChannel.Result) {
        val uris = ArrayList<Uri>()
        data.clipData?.let { c -> for (i in 0 until c.itemCount) c.getItemAt(i).uri?.let(uris::add) }
        if (uris.isEmpty()) data.data?.let(uris::add)
        uris.forEach(::keepGrant)
        pool.execute {
            val out = ArrayList<Map<String, Any?>>()
            for (u in uris) {
                val last = u.lastPathSegment?.substringAfterLast('/') ?: u.toString()
                try {
                    var found = false
                    resolver.query(u, DOC_COLUMNS, null, null, null)?.use { c ->
                        if (c.moveToFirst()) {
                            found = true
                            out.add(
                                mapOf(
                                    "uri" to u.toString(),
                                    "name" to (c.getString(1) ?: last),
                                    "size" to (if (c.isNull(3)) -1L else c.getLong(3)),
                                    "modifiedMs" to (if (c.isNull(4)) 0L else c.getLong(4)),
                                ),
                            )
                        }
                    }
                    if (!found) {
                        reply { result.error("pick_failed", "$last: the provider gave no details", null) }
                        return@execute
                    }
                } catch (e: Exception) {
                    reply { result.error("pick_failed", "$last: ${e.message}", null) }
                    return@execute
                }
            }
            reply { result.success(out) }
        }
    }

    // --- statFiles ---

    /**
     * Size and time of each document now, in the order given; null for one
     * that cannot be read any more (a resume leaves it out).
     */
    private fun statFiles(uris: List<String>, result: MethodChannel.Result) {
        pool.execute {
            val out = uris.map { u ->
                try {
                    resolver.query(Uri.parse(u), DOC_COLUMNS, null, null, null)?.use { c ->
                        if (c.moveToFirst() && !c.isNull(3)) {
                            mapOf(
                                "uri" to u,
                                "size" to c.getLong(3),
                                "modifiedMs" to (if (c.isNull(4)) 0L else c.getLong(4)),
                            )
                        } else null
                    }
                } catch (_: Exception) {
                    null
                }
            }
            reply { result.success(out) }
        }
    }

    // --- listTree ---

    /**
     * Every file below the picked folder: one query per folder, on
     * [LIST_THREADS] threads at once (a provider answers one folder slowly,
     * many together faster). Folders are not returned. Waits while a
     * provider says it is still loading.
     */
    private fun listTree(uriStr: String, result: MethodChannel.Result) {
        pool.execute {
            try {
                val tree = Uri.parse(uriStr)
                val rootId = DocumentsContract.getTreeDocumentId(tree)
                val found = ParallelWalk(LIST_THREADS, MAX_DEPTH) { folderId, prefix ->
                    children(tree, folderId, prefix)
                }.walk(rootId)
                val out = found.map {
                    mapOf(
                        "relPath" to it.relPath,
                        "docUri" to DocumentsContract.buildDocumentUriUsingTree(tree, it.id).toString(),
                        "size" to it.size,
                        "modifiedMs" to it.modifiedMs,
                    )
                }
                reply { result.success(out) }
            } catch (e: Exception) {
                val folder = Uri.parse(uriStr).lastPathSegment?.substringAfterLast(':')
                    ?.ifEmpty { null } ?: "the folder"
                reply { result.error("list_failed", "$folder: ${e.message}", null) }
            }
        }
    }

    /** One folder's entries for [ParallelWalk]. */
    private fun children(tree: Uri, folderId: String, prefix: String): List<Child> {
        val out = ArrayList<Child>()
        queryChildren(tree, folderId, prefix) { c ->
            val id = c[0] as? String
            val name = c[1] as? String
            if (id == null || name == null) {
                throw IllegalStateException("${prefix.ifEmpty { "the folder" }}: a file has no id")
            }
            out.add(
                Child(
                    id, name, c[2] == DocumentsContract.Document.MIME_TYPE_DIR,
                    c[3] as Long, c[4] as Long,
                ),
            )
        }
        return out
    }

    /** One folder's children: [id, name, mime, size, modifiedMs]. */
    private fun queryChildren(
        tree: Uri,
        folderId: String,
        where: String,
        each: (Array<Any?>) -> Unit,
    ) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, folderId)
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(LOADING_TIMEOUT_S)
        val here = where.ifEmpty { "the folder" }
        while (true) {
            val rows = ArrayList<Array<Any?>>()
            val cursor = resolver.query(childrenUri, DOC_COLUMNS, null, null, null)
                ?: throw IllegalStateException("$here: the provider gave no list")
            // The cursor must stay open while we wait: it is what the
            // provider notifies when it has finished loading.
            cursor.use { c ->
                val latch = CountDownLatch(1)
                val observer = object : ContentObserver(main) {
                    override fun onChange(selfChange: Boolean) = latch.countDown()
                }
                c.registerContentObserver(observer)
                try {
                    val loading = c.extras?.getBoolean(DocumentsContract.EXTRA_LOADING, false) == true
                    while (c.moveToNext()) {
                        val name = c.getString(1)
                            ?: throw IllegalStateException("$here: a file has no name")
                        rows.add(
                            arrayOf(
                                c.getString(0), name, c.getString(2),
                                if (c.isNull(3)) -1L else c.getLong(3),
                                if (c.isNull(4)) 0L else c.getLong(4),
                            ),
                        )
                    }
                    if (!loading) {
                        rows.forEach(each)
                        return
                    }
                    val left = deadline - System.nanoTime()
                    if (left <= 0 || !latch.await(left, TimeUnit.NANOSECONDS)) {
                        throw IllegalStateException("$here: the provider is still loading")
                    }
                } finally {
                    c.unregisterContentObserver(observer)
                }
            }
        }
    }

    // --- openFd ---

    /**
     * A read-only descriptor for Rust, detached: this process no longer
     * closes it, and Rust owns it from here (it becomes a `File`).
     */
    private fun openFd(docUri: String, result: MethodChannel.Result) {
        pool.execute {
            try {
                val pfd = resolver.openFileDescriptor(Uri.parse(docUri), "r")
                    ?: throw IllegalStateException("could not be opened")
                val fd = pfd.detachFd()
                reply { result.success(fd) }
            } catch (e: Exception) {
                reply { result.error("open_failed", openFailedMessage(e), null) }
            }
        }
    }

    // --- helpers ---

    private fun claimPicker(result: MethodChannel.Result): Boolean {
        if (pendingPick != null) {
            result.error("busy", "a picker is already open", null)
            return false
        }
        pendingPick = result
        return true
    }

    @Suppress("DEPRECATION") // FlutterActivity's result hook is the old one.
    private fun startPicker(intent: Intent, code: Int, result: MethodChannel.Result) {
        try {
            activity.startActivityForResult(intent, code)
        } catch (e: Exception) {
            pendingPick = null
            result.error("no_picker", "no file picker: ${e.message}", null)
        }
    }

    /** Answer Flutter on the main thread. */
    private fun reply(block: () -> Unit) {
        main.post(block)
    }

    fun dispose() {
        // Only ours: a newer activity may have set its own already.
        if (ChartImportService.listener === importListener) ChartImportService.listener = null
        stopWatchingVolumes()
        pool.shutdown()
    }
}
