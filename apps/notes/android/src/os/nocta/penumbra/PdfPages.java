// PDF-Seiten mit dem Leser, den Android mitbringt. Aufrufer sperrt: je Dokument nur ein Faden.
package os.nocta.penumbra;

import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.pdf.PdfRenderer;
import android.os.ParcelFileDescriptor;
import java.io.File;

public class PdfPages {
    private final PdfRenderer pdf;

    private PdfPages(PdfRenderer p) { pdf = p; }

    // null: kaputt oder mit Passwort
    public static PdfPages open(String path) {
        ParcelFileDescriptor f = null;
        try {
            f = ParcelFileDescriptor.open(new File(path), ParcelFileDescriptor.MODE_READ_ONLY);
            return new PdfPages(new PdfRenderer(f));
        } catch (Exception x) {
            try { if (f != null) f.close(); } catch (Exception y) { /* schon zu */ }
            return null;
        }
    }

    public int count() { return pdf.getPageCount(); }

    // Breite und Höhe in Punkt
    public int width(int page) { try (PdfRenderer.Page p = pdf.openPage(page)) { return p.getWidth(); } }
    public int height(int page) { try (PdfRenderer.Page p = pdf.openPage(page)) { return p.getHeight(); } }

    // Ausschnitt x, y, w, h der Seite, wenn sie fullW × fullH Pixel groß wäre
    public Bitmap render(int page, float fullW, float fullH, int x, int y, int w, int h) {
        try (PdfRenderer.Page p = pdf.openPage(page)) {
            final Bitmap b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            b.eraseColor(Color.WHITE);
            final Matrix m = new Matrix();
            m.setScale(fullW / p.getWidth(), fullH / p.getHeight());
            m.postTranslate(-x, -y);
            p.render(b, null, m, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
            return b;
        } catch (Exception | OutOfMemoryError x1) {
            return null;
        }
    }

    public void close() { pdf.close(); }
}
