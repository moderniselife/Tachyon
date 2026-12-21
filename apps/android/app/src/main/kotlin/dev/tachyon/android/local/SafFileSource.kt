package dev.tachyon.android.local

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import java.io.IOException

/**
 * A folder picked with the system's "open folder" screen (ACTION_OPEN_DOCUMENT_TREE): a USB drive, an
 * SD card, or a network share another app has mounted. No storage permission is needed; the system
 * remembers the grant once the app takes it persistably ([persist]).
 */
class SafFileSource(private val context: Context, private val tree: Uri) : FileSource {
    override fun children(handle: String?): List<FileEntry> {
        val docId = handle ?: DocumentsContract.getTreeDocumentId(tree)
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, docId)
        val cols = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        val out = ArrayList<FileEntry>()
        val cursor = try {
            context.contentResolver.query(childrenUri, cols, null, null, null)
        } catch (e: IllegalArgumentException) {
            throw IOException("Can't open this folder", e)
        } ?: throw IOException("Can't open this folder")
        cursor.use {
            while (it.moveToNext()) {
                val id = it.getString(0) ?: continue
                val name = it.getString(1) ?: continue
                out += FileEntry(
                    name = name,
                    isDirectory = it.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR,
                    size = if (it.isNull(3)) 0 else it.getLong(3),
                    modified = if (it.isNull(4)) 0 else it.getLong(4),
                    uri = DocumentsContract.buildDocumentUriUsingTree(tree, id).toString(),
                    handle = id,
                )
            }
        }
        return out
    }

    companion object {
        /** Keep access to the picked folder across restarts (read only). */
        fun persist(context: Context, tree: Uri) {
            context.contentResolver.takePersistableUriPermission(tree, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }

        /** A friendly name for the root: the drive's or folder's own name when the system gives one. */
        fun displayName(context: Context, tree: Uri): String = runCatching {
            val doc = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
            context.contentResolver.query(doc, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        }.getOrNull() ?: "Local files"
    }
}
