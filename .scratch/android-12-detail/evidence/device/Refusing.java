package org.yezi.refusing;
import android.database.*; import android.os.*; import android.provider.DocumentsContract.*; import java.io.*;
/** Test only. Creates documents that cannot be written ("refuse") or that are always full ("full"). */
public final class Refusing extends android.provider.DocumentsProvider {
    static final java.util.Set<String> docs = new java.util.TreeSet<>();
    static final String[] ROOT = {Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE, Root.COLUMN_FLAGS, Root.COLUMN_MIME_TYPES, Root.COLUMN_ICON};
    static final String[] DOC = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_FLAGS, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED};
    public boolean onCreate() { return true; }
    public Cursor queryRoots(String[] p) {
        MatrixCursor c = new MatrixCursor(p != null ? p : ROOT);
        for (String id : new String[]{"refuse", "full"}) c.newRow().add(Root.COLUMN_ROOT_ID, id).add(Root.COLUMN_DOCUMENT_ID, id)
            .add(Root.COLUMN_TITLE, "test-" + id).add(Root.COLUMN_FLAGS, Root.FLAG_SUPPORTS_CREATE | Root.FLAG_LOCAL_ONLY)
            .add(Root.COLUMN_MIME_TYPES, "*/*").add(Root.COLUMN_ICON, android.R.drawable.ic_menu_save);
        return c;
    }
    private void row(MatrixCursor c, String id) {
        boolean dir = !id.contains("/");
        c.newRow().add(Document.COLUMN_DOCUMENT_ID, id).add(Document.COLUMN_DISPLAY_NAME, dir ? "test-" + id : id.substring(id.indexOf('/') + 1))
            .add(Document.COLUMN_MIME_TYPE, dir ? Document.MIME_TYPE_DIR : "application/octet-stream")
            .add(Document.COLUMN_FLAGS, dir ? Document.FLAG_DIR_SUPPORTS_CREATE : Document.FLAG_SUPPORTS_WRITE | Document.FLAG_SUPPORTS_DELETE)
            .add(Document.COLUMN_SIZE, 0).add(Document.COLUMN_LAST_MODIFIED, 0L);
    }
    public Cursor queryDocument(String id, String[] p) { MatrixCursor c = new MatrixCursor(p != null ? p : DOC); row(c, id); return c; }
    public Cursor queryChildDocuments(String parent, String[] p, String sort) {
        MatrixCursor c = new MatrixCursor(p != null ? p : DOC);
        for (String id : docs) if (id.startsWith(parent + "/")) row(c, id);
        return c;
    }
    public boolean isChildDocument(String parent, String id) { return id.startsWith(parent + "/"); }
    public String createDocument(String parent, String mime, String name) { docs.add(parent + "/" + name); return parent + "/" + name; }
    public void deleteDocument(String id) { docs.remove(id); android.util.Log.i("refusing", "deleted " + id); }
    public ParcelFileDescriptor openDocument(String id, String mode, CancellationSignal s) throws FileNotFoundException {
        android.util.Log.i("refusing", "open " + id + " " + mode);
        if (id.startsWith("full/")) return ParcelFileDescriptor.open(new File("/dev/full"), ParcelFileDescriptor.MODE_WRITE_ONLY);
        throw new FileNotFoundException("refused");
    }
}
