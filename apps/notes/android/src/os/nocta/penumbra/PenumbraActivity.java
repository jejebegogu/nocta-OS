// Android-Teil von Penumbra: gibt den Stift mit allen Zwischenpunkten weiter, wählt Dateien über den
// Android-Dialog und meldet, was Systemleisten und Tastatur verdecken.
package os.nocta.penumbra;

import android.app.Activity;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.ImageDecoder;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.util.Log;
import android.view.Display;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Locale;
import org.qtproject.qt.android.bindings.QtActivity;

public class PenumbraActivity extends QtActivity {
    private static final int OPEN = 7101, SAVE = 7102, SAVE_MANY = 7103;
    // Samsungs eigene Aktionen, solange die Stifttaste gedrückt ist
    private static final int SPEN_DOWN = 211, SPEN_UP = 212, SPEN_MOVE = 213, SPEN_CANCEL = 214;
    private static final int HOVER = 0, DOWN = 1, MOVE = 2, UP = 3, LEAVE = 4, CANCEL = 5;

    private static native void pen(long ms, int phase, boolean rubber, boolean button, float x, float y, float pressure);
    private static native void insets(int left, int top, int right, int bottom, int keyboard);
    private static native void picked(String tag, String path);
    private static native void saved(boolean ok, String name);

    private volatile boolean ready = false; // main() läuft, native Aufrufe sind erlaubt
    private String tag = "", waiting = null;
    private String[] files = {};
    private String mime = "";
    private boolean dropFingers = false;
    private final int[] at = new int[2];

    @Override
    public void onCreate(Bundle state) {
        super.onCreate(state);
        final View root = getWindow().getDecorView();
        root.setOnApplyWindowInsetsListener((v, w) -> { report(w); return v.onApplyWindowInsets(w); });
        root.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> { if (v.getRootWindowInsets() != null) report(v.getRootWindowInsets()); });
        fastScreen();
        if (state != null) return;
        // Reste vom letzten Mal, bevor Neues ankommt: main() läuft erst später und nähme es sonst mit weg
        final File[] old = new File(getCacheDir(), "eingang").listFiles();
        if (old != null) for (File d : old) {
            final File[] in = d.listFiles();
            if (in != null) for (File f : in) f.delete();
            d.delete();
        }
        take(getIntent());
    }

    // Stift so flüssig wie möglich: höchste Bildrate, die der Bildschirm bei dieser Auflösung kann
    private void fastScreen() {
        final Display d = getDisplay();
        if (d == null) return;
        final Display.Mode now = d.getMode();
        float best = 0;
        for (Display.Mode m : d.getSupportedModes())
            if (m.getPhysicalWidth() == now.getPhysicalWidth() && m.getPhysicalHeight() == now.getPhysicalHeight()) best = Math.max(best, m.getRefreshRate());
        final WindowManager.LayoutParams p = getWindow().getAttributes();
        p.preferredRefreshRate = best;
        getWindow().setAttributes(p);
    }

    // Penumbra ist immer dunkel, auch wenn das Gerät hell eingestellt ist
    private void lightIcons() {
        final WindowInsetsController c = getWindow().getInsetsController();
        if (c != null) c.setSystemBarsAppearance(0, WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
    }

    @Override
    public void onWindowFocusChanged(boolean has) {
        super.onWindowFocusChanged(has);
        if (has) lightIcons();
    }

    // ---- aus C++ ----

    public void start() {
        runOnUiThread(() -> {
            ready = true;
            lightIcons();
            final WindowInsets w = getWindow().getDecorView().getRootWindowInsets();
            if (w != null) report(w);
            if (waiting != null) { picked("import", waiting); waiting = null; }
        });
    }

    public void open(final String forTag, final String mimes) {
        runOnUiThread(() -> {
            tag = forTag;
            final Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            i.addCategory(Intent.CATEGORY_OPENABLE);
            i.setType("*/*");
            i.putExtra(Intent.EXTRA_MIME_TYPES, mimes.split(" "));
            launch(i, OPEN);
        });
    }

    // Eine Datei: Name und Ort fragen. Mehrere: Ordner fragen
    public void save(final String paths, final String type) {
        runOnUiThread(() -> {
            files = paths.split("\n");
            mime = type;
            if (files.length == 1) {
                final Intent i = new Intent(Intent.ACTION_CREATE_DOCUMENT);
                i.addCategory(Intent.CATEGORY_OPENABLE);
                i.setType(type);
                i.putExtra(Intent.EXTRA_TITLE, new File(files[0]).getName());
                launch(i, SAVE);
            } else {
                launch(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), SAVE_MANY);
            }
        });
    }

    public void toBack() { runOnUiThread(() -> moveTaskToBack(true)); }

    // Über dem Blatt zeichnet Penumbra selbst, wo der Stift ist
    public void hidePointer(final boolean on) {
        runOnUiThread(() -> hide(findViewById(android.R.id.content), on ? PointerIcon.getSystemIcon(this, PointerIcon.TYPE_NULL) : null));
    }
    private void hide(View v, PointerIcon icon) {
        if (v == null) return;
        v.setPointerIcon(icon);
        if (v instanceof android.view.ViewGroup) {
            final android.view.ViewGroup g = (android.view.ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) hide(g.getChildAt(i), icon);
        }
    }

    // ---- Stift ----

    private static boolean stylus(MotionEvent e) {
        final int t = e.getToolType(0);
        return t == MotionEvent.TOOL_TYPE_STYLUS || t == MotionEvent.TOOL_TYPE_ERASER;
    }

    // Zum Nachmessen: adb shell setprop log.tag.Penumbra DEBUG
    private int points = 0;
    private long last = 0, gap = 0;
    private void measure(MotionEvent e, int phase) {
        if (phase == DOWN) { points = 0; gap = 0; last = e.getEventTime(); }
        for (int h = 0; h <= e.getHistorySize(); h++) {
            final long t = h < e.getHistorySize() ? e.getHistoricalEventTime(h) : e.getEventTime();
            points++; gap = Math.max(gap, t - last); last = t;
        }
        if (phase == UP) Log.d("Penumbra", "Strich: " + points + " Punkte, größte Lücke " + gap + " ms");
    }

    private void forward(MotionEvent e, int phase) {
        if (phase != HOVER && Log.isLoggable("Penumbra", Log.DEBUG)) measure(e, phase);
        final boolean rubber = e.getToolType(0) == MotionEvent.TOOL_TYPE_ERASER;
        final int a = e.getActionMasked();
        final int side = MotionEvent.BUTTON_STYLUS_PRIMARY | MotionEvent.BUTTON_STYLUS_SECONDARY | MotionEvent.BUTTON_SECONDARY;
        final boolean button = (e.getButtonState() & side) != 0 || a == SPEN_DOWN || a == SPEN_MOVE;
        final View c = findViewById(android.R.id.content);
        if (c != null) c.getLocationInWindow(at);
        // Android bündelt Bewegungen je Bild; ohne die Zwischenpunkte würden Bögen eckig
        for (int h = 0; h < e.getHistorySize(); h++)
            pen(e.getHistoricalEventTime(h), phase, rubber, button, e.getHistoricalX(h) - at[0], e.getHistoricalY(h) - at[1], e.getHistoricalPressure(h));
        pen(e.getEventTime(), phase, rubber, button, e.getX() - at[0], e.getY() - at[1], e.getPressure());
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
        if (!ready) return super.dispatchTouchEvent(e);
        final int a = e.getActionMasked();
        if (stylus(e)) {
            switch (a) {
                case MotionEvent.ACTION_DOWN: case SPEN_DOWN:
                    getWindow().getDecorView().requestUnbufferedDispatch(e);
                    forward(e, DOWN);
                    break;
                case MotionEvent.ACTION_MOVE: case SPEN_MOVE: forward(e, MOVE); break;
                case MotionEvent.ACTION_UP: case SPEN_UP: forward(e, UP); break;
                case MotionEvent.ACTION_CANCEL: case SPEN_CANCEL: forward(e, CANCEL); break;
                default: break;
            }
            return true;
        }
        // Android erkennt einen aufgelegten Finger nachträglich als Handballen: ganze Geste verwerfen
        if (a == MotionEvent.ACTION_DOWN) dropFingers = false;
        if (dropFingers) return true;
        if (Build.VERSION.SDK_INT >= 33 && a != MotionEvent.ACTION_CANCEL && (e.getFlags() & MotionEvent.FLAG_CANCELED) != 0) {
            dropFingers = true;
            final MotionEvent c = MotionEvent.obtain(e);
            c.setAction(MotionEvent.ACTION_CANCEL);
            super.dispatchTouchEvent(c);
            c.recycle();
            return true;
        }
        return super.dispatchTouchEvent(e);
    }

    @Override
    public boolean dispatchGenericMotionEvent(MotionEvent e) {
        if (!ready || !stylus(e)) return super.dispatchGenericMotionEvent(e);
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_HOVER_ENTER: case MotionEvent.ACTION_HOVER_MOVE:
            case MotionEvent.ACTION_BUTTON_PRESS: case MotionEvent.ACTION_BUTTON_RELEASE:
                forward(e, HOVER);
                break;
            case MotionEvent.ACTION_HOVER_EXIT: forward(e, LEAVE); break;
            default: return super.dispatchGenericMotionEvent(e);
        }
        return true;
    }

    // ---- Ränder ----

    private void report(WindowInsets w) {
        if (!ready) return;
        final Insets i = w.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
        int l = i.left, t = i.top, r = i.right, b = i.bottom, k = w.getInsets(WindowInsets.Type.ime()).bottom;
        // Nur was wirklich über unserer Fläche liegt
        final View root = getWindow().getDecorView(), c = findViewById(android.R.id.content);
        if (c != null && c.getWidth() > 0) {
            c.getLocationInWindow(at);
            final int below = root.getHeight() - at[1] - c.getHeight(), right = root.getWidth() - at[0] - c.getWidth();
            l = Math.max(0, l - at[0]); t = Math.max(0, t - at[1]); r = Math.max(0, r - right); b = Math.max(0, b - below); k = Math.max(0, k - below);
        }
        insets(l, t, r, b, k);
    }

    // ---- Dateien ----

    private void launch(Intent i, int code) {
        try { startActivityForResult(i, code); }
        catch (android.content.ActivityNotFoundException x) { if (code != OPEN) saved(false, ""); }
    }

    @Override
    protected void onActivityResult(int code, int result, final Intent data) {
        super.onActivityResult(code, result, data);
        final Uri u = result == Activity.RESULT_OK && data != null ? data.getData() : null;
        if (u == null) return; // abgebrochen
        if (code == OPEN) bring(u, tag);
        else if (code == SAVE || code == SAVE_MANY) new Thread(() -> store(u, code == SAVE_MANY)).start();
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        take(i);
    }

    // „Öffnen mit“ und „Teilen“ aus anderen Apps
    @SuppressWarnings("deprecation")
    private void take(Intent i) {
        if (i == null || i.getAction() == null) return;
        Uri u = null;
        if (Intent.ACTION_VIEW.equals(i.getAction())) u = i.getData();
        else if (Intent.ACTION_SEND.equals(i.getAction())) {
            final Object o = i.getParcelableExtra(Intent.EXTRA_STREAM);
            final ClipData c = i.getClipData();
            u = o instanceof Uri ? (Uri) o : c != null && c.getItemCount() > 0 ? c.getItemAt(0).getUri() : null;
        }
        // Nur Inhalte, die eine andere App freigibt, nie Pfade: sonst ließen sich eigene Dateien unterschieben
        if (u != null && "content".equals(u.getScheme()) && !(getPackageName() + ".qtprovider").equals(u.getAuthority())) bring(u, "import");
    }

    private String nameOf(Uri u) {
        String n = null;
        try (Cursor c = getContentResolver().query(u, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) n = c.getString(0);
        } catch (Exception x) { /* ohne Namen geht es auch */ }
        if (n == null || n.isEmpty()) n = "Import";
        n = n.replace('/', '_').replace('\\', '_');
        while (n.startsWith(".")) n = n.substring(1);
        final String type = getContentResolver().getType(u);
        final String low = n.toLowerCase(Locale.ROOT);
        if (type != null) {
            if (type.startsWith("image/hei") || type.equals("image/avif")) return n.replaceAll("\\.[A-Za-z0-9]+$", "") + ".jpg"; // siehe jpeg()
            if (type.equals("application/pdf") && !low.endsWith(".pdf")) n += ".pdf";
            else if (type.startsWith("image/") && low.indexOf('.') < 0) n += "." + type.substring(6).replace("jpeg", "jpg").replaceAll("\\+.*", "");
        }
        return n;
    }

    private static void copy(InputStream in, OutputStream out) throws java.io.IOException {
        final byte[] buf = new byte[65536];
        for (int n; (n = in.read(buf)) > 0;) out.write(buf, 0, n);
    }

    private void jpeg(Uri u, OutputStream out) throws java.io.IOException {
        final Bitmap b = ImageDecoder.decodeBitmap(ImageDecoder.createSource(getContentResolver(), u), (d, i, s) -> d.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE));
        b.compress(Bitmap.CompressFormat.JPEG, 94, out);
        b.recycle();
    }

    private void bring(final Uri u, final String forTag) {
        new Thread(() -> {
            String path = "";
            final File dir = new File(getCacheDir(), "eingang/" + System.nanoTime());
            final File f = new File(dir, nameOf(u));
            if (dir.mkdirs()) {
                try (InputStream in = getContentResolver().openInputStream(u); OutputStream out = new FileOutputStream(f)) {
                    final String type = String.valueOf(getContentResolver().getType(u));
                    // Fotos der Samsung-Kamera sind oft HEIC, das kennt Qt nicht
                    if (type.startsWith("image/hei") || type.equals("image/avif")) jpeg(u, out); else copy(in, out);
                    path = f.getPath();
                } catch (Exception x) { path = ""; }
            }
            final String done = path;
            runOnUiThread(() -> { if (ready) picked(forTag, done); else waiting = done; });
        }).start();
    }

    private void store(Uri to, boolean folder) {
        boolean ok = true;
        String name = "";
        final ContentResolver cr = getContentResolver();
        try {
            for (String p : files) {
                final File f = new File(p);
                Uri u = to;
                if (folder) u = DocumentsContract.createDocument(cr, DocumentsContract.buildDocumentUriUsingTree(to, DocumentsContract.getTreeDocumentId(to)), mime, f.getName());
                if (u == null) { ok = false; break; }
                try (InputStream in = new FileInputStream(f); OutputStream out = cr.openOutputStream(u, "wt")) { copy(in, out); }
                name = nameOf(u);
            }
        } catch (Exception x) { ok = false; }
        for (String p : files) new File(p).delete();
        saved(ok, name);
    }
}
