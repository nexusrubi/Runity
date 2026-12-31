package com.snakeengine.editor;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;

/** The app itself is written in Rust. This part only opens Android's file picker and copies what was picked to the inbox folder. */
public class MainActivity extends NativeActivity {
    private static final int PICK = 71;

    /** Called from Rust, on another thread. */
    public void pick() {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            i.addCategory(Intent.CATEGORY_OPENABLE);
            i.setType("*/*");
            i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            try {
                startActivityForResult(i, PICK);
            } catch (android.content.ActivityNotFoundException e) {
                copy(new ArrayList<>());
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK) return;
        ArrayList<Uri> l = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            ClipData c = data.getClipData();
            if (c != null) for (int i = 0; i < c.getItemCount(); i++) l.add(c.getItemAt(i).getUri());
            else if (data.getData() != null) l.add(data.getData());
        }
        new Thread(() -> copy(l)).start();
    }

    /** The folder gets its final name last, so the app never sees half of a file. An empty folder means nothing was picked. */
    private void copy(ArrayList<Uri> l) {
        File inbox = new File(getFilesDir(), "inbox");
        String id = Long.toString(System.currentTimeMillis());
        File tmp = new File(inbox, "." + id);
        tmp.mkdirs();
        for (Uri u : l) {
            File f = new File(tmp, name(u));
            try (InputStream in = getContentResolver().openInputStream(u); OutputStream out = new FileOutputStream(f)) {
                byte[] b = new byte[1 << 16];
                for (int n; (n = in.read(b)) > 0; ) out.write(b, 0, n);
            } catch (Exception e) {
                android.util.Log.e("snake", "copy " + u, e);
                f.delete();
            }
        }
        tmp.renameTo(new File(inbox, id));
    }

    private String name(Uri u) {
        String n = null;
        try (Cursor c = getContentResolver().query(u, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) n = c.getString(0);
        } catch (Exception e) {
            android.util.Log.w("snake", "name " + u, e);
        }
        if (n == null) n = u.getLastPathSegment();
        if (n == null || n.isEmpty()) n = "file";
        n = n.replace('/', '_');
        // A leading dot would hide the file.
        return n.startsWith(".") ? "_" + n : n;
    }
}
